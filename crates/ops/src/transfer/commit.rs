//! Copying groups of files, and giving items their final names.

use super::conflicts::{Action, Existing, hash_of};
use super::{Item, Mode, NUMBERS, REPEATS, Run, lock};
use crate::disk::{Facts, ItemKind};
use crate::effects::{Effect, Stamp};
use crate::names::key;
use crate::paths::{failed, shown};
use crate::stamp::stamp_of;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// A file or link to copy.
pub struct Job {
    pub(super) item: Item,
    pub(super) action: Option<Action>,
}

/// Has a temporary name.
struct Copied {
    item: Item,
    action: Option<Action>,
    temporary: PathBuf,
    /// The source as it was before.
    expected: Facts,
    copy: Facts,
    bytes: u64,
}

/// An item that is about to get its name.
struct Place {
    from: PathBuf,
    to: PathBuf,
    action: Option<Action>,
    folder: bool,
    /// The name that the user was told for keeping both.
    both: Option<PathBuf>,
    /// `from` is a temporary name or a place in the recycle bin, and what it holds is complete.
    prepared: bool,
    /// The source as it was when it was decided to replace something by it.
    judged: Option<(PathBuf, Facts)>,
    /// Where the item came from and its stamp, unless it is part of a new folder.
    record: Option<(PathBuf, Stamp)>,
}

struct Placed {
    to: PathBuf,
    /// Number of the announced arrival.
    effect: Option<u64>,
    cleared: Option<Cleared>,
    /// The replaced file could not be kept.
    lost: bool,
}

impl Placed {
    fn tell_replaced(&self, run: &Run<'_>) {
        if self.lost || self.cleared.as_ref().is_some_and(Cleared::is_done) {
            run.with.watch.replaced(&self.to);
        }
    }
}

/// Nobody else replaces the item with this name until this is dropped.
pub(super) struct Claim<'a, 'b> {
    run: &'a Run<'b>,
    name: u64,
}

impl Drop for Claim<'_, '_> {
    fn drop(&mut self) {
        lock(&self.run.replacing).remove(&self.name);
        self.run.replaced.notify_all();
    }
}

/// A name that was freed by moving its item to the recycle bin.
pub(super) struct Cleared {
    effect: u64,
    /// `None` when the item was gone already.
    bin: Option<PathBuf>,
}

pub(super) enum NotPlaced {
    Taken,
    OtherDrive,
    Failed(ErrorInfo),
}

/// Limits of one group. Each one has the drive empty its memory once or twice, which takes far
/// longer than copying a small file. Larger groups delay the first results.
const FILES: usize = 256;
const BYTES: u64 = 64 << 20;
const TIME: Duration = Duration::from_millis(500);
const LARGE: u64 = 8 << 20;

/// Between two attempts to delete a copy.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 20 });

/// Tells the queue about finished work, also when a thread panics.
struct Taken<'a, 'b>(&'a Run<'b>, usize);

impl Drop for Taken<'_, '_> {
    fn drop(&mut self) {
        self.0.queue.finished(self.1);
    }
}

