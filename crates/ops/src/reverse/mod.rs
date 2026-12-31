//! Undoes an operation, or does again what was undone, which is the same with the effects of
//! undoing.
//!
//! First every effect is compared with the disk. When something was changed since, nothing is
//! done. The rest follows in an order in which every name is free when it is needed:
//!
//! 1. new items go to the recycle bin, and when one of them cannot, those before it come back
//!    and nothing is undone;
//! 2. moved items go back, new empty folders are deleted and deleted ones created again, all
//!    of which the arranging of items does together;
//! 3. recycled items come back;
//! 4. attributes are set back.
//!
//! Nothing is deleted for good except folders that are empty. Recycled items leave the recycle bin
//! before a new one goes there, see [`crate::room`]. Where one is gone, because it was replaced for
//! good or somebody emptied the bin, the item that took its place stays: one of the two is always
//! left. Doing again what was undone never replaces for good: what the bin does not take fails
//! alone.
//!
//! What an item needs that could not be done keeps that item from being touched. It is tried
//! again together with what failed.

mod check;
#[cfg(test)]
mod tests;

use crate::arrange::{Arrange, Relocation};
use crate::effects::{Effect, Stamp};
use crate::names::{folders, key};
use crate::paths::{failed, shown};
use crate::recycle;
use crate::stamp::{stamp_of, stamp_without};
use crate::transfer::Phase;
use crate::work::{Tools, Work};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub struct Reverse {
    /// Until they are checked.
    effects: Vec<(u64, Effect)>,
    /// New items.
    created: Vec<Created>,
    arrange: Arrange,
    /// Moves that wait because their names are taken by new items.
    held: Vec<Relocation>,
    /// Folders that are created again or deleted, with their effects.
    folders: Vec<(u64, PathBuf, bool)>,
    recycled: Vec<Recycled>,
    attributes: Vec<Attributes>,
    moved: Vec<Moved>,
    /// Keys of everything that was new, see [`stamp_without`].
    arrivals: HashSet<Vec<u16>>,
    /// Effects of folders that went back only in part.
    partial: Vec<u64>,
    /// Items that were counted in this attempt.
    finished: i64,
    redoing: bool,
}

struct Created {
    id: u64,
    path: PathBuf,
    stamp: Stamp,
    /// Holds items that were moved into it, and that must leave first.
    holds: bool,
}

/// A new item that is in the recycle bin.
struct Gone {
    item: Created,
    id: u64,
    bin: PathBuf,
}

struct Moved {
    id: u64,
    /// The key of the new path.
    new: Vec<u16>,
    now: PathBuf,
    back: PathBuf,
}

struct Recycled {
    id: u64,
    path: PathBuf,
    bin: PathBuf,
}

struct Attributes {
    id: u64,
    path: PathBuf,
    before: u32,
    after: u32,
}

/// Changes that are recorded together.
const GROUP: usize = 64;

impl Reverse {
    /// `effects` come from the journal, see `Reversal`.
    pub fn new(effects: Vec<(u64, Effect)>) -> Self {
        Self {
            effects,
            created: vec![],
            arrange: Arrange::default(),
            held: vec![],
            folders: vec![],
            recycled: vec![],
            attributes: vec![],
            moved: vec![],
            arrivals: HashSet::new(),
            partial: vec![],
            finished: 0,
            redoing: false,
        }
    }

    /// Does again what was undone.
    pub fn redoing(self, redoing: bool) -> Self {
        Self { redoing, ..self }
    }

