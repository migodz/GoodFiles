//! Copying groups of files, and giving items their final names.

use super::conflicts::{Action, Existing, hash};
use super::{Item, Mode, NUMBERS, Run, lock};
use crate::disk::{Facts, ItemKind};
use crate::effects::{Effect, Stamp};
use crate::names::key;
use crate::paths::{failed, shown};
use crate::stamp::stamp_of;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::fs::File;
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
    /// Set as long as the copy is open.
    file: Option<File>,
    /// The source as it was before.
    expected: Facts,
    copy: Facts,
    bytes: u64,
}

/// An item that is about to get its name.
struct Place<'a> {
    from: PathBuf,
    /// Set when the item is open.
    file: Option<&'a File>,
    to: PathBuf,
    action: Option<Action>,
    folder: bool,
    /// `from` is a temporary name or a place in the recycle bin, and what it holds is complete.
    prepared: bool,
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
    /// This operation had brought the replaced item, too.
    own: bool,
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

/// Limits of one group. Larger groups save little and delay the first results.
const FILES: usize = 64;
const BYTES: u64 = 64 << 20;
const TIME: Duration = Duration::from_millis(500);
const LARGE: u64 = 8 << 20;
/// Larger files gain nothing from staying open.
const SMALL: u64 = 1 << 20;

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

    /// `None` when it was cancelled or failed.
    fn copy(&self, Job { item, action }: Job) -> Option<Copied> {
        let with = self.with;
        with.control.check().ok()?;
        with.watch.current(&with.known(&item.source));
        let mut bytes = 0;
        let result = (|| {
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
            let mut step = |more| {
                bytes += more;
                with.control.moved(more)
            };
            let mut file = None;
            if item.facts.kind == ItemKind::File && item.facts.size <= SMALL {
                file = with.disk.copy_open(&item.source, &temporary, &mut step)?;
            }
            if file.is_none() {
                with.disk.copy(&item.source, &temporary, &mut step)?;
            }
            Ok((expected, temporary, file))
        })();
        match result {
            Ok((expected, temporary, file)) => Some(Copied {
                item,
                action,
                temporary,
                file,
                expected,
                copy: expected,
                bytes,
            }),
            Err(error) => {
                with.control.forget(bytes);
                self.fail(item, error);
                None
            }
        }
    }

    fn temporary_name(&self, folder: &Path) -> PathBuf {
        let number = self.temporary.fetch_add(1, Ordering::Relaxed);
        folder.join(format!("{}{number}.tmp", self.with.recorder.prefix()))
    }

    fn commit(&self, group: Vec<Copied>) {
        let with = self.with;
        let written = self.flush_all(
            (group.iter())
                .map(|copied| (copied.file.as_ref(), &*copied.temporary))
                .collect(),
        );
        let mut good = vec![];
        for (mut copied, written) in group.into_iter().zip(written) {
            match written.and_then(|()| self.check(&copied)) {
                Ok(facts) => {
                    copied.copy = facts;
                    good.push(copied);
                }
                Err(error) => self.discard(copied, error),
            }
        }
        let places = good.iter().map(|copied| {
            let source = copied.item.source.clone();
            let stamp = Stamp::of(Path::new(""), &copied.copy);
            Place {
                from: copied.temporary.clone(),
                file: copied.file.as_ref(),
                to: copied.item.target.clone(),
                action: copied.action,
                folder: false,
                prepared: true,
                record: copied.item.root.is_none().then_some((source, stamp)),
            }
        });
        let placed = self.place(places.collect());
        let mut arrived = vec![];
        for (mut copied, placed) in good.into_iter().zip(placed) {
            match placed {
                Ok(placed) => arrived.push((copied, placed)),
                Err(NotPlaced::Failed(error)) => self.discard(copied, error),
                Err(NotPlaced::OtherDrive) => self.discard(copied, ErrorCode::Internal.into()),
                Err(NotPlaced::Taken) => {
                    copied.file = None;
                    self.remove_temporary(&copied.temporary);
                    with.control.forget(copied.bytes);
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
        let named = named.map(|(copied, placed)| (copied.file.as_ref(), &*placed.to));
        let flushed = self.flush_all(named.collect());
        let durable = if with.moving() {
            flushed
        } else {
            arrived.iter().map(|_| Ok(())).collect()
        };
        let mut settled = vec![];
        for ((mut copied, placed), durable) in arrived.into_iter().zip(durable) {
            copied.file = None;
            let removed = durable.and_then(|()| {
                if with.moving() {
                    with.disk.remove_file(&copied.item.source, &copied.expected)
                } else {
                    Ok(())
                }
            });
            self.arrive(copied, placed, removed, &mut settled);
        }
        self.settle(settled);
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
        let gone = || {
            let facts = with.disk.facts(source);
            facts.is_err_and(|e| e.kind() == ErrorKind::NotFound)
        };
        let moved = with.moving() && (removed.is_ok() || gone());
        let kept = moved || !with.moving() || !self.take_back(&copied, &mut placed);
        if kept {
            if let Some(root) = &copied.item.root {
                root.add(&placed.to, &copied.copy);
            } else {
                with.arrived(source, &placed.to, moved);
            }
        }
        let stamp = Stamp::of(Path::new(""), &copied.copy);
        if let Some(id) = placed.effect {
            // A file that took the place of another one for good cannot be undone.
            let effect = with.arrival(source, &placed.to, stamp, moved);
            let effect = (kept && !placed.lost).then_some(effect);
            settled.push((id, effect));
        }
        settled.extend(
            placed
                .cleared
                .map(|cleared| cleared.result(&copied.item.target)),
        );
        match removed {
            Err(error) if !moved => {
                if !kept {
                    with.control.forget(copied.bytes);
                }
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
        if !placed.own {
            self.with.conflicts.withdrew(&placed.to);
        }
        if let Some(cleared) = &mut placed.cleared {
            cleared.put_back(self, &copied.item.target);
        }
        true
    }

    /// Compares a copy with its source as far as that is wanted, and returns its facts.
    fn check(&self, copied: &Copied) -> Result<Facts> {
        let with = self.with;
        let temporary = &copied.temporary;
        let facts = match &copied.file {
            Some(file) => with.disk.facts_open(file, temporary),
            None => with.disk.facts(temporary),
        };
        let facts = facts.map_err(|e| failed(&e, temporary))?;
        let file = facts.kind == ItemKind::File;
        // Without comparing, a source is still not deleted for a copy of another size.
        let mut same = !file || !with.moving() || facts.size == copied.expected.size;
        if same && with.verify {
            let mut step = |_| with.control.check();
            let source = &copied.item.source;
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
        self.flush_all(files.into_iter().map(|path| (None, path)).collect())
    }

    /// The same for files of which some are open.
    fn flush_all(&self, files: Vec<(Option<&File>, &Path)>) -> Vec<Result<()>> {
        let disk = self.with.disk;
        let flush = |files: &[(Option<&File>, &Path)]| {
            let mut open = vec![];
            let mut closed = vec![];
            for (file, path) in files {
                match file {
                    Some(file) => open.push((*file, *path)),
                    None => closed.push(*path),
                }
            }
            if !closed.is_empty() {
                disk.flush(&closed)?;
            }
            if open.is_empty() {
                Ok(())
            } else {
                disk.flush_open(&open)
            }
        };
        if flush(&files).is_ok() {
            return files.iter().map(|_| Ok(())).collect();
        }
        let alone = |file: &(_, &Path)| flush(&[*file]).map_err(|e| failed(&e, file.1));
        files.iter().map(alone).collect()
    }

    fn discard(&self, mut copied: Copied, error: ErrorInfo) {
        copied.file = None;
        self.remove_temporary(&copied.temporary);
        self.with.control.forget(copied.bytes);
        self.fail(copied.item, error);
    }

    fn remove_temporary(&self, path: &Path) {
        if let Ok(facts) = self.with.disk.facts(path) {
            let _ = self.with.disk.remove_file(path, &facts);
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
                file: None,
                to: item.target.clone(),
                action: *action,
                folder: item.facts.is_folder(),
                prepared: matches!(with.mode, Mode::Place | Mode::Restore),
                record: Some((item.source.clone(), *stamp)),
            });
        let placed = self.place(places.collect());
        let mut crossing = vec![];
        let mut settled = vec![];
        for (((item, _), stamp), placed) in items.into_iter().zip(stamps).zip(placed) {
            match placed {
                Ok(placed) => {
                    with.arrived(&item.source, &placed.to, true);
                    if let Some(id) = placed.effect {
                        let effect = with.arrival(&item.source, &placed.to, stamp, true);
                        settled.push((id, (!placed.lost).then_some(effect)));
                    }
                    settled.extend(placed.cleared.map(|cleared| cleared.result(&item.target)));
                    with.control.finished_item();
                }
                Err(NotPlaced::Taken) => self.look_again(item),
                Err(NotPlaced::OtherDrive) => crossing.push(item),
                Err(NotPlaced::Failed(error)) => self.fail(item, error),
            }
        }
        self.settle(settled);
        crossing
    }

    /// Announces the new names together, then gives them one by one. The caller settles what
    /// was placed.
    fn place(&self, mut places: Vec<Place<'_>>) -> Vec<std::result::Result<Placed, NotPlaced>> {
        let mut effects = vec![];
        let mut numbers = vec![2; places.len()];
        let wanted: Vec<PathBuf> = places.iter().map(|place| place.to.clone()).collect();
        for (place, number) in places.iter_mut().zip(&mut numbers) {
            match place.action {
                Some(Action::KeepBoth) => {
                    place.to = self.free_name(&place.to, place.folder, number);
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
        mut place: Place<'_>,
        wanted: &Path,
        number: &mut u32,
        clear: Option<(u64, Existing)>,
        mut effect: Option<u64>,
    ) -> std::result::Result<Placed, NotPlaced> {
        let disk = self.with.disk;
        let mut lost = false;
        let mut cleared = None;
        let _claim = clear.is_some().then(|| self.claim(wanted));
        if let Some((id, existing)) = clear {
            match self.clear(id, wanted, &existing) {
                Ok(done) => cleared = Some(done),
                Err(NotPlaced::Failed(error))
                    if error.code == ErrorCode::NoRecycleBin
                        && !place.folder
                        && self.may_be_lost(wanted, &existing) =>
                {
                    lost = true;
                }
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
            let result = match place.file {
                _ if lost => disk.replace(&place.from, &place.to),
                Some(file) => disk.rename_open(file, &place.from, &place.to),
                None => disk.rename(&place.from, &place.to),
            };
            let Err(e) = result else {
                return Ok(Placed {
                    to: place.to,
                    effect,
                    cleared,
                    lost,
                    own: clear.is_some_and(|(_, existing)| existing.own),
                });
            };
            self.settle(effect.map(|id| (id, None)).into_iter().collect());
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
            // When the name is taken, that may be by another item of this operation.
            let taken = matches!(error, NotPlaced::Taken);
            if !taken && clear.is_some_and(|(_, existing)| !existing.own) {
                self.with.conflicts.withdrew(wanted);
            }
            self.restore(cleared, wanted);
            return Err(error);
        }
    }

    fn arrival(&self, place: &Place<'_>) -> Option<(Effect, Option<PathBuf>)> {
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
        let name = hash(&key(path.as_os_str()));
        let mut names = self
            .replaced
            .wait_while(lock(&self.replacing), |names| names.contains(&name))
            .unwrap_or_else(|e| e.into_inner());
        names.insert(name);
        Claim { run: self, name }
    }

    /// Frees a name whose recycling was announced as `effect`, if it still belongs to the item
    /// for which that was decided. Needs a [`Claim`].
    fn clear(
        &self,
        effect: u64,
        path: &Path,
        existing: &Existing,
    ) -> std::result::Result<Cleared, NotPlaced> {
        let disk = self.with.disk;
        let reason = match disk.facts(path) {
            Ok(facts) if !self.is_still(path, &facts, existing) => NotPlaced::Taken,
            Ok(_) => match disk.recycle(path) {
                Ok(bin) => {
                    return Ok(Cleared {
                        effect,
                        bin: Some(bin),
                    });
                }
                Err(error) if error.code == ErrorCode::NotFound => {
                    return Ok(Cleared { effect, bin: None });
                }
                Err(error) => NotPlaced::Failed(error),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Cleared { effect, bin: None }),
            Err(e) => NotPlaced::Failed(failed(&e, path)),
        };
        self.settle(vec![(effect, None)]);
        Err(reason)
    }

    fn is_still(&self, path: &Path, facts: &Facts, existing: &Existing) -> bool {
        facts.is_still(&existing.facts) && self.with.conflicts.has_brought(path) == existing.own
    }

    /// Whether a file may be replaced for good where there is no recycle bin. Not when this
    /// operation brought it, because its source may be gone. Prepared items can be prepared
    /// again.
    fn may_be_lost(&self, path: &Path, existing: &Existing) -> bool {
        let facts = self.with.disk.facts(path);
        (!existing.own || self.with.mode == Mode::Place)
            && facts.is_ok_and(|now| !now.is_folder() && self.is_still(path, &now, existing))
    }

    /// Frees the name of a folder or file that a new folder replaces. Needs a [`Claim`].
    pub(super) fn clear_for_folder(
        &self,
        path: &Path,
        existing: &Existing,
    ) -> std::result::Result<Cleared, NotPlaced> {
        let ids = self.announce(&[(recycled(path, PathBuf::new()), None)]);
        let ids = ids.map_err(NotPlaced::Failed)?;
        self.clear(ids.first().copied().unwrap_or_default(), path, existing)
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