impl Run<'_> {
    pub(super) fn work(&self) {
        while let Some(job) = self.queue.next() {
            let mut taken = Taken(self, 1);
            let start = Instant::now();
            let mut group = vec![];
            let mut bytes = 0;
            let mut next = Some(job);
            while let Some(job) = next {
                if let Some(copied) = self.copy(job) {
                    bytes += copied.bytes;
                    group.push(copied);
                }
                let full = group.len() >= FILES || bytes >= BYTES || start.elapsed() >= TIME;
                next = if full { None } else { self.queue.try_next() };
                taken.1 += usize::from(next.is_some());
            }
            self.commit(group);
        }
    }

    /// Whether the arrival of an item is an effect of its own. What is in a new folder comes and
    /// goes with it, except for an item that got another name than in the source folder: undoing
    /// has to give it the old one again.
    pub(super) fn is_recorded(&self, item: &Item, action: Option<Action>) -> bool {
        item.root.is_none() || (self.with.mode == Mode::Move && action == Some(Action::KeepBoth))
    }

    /// `None` when it was cancelled or failed.
    fn copy(&self, Job { mut item, action }: Job) -> Option<Copied> {
        let with = self.with;
        loop {
            with.control.check().ok()?;
            with.watch.current(&with.known(&item.source));
            let mut bytes = 0;
            match self.copy_once(&item, &mut bytes) {
                Ok((expected, temporary)) => {
                    return Some(Copied {
                        item,
                        action,
                        temporary,
                        expected,
                        copy: expected,
                        bytes,
                    });
                }
                Err(error) => {
                    self.copied(&item, -bytes.cast_signed());
                    if !self.passes(&mut item, &error) {
                        self.fail(item, error);
                        return None;
                    }
                }
            }
        }
    }

    /// Returns what the source was before, and the name of the copy.
    fn copy_once(&self, item: &Item, bytes: &mut u64) -> Result<(Facts, PathBuf)> {
        let with = self.with;
        {
            let mut expected = item.facts;
            if with.moving() {
                // What the folder said may be old, and the source is deleted by this.
                let facts = with.disk.facts(&item.source);
                expected = facts.map_err(|e| failed(&e, &item.source))?;
            }
            let folder = item.target.parent().unwrap_or(&item.target);
            if item.root.is_none() {
                let mut staged = lock(&self.staged);
                if !staged.contains(folder) {
                    with.recorder.staging(folder)?;
                    staged.insert(folder.to_owned());
                }
            }
            let temporary = self.temporary_name(folder);
            let large = item.facts.kind == ItemKind::File && item.facts.size >= LARGE;
            let _alone = large.then(|| lock(&self.large));
            let copied = with.disk.copy(&item.source, &temporary, &mut |more| {
                *bytes += more;
                self.copied(item, more.cast_signed());
                with.control.moved(more)
            });
            // Should have left nothing behind, but perhaps could not delete it.
            copied.inspect_err(|_| self.remove_temporary(&temporary))?;
            Ok((expected, temporary))
        }
    }

    fn temporary_name(&self, folder: &Path) -> PathBuf {
        let number = self.temporary.fetch_add(1, Ordering::Relaxed);
        folder.join(format!("{}{number}.tmp", self.with.recorder.prefix()))
    }

    fn commit(&self, group: Vec<Copied>) {
        let with = self.with;
        let written = self.flush(group.iter().map(|copied| &*copied.temporary).collect());
        let mut good = vec![];
        let mut bad = vec![];
        for (mut copied, written) in group.into_iter().zip(written) {
            match written.and_then(|()| self.check(&copied)) {
                Ok(_) if self.replaces_itself(&copied) => {
                    self.remove_temporary(&copied.temporary);
                    self.copied(&copied.item, -copied.bytes.cast_signed());
                    self.leave(copied.item);
                }
                Ok(facts) => {
                    copied.copy = facts;
                    good.push(copied);
                }
                Err(error) => bad.push((copied, error)),
            }
        }
        let places = good.iter().map(|copied| {
            let source = copied.item.source.clone();
            let stamp = Stamp::of(Path::new(""), &copied.copy);
            Place {
                from: copied.temporary.clone(),
                to: copied.item.target.clone(),
                action: copied.action,
                folder: false,
                both: copied.item.both.clone(),
                prepared: true,
                judged: self.judged(&copied.item, copied.action),
                record: (self.is_recorded(&copied.item, copied.action)).then_some((source, stamp)),
            }
        });
        let placed = self.place(places.collect());
        let mut arrived = vec![];
        for (copied, placed) in good.into_iter().zip(placed) {
            match placed {
                Ok(placed) => arrived.push((copied, placed)),
                Err(NotPlaced::Failed(error)) => bad.push((copied, error)),
                Err(NotPlaced::OtherDrive) => bad.push((copied, ErrorCode::Internal.into())),
                Err(NotPlaced::Taken) => {
                    self.remove_temporary(&copied.temporary);
                    self.copied(&copied.item, -copied.bytes.cast_signed());
                    self.look_again(copied.item);
                }
            }
        }
        // The new names must be as durable as the deletion of the sources, which can be on
        // another drive.
        let needed = |placed: &Placed| {
            // Without the new name there would be neither the old file nor the new one.
            with.moving() || placed.cleared.is_some()
        };
        let named = arrived.iter().filter(|(_, placed)| needed(placed));
        let flushed = self.flush(named.map(|(_, placed)| &*placed.to).collect());
        let durable = if with.moving() {
            flushed
        } else {
            arrived.iter().map(|_| Ok(())).collect()
        };
        let mut settled = vec![];
        for ((mut copied, placed), durable) in arrived.into_iter().zip(durable) {
            let removed = if with.moving() {
                self.remove_source(&mut copied, &placed.to, durable)
            } else {
                Ok(())
            };
            self.arrive(copied, placed, removed, &mut settled);
        }
        self.settle(settled);
        // Last, because this may wait for long.
        for (copied, error) in bad {
            self.discard(copied, error);
        }
    }

    /// Whether a file would be moved over itself, because another path leads to it. Where items have
    /// numbers, those tell that the source is gone then, and the copy is not taken for it. Elsewhere
    /// the copy shows in the folder of the source, if that is the one in which it was made.
    fn replaces_itself(&self, copied: &Copied) -> bool {
        let (source, target) = (&copied.item.source, &copied.item.target);
        let name = |path: &Path| path.file_name().map(key);
        self.with.moving()
            && matches!(copied.action, Some(Action::Replace(_)))
            && copied.expected.id.is_none()
            && name(source) == name(target)
            && copied.temporary.file_name().is_some_and(|temporary| {
                let same = source.with_file_name(temporary);
                self.with.disk.facts(&same).is_ok()
            })
    }

    /// Deletes a source once its copy, whose name is `durable` or could not be flushed, is.
    fn remove_source(&self, copied: &mut Copied, copy: &Path, durable: Result<()>) -> Result<()> {
        let disk = self.with.disk;
        let mut result = durable;
        loop {
            let named = result.is_ok();
            if named {
                result = disk.remove_file(&copied.item.source, &copied.expected);
            }
            match result {
                Err(error) if self.passes(&mut copied.item, &error) => {
                    result = if named {
                        Ok(())
                    } else {
                        disk.flush(&[copy]).map_err(|e| failed(&e, copy))
                    };
                }
                result => return result,
            }
        }
    }

    /// Reports a file that has its name. `removed` tells whether the source was deleted, which
    /// matters when moving.
    fn arrive(
        &self,
        copied: Copied,
        mut placed: Placed,
        removed: Result<()>,
        settled: &mut Vec<(u64, Option<Effect>)>,
    ) {
        let with = self.with;
        let source = &copied.item.source;
        let moved = with.moving() && (removed.is_ok() || with.is_gone(source));
        let kept = moved || !with.moving() || !self.take_back(&copied, &mut placed);
        if kept {
            if let Some(root) = &copied.item.root
                && placed.effect.is_none()
            {
                root.add(&placed.to, &copied.copy);
            } else {
                if let Some(root) = &copied.item.root {
                    root.set_apart(&placed.to);
                }
                placed.tell_replaced(self);
                with.arrived(source, &placed.to, moved);
            }
        }
        // Before the arrival: until then the name belonged to the other item.
        settled.extend(
            placed
                .cleared
                .map(|cleared| cleared.result(&copied.item.target)),
        );
        let stamp = Stamp::of(Path::new(""), &copied.copy);
        if let Some(id) = placed.effect {
            // Undoing leaves a file that took the place of another one for good, see `clear`.
            let effect = with.arrival(source, &placed.to, stamp, moved);
            let effect = (kept && !placed.lost).then_some(effect);
            settled.push((id, effect));
        }
        match removed {
            Err(error) if !moved => {
                // It counts among the failures now, also when its copy is still there.
                self.copied(&copied.item, -copied.bytes.cast_signed());
                self.fail(copied.item, error);
            }
            _ => with.control.finished_item(),
        }
    }

    /// Deletes the copy of a source that cannot be deleted, so that the file is not there
    /// twice. Returns whether that worked.
    fn take_back(&self, copied: &Copied, placed: &mut Placed) -> bool {
        let disk = self.with.disk;
        if placed.lost
            || disk.facts(&copied.item.source).is_err()
            || disk.remove_file(&placed.to, &copied.copy).is_err()
        {
            return false;
        }
        self.with.conflicts.withdrew(&placed.to);
        if let Some(cleared) = &mut placed.cleared {
            cleared.put_back(self, &copied.item.target);
        }
        true
    }

    /// Compares a copy with its source as far as that is wanted, and returns its facts.
    fn check(&self, copied: &Copied) -> Result<Facts> {
        let with = self.with;
        let temporary = &copied.temporary;
        let facts = with
            .disk
            .facts(temporary)
            .map_err(|e| failed(&e, temporary))?;
        let file = facts.kind == ItemKind::File;
        // Without comparing, a source is still not deleted for a copy of another size.
        let mut same = !file || !with.moving() || facts.size == copied.expected.size;
        let source = &copied.item.source;
        if with.exact.is_some() {
            let now = with.disk.facts(source).map_err(|e| failed(&e, source))?;
            if !now.is_still(&copied.expected) {
                return Err(ErrorInfo::new(ErrorCode::Changed).at(shown(source)));
            }
        }
        if same && with.verify {
            let mut step = |_| with.control.check();
            same = with.disk.same_contents(source, temporary, &mut step)?;
        }
        if !same {
            return Err(ErrorCode::VerificationFailed.into());
        }
        if file && with.moving() {
            self.keeps_all(&copied.item.source, temporary)?;
        }
        Ok(facts)
    }

    /// Fails when the source has data that the drive of the copy cannot store, and that would be
    /// lost with the source.
    pub(super) fn keeps_all(&self, source: &Path, copy: &Path) -> Result<()> {
        let kept = self.with.disk.keeps_all(source, copy);
        if kept.map_err(|e| failed(&e, source))? {
            Ok(())
        } else {
            Err(ErrorInfo::new(ErrorCode::Unsupported).at(shown(copy)))
        }
    }

    /// Flushes all at once, and one by one when that fails to find out which file is at fault.
    pub(super) fn flush(&self, files: Vec<&Path>) -> Vec<Result<()>> {
        let disk = self.with.disk;
        if files.is_empty() || disk.flush(&files).is_ok() {
            return files.iter().map(|_| Ok(())).collect();
        }
        let flush = |file: &&Path| disk.flush(&[file]).map_err(|e| failed(&e, file));
        files.iter().map(flush).collect()
    }

    /// Gives a copy up, and makes another one when the reason passes.
    fn discard(&self, copied: Copied, error: ErrorInfo) {
        self.copied(&copied.item, -copied.bytes.cast_signed());
        self.remove_temporary(&copied.temporary);
        self.fail_or_repeat(copied.item, error);
        // It could not be deleted while the drive did not answer.
        self.remove_temporary(&copied.temporary);
    }

    fn remove_temporary(&self, path: &Path) {
        if !self.is_removed(path) {
            lock(&self.left).push(path.to_owned());
        }
    }

    fn is_removed(&self, path: &Path) -> bool {
        match self.with.disk.facts(path) {
            Ok(facts) => self.with.disk.remove_file(path, &facts).is_ok(),
            Err(e) => e.kind() == ErrorKind::NotFound,
        }
    }

    /// Deletes copies for which that failed before, such as those that another program was
    /// reading. Nobody would do that later.
    pub(super) fn clear_left(&self) {
        let mut left = std::mem::take(&mut *lock(&self.left));
        for _ in 0..REPEATS {
            left.retain(|path| !self.is_removed(path));
            if left.is_empty() {
                return;
            }
            std::thread::sleep(PAUSE);
        }
    }

    /// Renames items on the same drive. Returns those that are on another one after all.
    pub(super) fn rename(&self, items: Vec<(Item, Option<Action>)>) -> Vec<Item> {
        let with = self.with;
        let stamp = |item: &Item| {
            let own = Stamp::of(Path::new(""), &item.facts);
            if with.mode == Mode::Move || !item.facts.is_folder() {
                return own;
            }
            // With everything inside, because the folder counts as new.
            let mut check = || with.control.check();
            stamp_of(with.disk, &item.source, &mut check).unwrap_or(own)
        };
        let stamps: Vec<Stamp> = items.iter().map(|(item, _)| stamp(item)).collect();
        let places = items
            .iter()
            .zip(&stamps)
            .map(|((item, action), stamp)| Place {
                from: item.source.clone(),
                to: item.target.clone(),
                action: *action,
                folder: item.facts.is_folder(),
                both: item.both.clone(),
                prepared: matches!(with.mode, Mode::Place | Mode::Restore),
                judged: self.judged(item, *action),
                record: Some((item.source.clone(), *stamp)),
            });
        let placed = self.place(places.collect());
        let mut crossing = vec![];
        let mut settled = vec![];
        for (((item, _), stamp), placed) in items.into_iter().zip(stamps).zip(placed) {
            match placed {
                Ok(placed) => {
                    placed.tell_replaced(self);
                    with.arrived(&item.source, &placed.to, true);
                    // Before the arrival, as in `arrive`.
                    settled.extend(placed.cleared.map(|cleared| cleared.result(&item.target)));
                    if let Some(id) = placed.effect {
                        let effect = with.arrival(&item.source, &placed.to, stamp, true);
                        settled.push((id, (!placed.lost).then_some(effect)));
                    }
                    with.control.finished_item();
                }
                Err(NotPlaced::Taken) => self.look_again(item),
                Err(NotPlaced::OtherDrive) => crossing.push(item),
                // Much was done for prepared items, while others are quickly tried again.
                Err(NotPlaced::Failed(error)) if with.mode == Mode::Place => {
                    self.fail_or_repeat(item, error);
                }
                Err(NotPlaced::Failed(error)) => self.fail(item, error),
            }
        }
        self.settle(settled);
        crossing
    }

    fn judged(&self, item: &Item, action: Option<Action>) -> Option<(PathBuf, Facts)> {
        // An exact transfer fails for a changed source instead of asking.
        let asks = self.with.exact.is_none();
        let replaces = matches!(action, Some(Action::Replace(_)));
        (asks && replaces).then(|| (item.source.clone(), item.facts))
    }

    /// Announces the new names together, then gives them one by one. The caller settles what
    /// was placed.
    fn place(&self, mut places: Vec<Place>) -> Vec<std::result::Result<Placed, NotPlaced>> {
        let mut effects = vec![];
        let mut numbers = vec![2; places.len()];
        let wanted: Vec<PathBuf> = places.iter().map(|place| place.to.clone()).collect();
        for (place, number) in places.iter_mut().zip(&mut numbers) {
            match place.action {
                Some(Action::KeepBoth) => {
                    let told = place.both.take();
                    place.to = self.name_beside(told, &place.to, place.folder, number);
                }
                Some(Action::Replace(_)) => {
                    effects.push((recycled(&place.to, PathBuf::new()), None));
                }
                _ => {}
            }
            effects.extend(self.arrival(place));
        }
        let mut ids = match self.announce(&effects) {
            Ok(ids) => ids.into_iter(),
            Err(error) => {
                let failed = |_| Err(NotPlaced::Failed(error.clone()));
                return places.iter().map(failed).collect();
            }
        };
        let mut results = vec![];
        for ((place, mut number), wanted) in places.into_iter().zip(numbers).zip(wanted) {
            let clear = match place.action {
                Some(Action::Replace(existing)) => ids.next().map(|id| (id, existing)),
                _ => None,
            };
            let arrive = place.record.as_ref().and_then(|_| ids.next());
            results.push(self.place_one(place, &wanted, &mut number, clear, arrive));
        }
        results
    }

    fn place_one(
        &self,
        mut place: Place,
        wanted: &Path,
        number: &mut u32,
        clear: Option<(u64, Existing)>,
        mut effect: Option<u64>,
    ) -> std::result::Result<Placed, NotPlaced> {
        let disk = self.with.disk;
        // The effect that says so.
        let mut lost = None;
        let mut cleared = None;
        let _claim = clear.is_some().then(|| self.claim(wanted));
        if let Some((source, judged)) = &place.judged
            && disk.facts(source).is_ok_and(|now| !now.is_still(judged))
        {
            // Nobody has seen what would replace the other file.
            let announced = clear.map(|(id, _)| id).into_iter().chain(effect);
            self.settle(announced.map(|id| (id, None)).collect());
            return Err(NotPlaced::Taken);
        }
        if let Some((id, existing)) = clear {
            match self.clear(id, wanted, &existing, !place.folder) {
                Ok(Some(done)) => cleared = Some(done),
                Ok(None) => lost = Some(id),
                Err(reason) => {
                    self.settle(effect.map(|id| (id, None)).into_iter().collect());
                    return Err(reason);
                }
            }
        }
        loop {
            if place.record.is_some() {
                // Before it happens, so that nobody takes the item for somebody else's.
                self.with.conflicts.brought(&place.to);
            }
            let result = if lost.is_some() {
                disk.replace(&place.from, &place.to)
            } else {
                disk.rename(&place.from, &place.to)
            };
            let Err(e) = result else {
                return Ok(Placed {
                    to: place.to,
                    effect,
                    cleared,
                    lost: lost.is_some(),
                });
            };
            if place.record.is_some() {
                self.with.conflicts.withdrew(&place.to);
            }
            let withdrawn = effect.into_iter().chain(lost.take());
            self.settle(withdrawn.map(|id| (id, None)).collect());
            let error = match e.kind() {
                ErrorKind::AlreadyExists
                    if place.action == Some(Action::KeepBoth) && *number < NUMBERS =>
                {
                    place.to = self.free_name(wanted, place.folder, number);
                    let announced: Vec<_> = self.arrival(&place).into_iter().collect();
                    match self.announce(&announced) {
                        Ok(ids) => {
                            effect = ids.first().copied();
                            continue;
                        }
                        Err(error) => NotPlaced::Failed(error),
                    }
                }
                ErrorKind::AlreadyExists => NotPlaced::Taken,
                ErrorKind::CrossesDevices => NotPlaced::OtherDrive,
                _ => NotPlaced::Failed(failed(&e, &place.to)),
            };
            self.restore(cleared, wanted);
            return Err(error);
        }
    }

    fn arrival(&self, place: &Place) -> Option<(Effect, Option<PathBuf>)> {
        let (source, stamp) = place.record.as_ref()?;
        let effect = self.with.arrival(source, &place.to, *stamp, true);
        Some((effect, place.prepared.then(|| place.from.clone())))
    }

    pub(super) fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        if changes.is_empty() {
            return Ok(vec![]);
        }
        let ids = self.with.recorder.announce(changes)?;
        if ids.len() == changes.len() {
            Ok(ids)
        } else {
            Err(ErrorCode::Internal.into())
        }
    }

    /// Waits while another thread replaces the item with this name.
    pub(super) fn claim(&self, path: &Path) -> Claim<'_, '_> {
        let name = hash_of(path);
        let mut names = self
            .replaced
            .wait_while(lock(&self.replacing), |names| names.contains(&name))
            .unwrap_or_else(|e| e.into_inner());
        names.insert(name);
        Claim { run: self, name }
    }

    /// Frees a name whose recycling was announced as `effect`, if it still belongs to the item
    /// for which that was decided. `None` when the file there is to be lost instead, which needs
    /// `file`: only a file can take its place in one step. Needs a [`Claim`].
    fn clear(
        &self,
        effect: u64,
        path: &Path,
        existing: &Existing,
        file: bool,
    ) -> std::result::Result<Option<Cleared>, NotPlaced> {
        let disk = self.with.disk;
        let exact = self.with.exact.is_some();
        // What has to be known about the bin is looked up before the last look at the item.
        let _ = disk.bin_limit(path);
        let reason = match disk.facts(path) {
            Ok(facts) if !self.is_still(path, &facts, existing) => NotPlaced::Taken,
            Ok(_) => match disk.recycle(path) {
                Ok(bin) => {
                    return Ok(Some(Cleared {
                        effect,
                        bin: Some(bin),
                    }));
                }
                Err(error)
                    if error.code == ErrorCode::NoRecycleBin
                        && file
                        && self.may_be_lost(path, existing) =>
                {
                    // Before it happens. Otherwise undoing after a crash would take away the only
                    // file that is left.
                    let path = path.to_owned();
                    let lost = [(effect, Some(Effect::Replaced { path }))];
                    match self.with.recorder.settle(&lost) {
                        Ok(()) => return Ok(None),
                        Err(error) => NotPlaced::Failed(error),
                    }
                }
                Err(error) if error.code == ErrorCode::NotFound && !exact => {
                    return Ok(Some(Cleared { effect, bin: None }));
                }
                // Another case than the one that was confirmed, which shows at the next look.
                Err(error) if error.code == ErrorCode::NotFound => NotPlaced::Taken,
                Err(error) => NotPlaced::Failed(error),
            },
            Err(e) if e.kind() == ErrorKind::NotFound && exact => NotPlaced::Taken,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(Some(Cleared { effect, bin: None }));
            }
            Err(e) => NotPlaced::Failed(failed(&e, path)),
        };
        self.settle(vec![(effect, None)]);
        Err(reason)
    }

    fn is_still(&self, path: &Path, facts: &Facts, existing: &Existing) -> bool {
        facts.is_still(&existing.facts) && self.with.conflicts.has_brought(path) == existing.own
    }

    /// Whether a file may be replaced for good after the recycle bin has refused it. Only where
    /// that was to be expected. One that this operation brought is only replaced when the user
    /// chose that for this very file, or when it was prepared and can be again.
    fn may_be_lost(&self, path: &Path, existing: &Existing) -> bool {
        let disk = self.with.disk;
        let again = existing.own && self.with.mode == Mode::Place;
        let fits = |now: &Facts| {
            let limit = disk.bin_limit(path);
            existing.promised || !again && limit.is_some_and(|limit| now.size <= limit)
        };
        disk.facts(path)
            .is_ok_and(|now| !now.is_folder() && self.is_still(path, &now, existing) && !fits(&now))
    }

    /// Frees the name of a folder or file that a new folder replaces. Needs a [`Claim`].
    pub(super) fn clear_for_folder(
        &self,
        path: &Path,
        existing: &Existing,
    ) -> std::result::Result<Cleared, NotPlaced> {
        let ids = self.announce(&[(recycled(path, PathBuf::new()), None)]);
        let ids = ids.map_err(NotPlaced::Failed)?;
        let id = ids.first().copied().unwrap_or_default();
        let cleared = self.clear(id, path, existing, false)?;
        cleared.ok_or_else(|| NotPlaced::Failed(ErrorCode::Internal.into()))
    }

    /// Undoes [`Run::clear`] when the name is not used after all.
    pub(super) fn restore(&self, cleared: Option<Cleared>, path: &Path) {
        if let Some(mut cleared) = cleared {
            cleared.put_back(self, path);
            self.settle(vec![cleared.result(path)]);
        }
    }
}

impl Cleared {
    /// Whether something was there.
    pub(super) fn is_done(&self) -> bool {
        self.bin.is_some()
    }

    fn put_back(&mut self, run: &Run<'_>, path: &Path) {
        if let Some(bin) = &self.bin
            && run.with.disk.unrecycle(bin, path).is_ok()
        {
            self.bin = None;
        }
    }

    /// The final effect.
    pub(super) fn result(self, path: &Path) -> (u64, Option<Effect>) {
        (self.effect, self.bin.map(|bin| recycled(path, bin)))
    }
}

fn recycled(path: &Path, bin: PathBuf) -> Effect {
    Effect::Recycled {
        path: path.to_owned(),
        bin,
    }
}