    /// Sorts the effects by what has to be done.
    fn sort(&mut self) {
        let mut creates = vec![];
        let mut removals = vec![];
        let mut moves = vec![];
        for (id, effect) in std::mem::take(&mut self.effects) {
            match effect {
                // Deleted instead of recycled, because it can be created again just as well.
                Effect::Created { path, stamp, .. } if stamp == Stamp::empty_folder() => {
                    self.folders.push((id, path.clone(), false));
                    removals.push(path);
                }
                Effect::Created { path, stamp, .. } => self.created.push(Created {
                    id,
                    path,
                    stamp,
                    holds: false,
                }),
                Effect::Moved { from, to, .. } => {
                    self.moved.push(Moved {
                        id,
                        new: key(to.as_os_str()),
                        now: to.clone(),
                        back: from.clone(),
                    });
                    moves.push(Relocation { from: to, to: from });
                }
                Effect::Recycled { path, bin } => {
                    self.recycled.push(Recycled { id, path, bin });
                }
                Effect::FolderRemoved { path, attributes } => {
                    self.folders.push((id, path.clone(), true));
                    creates.push((path, attributes));
                }
                Effect::Attributes {
                    path,
                    before,
                    after,
                } => self.attributes.push(Attributes {
                    id,
                    path,
                    before,
                    after,
                }),
                Effect::Replaced { .. } => {}
            }
        }
        // A folder that comes back itself need not be created.
        let returning: HashSet<Vec<u16>> = moves.iter().map(|m| key(m.to.as_os_str())).collect();
        creates.retain(|(path, _)| !returning.contains(&key(path.as_os_str())));
        // The folders above come first. What is inside is deleted before.
        creates.sort_by_key(|(path, _)| path.as_os_str().len());
        self.recycled
            .sort_by_key(|item| item.path.as_os_str().len());
        self.created
            .sort_by_key(|item| std::cmp::Reverse(item.path.as_os_str().len()));
        let mut above: HashSet<Vec<u16>> = HashSet::new();
        for item in &self.moved {
            for folder in folders(&item.new) {
                if !above.insert(folder.to_vec()) {
                    break;
                }
            }
        }
        for item in &mut self.created {
            item.holds = above.contains(&key(item.path.as_os_str()));
        }
        let created = self.created.iter().map(|item| key(item.path.as_os_str()));
        let created = created.chain(removals.iter().map(|path| key(path.as_os_str())));
        self.arrivals = created.collect();
        self.arrivals
            .extend(self.moved.iter().map(|item| item.new.clone()));
        self.arrange = Arrange::reversing(creates, removals);
        self.held = moves;
    }

    /// Takes away new items. `holds` chooses those that held moved ones.
    fn take_away(
        &mut self,
        tools: &Tools<'_>,
        holds: bool,
        errors: &mut Vec<ErrorInfo>,
    ) -> Result<()> {
        let all = std::mem::take(&mut self.created);
        let (mut now, later) = all.into_iter().partition::<Vec<_>, _>(|c| c.holds == holds);
        self.created = later;
        if holds {
            // An item that could not leave would go to the recycle bin with the folder.
            let mut inside = HashSet::new();
            let held = self.held.iter().map(|m| &*m.from);
            for path in self.arrange.unfinished().chain(held) {
                let key = key(path.as_os_str());
                inside.extend(folders(&key).map(<[u16]>::to_vec));
            }
            let stays = |item: &Created| inside.contains(&key(item.path.as_os_str()));
            let (stay, go) = now.into_iter().partition(stays);
            self.created.extend::<Vec<_>>(stay);
            now = go;
        }
        let mut gone = vec![];
        while !now.is_empty() {
            let rest = now.split_off(now.len().min(GROUP));
            let group = std::mem::replace(&mut now, rest);
            let result = self.take_group(tools, group, &mut gone, errors);
            let Err(error) = result else {
                continue;
            };
            self.created.append(&mut now);
            if error.code != ErrorCode::NoRecycleBin {
                return Err(error);
            }
            if holds {
                // The rest is undone already.
                errors.push(error);
            } else {
                self.bring_back(tools, gone);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Recycles some items. When undoing, fails with `noRecycleBin` as soon as one of them would
    /// be deleted for good; those that went before are in `gone`.
    fn take_group(
        &mut self,
        tools: &Tools<'_>,
        group: Vec<Created>,
        gone: &mut Vec<Gone>,
        errors: &mut Vec<ErrorInfo>,
    ) -> Result<()> {
        let recycled = |path: &Path, bin| Effect::Recycled {
            path: path.to_owned(),
            bin,
        };
        let changes: Vec<_> = group
            .iter()
            .map(|item| (recycled(&item.path, PathBuf::new()), None))
            .collect();
        let ids = match announce(tools, &changes) {
            Ok(ids) => ids,
            Err(error) => {
                self.created.extend(group);
                return Err(error);
            }
        };
        let mut settled = vec![];
        let mut result = Ok(());
        for (item, id) in group.into_iter().zip(ids) {
            if result.is_ok() {
                result = tools.control.check();
            }
            if result.is_err() {
                self.created.push(item);
                settled.push((id, None));
                continue;
            }
            tools.watch.current(&item.path);
            let bin = match tools.disk.recycle(&item.path) {
                Ok(bin) => bin,
                Err(error) => {
                    settled.push((id, None));
                    if error.code == ErrorCode::NoRecycleBin && !self.redoing {
                        self.created.push(item);
                        result = Err(error);
                    } else {
                        self.give_up(tools, item, error, errors);
                    }
                    continue;
                }
            };
            // Looked at again, now that nobody writes to it any more: since the first time it
            // can have been changed.
            let found = stamp_of(tools.disk, &bin, &mut || Ok(()));
            if found.is_ok_and(|found| found != item.stamp) {
                let error = ErrorInfo::new(ErrorCode::Changed).at(shown(&item.path));
                if tools.disk.unrecycle(&bin, &item.path).is_ok() {
                    settled.push((id, None));
                    self.give_up(tools, item, error, errors);
                    continue;
                }
                // Something new has the name, so it stays in the recycle bin.
                errors.push(error);
            }
            tools.watch.removed(&item.path);
            self.finished(tools);
            settled.push((id, Some(recycled(&item.path, bin.clone()))));
            gone.push(Gone { item, id, bin });
        }
        let _ = tools.recorder.settle(&settled);
        result
    }

    /// Takes items out of the recycle bin again, because not all of them could go there.
    fn bring_back(&mut self, tools: &Tools<'_>, gone: Vec<Gone>) {
        for Gone { item, id, bin } in gone.into_iter().rev() {
            let deleted = recycle::deleted(&bin);
            if tools.disk.unrecycle(&bin, &item.path).is_ok() {
                tools.watch.restored(&item.path, &item.path, deleted);
                // In this order, or a crash in between would hide that it is there.
                let _ = tools
                    .recorder
                    .kept(item.id, item.stamp)
                    .and_then(|()| tools.recorder.settle(&[(id, None)]));
                self.created.push(item);
            }
        }
    }

    fn finished(&mut self, tools: &Tools<'_>) {
        self.finished += 1;
        tools.control.finished_item();
    }

    fn give_up(
        &mut self,
        tools: &Tools<'_>,
        item: Created,
        error: ErrorInfo,
        errors: &mut Vec<ErrorInfo>,
    ) {
        self.finished(tools);
        errors.push(error);
        self.created.push(item);
    }

    fn go_back(&mut self, tools: &Tools<'_>, errors: &mut Vec<ErrorInfo>) -> Result<()> {
        // A new item that is still there keeps its name from the one that had it.
        let taken: HashSet<Vec<u16>> = self
            .created
            .iter()
            .filter(|item| !item.holds)
            .map(|item| key(item.path.as_os_str()))
            .collect();
        let held = std::mem::take(&mut self.held);
        let (held, go) = held
            .into_iter()
            .partition(|m| taken.contains(&key(m.to.as_os_str())));
        self.held = held;
        self.arrange.add(go);
        // They are not empty, and what is in them has its own error.
        let mut full = HashSet::new();
        for item in &self.held {
            full.extend(folders(&key(item.from.as_os_str())).map(<[u16]>::to_vec));
        }
        self.arrange.keep(&full);
        let result = self.arrange.run(tools);
        // An empty folder may have come back, or be gone, without this operation.
        let mut done = vec![];
        self.folders.retain(|(id, path, back)| {
            let there = tools.disk.facts(path);
            let is_there = there.as_ref().is_ok_and(|facts| facts.is_folder());
            let is_gone = there.is_err_and(|e| e.kind() == ErrorKind::NotFound);
            let as_wanted = if *back { is_there } else { is_gone };
            if as_wanted {
                done.push(*id);
            }
            !as_wanted
        });
        if !done.is_empty() {
            let _ = tools.recorder.reversed(&done);
        }
        self.note_parts(tools);
        errors.extend(result?);
        Ok(())
    }

    /// Folders that go to another drive can come back in part, and count as moved then.
    fn note_parts(&mut self, tools: &Tools<'_>) {
        let in_parts = self.arrange.in_parts();
        let in_parts: HashSet<Vec<u16>> = in_parts.map(|path| key(path.as_os_str())).collect();
        let mut complete = std::mem::take(&mut self.partial);
        if in_parts.is_empty() && complete.is_empty() {
            return;
        }
        for item in &self.moved {
            if in_parts.contains(&item.new) {
                complete.retain(|id| *id != item.id);
                let stamp = stamp_without(tools.disk, &item.now, &self.arrivals, &mut || Ok(()));
                if let Ok(stamp) = stamp
                    && tools.recorder.kept(item.id, stamp).is_ok()
                {
                    self.partial.push(item.id);
                }
            }
        }
        if !complete.is_empty() {
            let _ = tools.recorder.reversed(&complete);
        }
    }

    /// Takes items out of the recycle bin.
    fn restore(&mut self, tools: &Tools<'_>, errors: &mut Vec<ErrorInfo>) -> Result<()> {
        let created = self.created.iter().map(|item| &*item.path);
        let taken: HashSet<Vec<u16>> = created
            .chain(self.arrange.unfinished())
            .chain(self.held.iter().map(|m| &*m.from))
            .map(|path| key(path.as_os_str()))
            .collect();
        let all = std::mem::take(&mut self.recycled);
        let (held, mut now) = all
            .into_iter()
            .partition::<Vec<_>, _>(|item| taken.contains(&key(item.path.as_os_str())));
        self.recycled = held;
        while !now.is_empty() {
            let rest = now.split_off(now.len().min(GROUP));
            let group = std::mem::replace(&mut now, rest);
            if let Err(error) = tools.control.check() {
                self.recycled.extend(group);
                self.recycled.append(&mut now);
                return Err(error);
            }
            if let Err(error) = self.restore_group(tools, group, errors) {
                self.recycled.append(&mut now);
                return Err(error);
            }
        }
        Ok(())
    }

    fn restore_group(
        &mut self,
        tools: &Tools<'_>,
        group: Vec<Recycled>,
        errors: &mut Vec<ErrorInfo>,
    ) -> Result<()> {
        let mut changes = vec![];
        let mut items = vec![];
        let mut elsewhere = vec![];
        let mut group = group.into_iter();
        let mut result = Ok(());
        while let Some(item) = group.next() {
            let path = self.place_now(tools, &item.path);
            let there = tools.disk.facts(&path).ok();
            if there.is_some_and(|there| {
                let recycled = tools.disk.facts(&item.bin);
                !there.is_folder() && recycled.is_ok_and(|facts| facts.same_state(&there))
            }) {
                // It was only one of two copies, and the other one came back with its folder.
                self.finished(tools);
                elsewhere.push(item.id);
                continue;
            }
            match stamp_of(tools.disk, &item.bin, &mut || tools.control.check()) {
                Ok(stamp) => {
                    let effect = Effect::Created {
                        path: path.clone(),
                        source: None,
                        stamp,
                    };
                    changes.push((effect, Some(item.bin.clone())));
                    items.push((item, path));
                }
                Err(error) if error.code == ErrorCode::Cancelled => {
                    self.recycled.push(item);
                    self.recycled.extend(group);
                    result = Err(error);
                    break;
                }
                Err(error) => {
                    self.finished(tools);
                    errors.push(error.at(shown(&item.path)));
                    self.recycled.push(item);
                }
            }
        }
        let ids = match announce(tools, &changes) {
            Ok(ids) => ids,
            Err(error) => {
                self.recycled
                    .extend(items.into_iter().map(|(item, _)| item));
                let _ = tools.recorder.reversed(&elsewhere);
                return Err(error);
            }
        };
        let mut settled = vec![];
        for (((item, path), id), (effect, _)) in items.into_iter().zip(ids).zip(changes) {
            tools.watch.current(&path);
            self.finished(tools);
            let deleted = recycle::deleted(&item.bin);
            match tools.disk.unrecycle(&item.bin, &path) {
                Ok(()) => {
                    tools.watch.restored(&item.path, &path, deleted);
                    settled.push((id, Some(effect)));
                    if path != item.path {
                        elsewhere.push(item.id);
                    }
                }
                Err(e) => {
                    settled.push((id, None));
                    errors.push(failed(&e, &path));
                    self.recycled.push(item);
                }
            }
        }
        let _ = tools.recorder.settle(&settled);
        if !elsewhere.is_empty() {
            let _ = tools.recorder.reversed(&elsewhere);
        }
        result
    }

    /// Where an item belongs whose folder went back to another place.
    fn place_now(&self, tools: &Tools<'_>, path: &Path) -> PathBuf {
        let folder = path.parent().unwrap_or(path);
        if self.moved.is_empty() || tools.disk.facts(folder).is_ok() {
            return path.to_owned();
        }
        self.before(folder, path)
    }

    /// The path that `path` had before `inner`, a folder above it or the item itself, moved
    /// with one of those above.
    fn before(&self, inner: &Path, path: &Path) -> PathBuf {
        for above in inner.ancestors() {
            let wanted = key(above.as_os_str());
            if let Some(item) = self.moved.iter().find(|item| item.new == wanted)
                && let Ok(below) = path.strip_prefix(above)
            {
                // Joining nothing would add a separator, with which no file is found.
                return if below.as_os_str().is_empty() {
                    item.back.clone()
                } else {
                    item.back.join(below)
                };
            }
        }
        path.to_owned()
    }

    fn set_back(&mut self, tools: &Tools<'_>, errors: &mut Vec<ErrorInfo>) -> Result<()> {
        let mut now = std::mem::take(&mut self.attributes);
        while !now.is_empty() {
            let rest = now.split_off(now.len().min(GROUP));
            let group = std::mem::replace(&mut now, rest);
            if let Err(error) = tools.control.check() {
                self.attributes.extend(group);
                self.attributes.append(&mut now);
                return Err(error);
            }
            // The item may have got its old name back.
            let place = |item: &Attributes| {
                if self.moved.is_empty() || tools.disk.facts(&item.path).is_ok() {
                    return item.path.clone();
                }
                self.before(&item.path, &item.path)
            };
            let places: Vec<PathBuf> = group.iter().map(place).collect();
            let back = |item: &Attributes, path: &Path| Effect::Attributes {
                path: path.to_owned(),
                before: item.after,
                after: item.before,
            };
            let changes: Vec<_> = group
                .iter()
                .zip(&places)
                .map(|(item, path)| (back(item, path), None))
                .collect();
            let ids = match announce(tools, &changes) {
                Ok(ids) => ids,
                Err(error) => {
                    self.attributes.extend(group);
                    self.attributes.append(&mut now);
                    return Err(error);
                }
            };
            let mut settled = vec![];
            let mut elsewhere = vec![];
            for ((item, path), id) in group.into_iter().zip(places).zip(ids) {
                self.finished(tools);
                let changed = item.before ^ item.after;
                let result = tools.disk.facts(&path).and_then(|facts| {
                    let attributes = (facts.attributes & !changed) | (item.before & changed);
                    tools.disk.set_attributes(&path, attributes)
                });
                settled.push((id, result.is_ok().then(|| back(&item, &path))));
                if let Err(e) = result {
                    errors.push(failed(&e, &path));
                    self.attributes.push(item);
                } else if path != item.path {
                    elsewhere.push(item.id);
                }
            }
            let _ = tools.recorder.settle(&settled);
            if !elsewhere.is_empty() {
                let _ = tools.recorder.reversed(&elsewhere);
            }
        }
        Ok(())
    }
}

impl Work for Reverse {
    /// Fails with `changed` before anything is done when an item is no longer as the operation
    /// left it.
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        if !self.effects.is_empty() {
            tools.watch.phase(Phase::Preparing);
            let stays = check::settled(tools, &self.effects)?;
            let taken_back = |(id, _): &&(u64, Effect)| !stays.contains_key(id);
            let effects: Vec<_> = self.effects.iter().filter(taken_back).cloned().collect();
            let merges = check::check(tools, &effects);
            let merges = merges.map_err(|error| check::unless_away(tools, error))?;
            let left_alone = check::leave(tools, &mut self.effects, &stays)?;
            tools.watch.total(left_alone as i64, 0);
            (0..left_alone).for_each(|_| tools.control.finished_item());
            tools.control.skipped_items(left_alone);
            check::split(tools, &mut self.effects, merges)?;
            self.sort();
            let places = self.recycled.iter().map(|item| item.bin.clone());
            tools.disk.hold(&places.collect::<Vec<_>>());
        }
        tools.watch.phase(Phase::Running);
        let items = self.created.len() + self.recycled.len() + self.attributes.len();
        tools.watch.total(items as i64, 0);
        self.finished = 0;
        let mut errors = vec![];
        self.take_away(tools, false, &mut errors)?;
        self.go_back(tools, &mut errors)?;
        self.take_away(tools, true, &mut errors)?;
        self.restore(tools, &mut errors)?;
        self.set_back(tools, &mut errors)?;
        // Items that were not touched because of others.
        tools.watch.total(self.finished - items as i64, 0);
        Ok(errors)
    }
}

fn announce(tools: &Tools<'_>, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
    if changes.is_empty() {
        return Ok(vec![]);
    }
    let ids = tools.recorder.announce(changes)?;
    if ids.len() == changes.len() {
        Ok(ids)
    } else {
        Err(ErrorCode::Internal.into())
    }
}
