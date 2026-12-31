//! Keeps the record right for items that got another name twice.
//!
//! Effects tell where an item was before the operation and where it is after it. An item can
//! get a name in between, because it was renamed in a folder that finds its own new name taken,
//! or because it had to wait. What the transfer engine does with it, or with the folder around
//! it, then changes the effect that is there already.

use crate::effects::{Effect, Recorder, Stamp};
use crate::work::Tools;
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

#[derive(Default)]
pub(super) struct Track(Mutex<State>);

impl Clone for Track {
    fn clone(&self) -> Self {
        Self(Mutex::new(self.lock().clone()))
    }
}

#[derive(Default, Clone)]
struct State {
    /// By their paths now.
    items: HashMap<PathBuf, Tracked>,
    /// Items that got their places in the current round, all of whose moves take effect together.
    /// So their folders have not moved since, and another item of the round can have had the
    /// name before: old paths of the round do not mean these.
    fresh: HashMap<PathBuf, Tracked>,
    /// Folders around these, and some around which there is nothing any more.
    above: HashSet<PathBuf>,
    /// Sources that the transfer engine works on, with the targets.
    entries: HashMap<PathBuf, PathBuf>,
    /// Folders that will be moved later. What arrives in them is tracked.
    later: HashSet<PathBuf>,
    /// Items that are to get another place later, also after they went with a folder.
    awaited: HashSet<PathBuf>,
    /// Where the entries went, or the folders into which their contents went.
    went: HashMap<PathBuf, PathBuf>,
    /// Everything that was moved, from path to path as they were at that moment.
    moved: HashMap<PathBuf, PathBuf>,
    /// Folders that were moved as a whole, from their new to their old paths.
    homes: HashMap<PathBuf, PathBuf>,
    /// Old paths of items that moved, and of folders that were deleted.
    left: HashSet<PathBuf>,
    /// Effects that were announced in place of others, which are open as long as they are, with
    /// the others and the places in them.
    instead: HashMap<u64, Vec<(u64, PathBuf)>>,
}

#[derive(Clone)]
struct Tracked {
    /// `None` for an item that had to follow its folder and has no effect of its own yet.
    id: Option<u64>,
    /// Ends at the path that the item has now.
    effect: Effect,
    settled: bool,
    /// From an earlier attempt. The journal itself joins what follows to it.
    earlier: bool,
}

/// What a path means.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Meant {
    /// What is there now.
    Now,
    /// What was there when the current round began.
    AtFirst,
}

enum Again {
    Announced(u64),
    Changed(Effect),
}

type Results = Vec<(u64, Option<Effect>)>;

impl Track {
    /// Takes over an announced effect that already happened, but may change. Returns what is
    /// to be settled because of that.
    pub fn add(&self, id: Option<u64>, mut effect: Effect) -> Results {
        let mut state = self.lock();
        let mut results = vec![];
        if let Effect::Moved { from, .. } = &mut effect {
            let before = state.before(from, Meant::AtFirst);
            results.extend(state.leave(from, Meant::AtFirst));
            state.left.insert(before.clone());
            *from = before;
        }
        state.insert_fresh(Tracked {
            id,
            effect,
            settled: id.is_none(),
            earlier: false,
        });
        results
    }

    /// An item without an effect of its own followed its folder from one path to another.
    pub fn followed(&self, from: &Path, now: &Path) {
        let mut state = self.lock();
        if state.before(now, Meant::Now) == now {
            state.insert(Tracked {
                id: None,
                effect: Effect::Moved {
                    from: from.to_owned(),
                    to: now.to_owned(),
                    stamp: Stamp::default(),
                },
                settled: true,
                earlier: false,
            });
        }
    }

    /// Notes that an effect was announced again, because its item goes somewhere else for now.
    /// After a crash the one counts whose place has the item.
    pub fn instead(&self, id: u64, earlier: u64, place: PathBuf) {
        let mut state = self.lock();
        let mut all = state.instead.remove(&earlier).unwrap_or_default();
        all.push((earlier, place));
        state.instead.insert(id, all);
    }

    /// What to announce for an item that already has an open effect: that effect with another
    /// place, so that a crash does not leave two for one item. Or the effect that says so already.
    fn again(&self, change: &Effect) -> Option<Again> {
        let Effect::Moved { from, to, .. } = change else {
            return None;
        };
        let state = self.lock();
        let item = state.get(from, Meant::Now).filter(|item| !item.settled)?;
        let earlier = state.instead.get(&item.id?).into_iter().flatten();
        let mut same = earlier.filter(|(_, place)| place == to);
        if let Some((id, _)) = same.next() {
            return Some(Again::Announced(*id));
        }
        let mut effect = item.effect.clone();
        to.clone_into(place_mut(&mut effect));
        Some(Again::Changed(effect))
    }

    /// Ends a round.
    pub fn end_round(&self) {
        let mut state = self.lock();
        for item in std::mem::take(&mut state.fresh).into_values() {
            state.insert(item);
        }
    }

    /// Forgets an item, and returns its effect if that is not settled.
    pub fn take(&self, now: &Path) -> Option<u64> {
        let tracked = self.lock().remove(now, Meant::Now)?;
        tracked.id.filter(|_| !tracked.settled)
    }

    /// Notes from where a folder came.
    pub fn came(&self, from: &Path, to: &Path) {
        self.lock().homes.insert(to.to_owned(), from.to_owned());
    }

    /// `entries` are sources and targets of the next transfer, `later` the sources after that,
    /// and `awaited` those of moves that have to wait for it.
    pub fn begin(
        &self,
        entries: HashMap<PathBuf, PathBuf>,
        later: HashSet<PathBuf>,
        awaited: HashSet<PathBuf>,
    ) {
        let mut state = self.lock();
        state.entries = entries;
        state.later = later;
        state.awaited = awaited;
        state.went.clear();
        state.moved.clear();
    }

    /// Where the entry of a transfer went, or, for a folder, its contents.
    pub fn went(&self, source: &Path) -> Option<PathBuf> {
        self.lock().went.get(source).cloned()
    }

    /// Where a path leads after the transfer, if somewhere else.
    pub fn now(&self, path: &Path) -> Option<PathBuf> {
        let state = self.lock();
        path.ancestors().find_map(|above| {
            let now = state.moved.get(above)?;
            path.strip_prefix(above).ok().map(|below| join(now, below))
        })
    }

    /// Settles what is still open, and keeps only items for which `again` says that something
    /// may happen to them in another attempt.
    pub fn close(&self, recorder: &dyn Recorder, again: impl Fn(&Path) -> bool) {
        self.end_round();
        let mut state = self.lock();
        let open = state.items.values_mut().filter(|item| !item.settled);
        let mut settled: Results = open
            .filter_map(|item| {
                item.settled = true;
                Some((item.id?, Some(item.effect.clone())))
            })
            .collect();
        state.with_earlier(&mut settled);
        if !settled.is_empty() {
            // The disk is changed already. What is not settled now is after a restart.
            let _ = recorder.settle(&settled);
        }
        let items = std::mem::take(&mut state.items);
        *state = State {
            homes: std::mem::take(&mut state.homes),
            left: std::mem::take(&mut state.left),
            instead: std::mem::take(&mut state.instead),
            ..State::default()
        };
        for (now, mut item) in items {
            if now.ancestors().any(&again) {
                item.earlier = item.id.is_some();
                state.insert(item);
            }
        }
    }

    /// Translates results that say what happened from one name to the next one into what they
    /// mean for the operation.
    pub fn settle(&self, results: &[(u64, Option<Effect>)]) -> Results {
        self.translate(results, Meant::Now)
    }

    /// As [`Track::settle`], for the moves of a round itself, which take effect together.
    pub fn settle_round(&self, results: &[(u64, Option<Effect>)]) -> Results {
        self.translate(results, Meant::AtFirst)
    }

    fn translate(&self, results: &[(u64, Option<Effect>)], meant: Meant) -> Results {
        let mut state = self.lock();
        let mut all = Vec::with_capacity(results.len());
        for (id, effect) in results {
            match effect {
                Some(effect) => state.settle(*id, effect.clone(), meant, &mut all),
                None => all.push((*id, None)),
            }
        }
        // What is in a folder and was not moved itself goes with it.
        for (_, effect) in results {
            if let Some(Effect::Moved { from, to, .. }) = effect {
                state.follow(from, to, &mut all);
            }
        }
        state.with_earlier(&mut all);
        all
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl State {
    /// Adds the effects that were announced before the settled ones, for the same items.
    fn with_earlier(&mut self, results: &mut Results) {
        if !self.instead.is_empty() {
            let earlier = results.iter().filter_map(|(id, _)| self.instead.remove(id));
            let mut earlier: Vec<_> = earlier.flatten().map(|(id, _)| (id, None)).collect();
            // One of them may have been used again.
            let settled: HashSet<u64> = results.iter().map(|(id, _)| *id).collect();
            earlier.retain(|(id, _)| !settled.contains(id));
            results.extend(earlier);
        }
    }

    /// The item with this path.
    fn get(&self, path: &Path, meant: Meant) -> Option<&Tracked> {
        let fresh = self.fresh.get(path).filter(|_| meant == Meant::Now);
        fresh.or_else(|| self.items.get(path))
    }

    fn remove(&mut self, path: &Path, meant: Meant) -> Option<Tracked> {
        let fresh = match meant {
            Meant::Now => self.fresh.remove(path),
            Meant::AtFirst => None,
        };
        fresh.or_else(|| self.items.remove(path))
    }

    fn insert_fresh(&mut self, item: Tracked) {
        self.fresh.insert(place(&item.effect).to_owned(), item);
    }

    fn insert(&mut self, item: Tracked) {
        let now = place(&item.effect).to_owned();
        for folder in now.ancestors().skip(1) {
            if !self.above.insert(folder.to_owned()) {
                break;
            }
        }
        self.items.insert(now, item);
    }

    /// Where an item was before the operation, or, if an earlier attempt gave it its name, before
    /// this one.
    fn before(&self, now: &Path, meant: Meant) -> PathBuf {
        if self.items.is_empty() && self.fresh.is_empty() {
            return now.to_owned();
        }
        let found = now.ancestors().find_map(|above| {
            let item = self.get(above, meant)?;
            match &item.effect {
                Effect::Moved { .. } if item.earlier && above == now => Some(now.to_owned()),
                Effect::Moved { from, .. } => {
                    now.strip_prefix(above).ok().map(|below| join(from, below))
                }
                _ => None,
            }
        });
        found.unwrap_or_else(|| now.to_owned())
    }

    /// An item gets another name than the one it was tracked with, so that its effect until
    /// then is part of another one.
    fn leave(&mut self, now: &Path, meant: Meant) -> Option<(u64, Option<Effect>)> {
        let item = self.remove(now, meant)?;
        item.id.filter(|_| !item.earlier).map(|id| (id, None))
    }

    /// Finds out to which entry of the transfer something belongs that left `from`, for `to` if
    /// it is there as a whole.
    fn note(&mut self, from: &Path, to: Option<&Path>) {
        if let Some(to) = to.filter(|_| self.entries.contains_key(from)) {
            // The name may be another one than was wanted.
            self.went.insert(from.to_owned(), to.to_owned());
            return;
        }
        let entry = |above: &Path| self.entries.get_key_value(above);
        if let Some((source, target)) = from.ancestors().find_map(entry)
            && !self.went.contains_key(source)
        {
            self.went.insert(source.clone(), target.clone());
        }
    }

    fn settle(&mut self, id: u64, effect: Effect, meant: Meant, results: &mut Results) {
        let effect = match effect {
            Effect::Moved { from, to, stamp } => {
                self.note(&from, Some(&to));
                self.moved.insert(from.clone(), to.clone());
                if stamp.items != 1 || stamp == Stamp::empty_folder() {
                    let before = self.before(&from, meant);
                    self.homes.insert(to.clone(), before);
                }
                let mut arrived = Tracked {
                    id: Some(id),
                    effect: Effect::Moved {
                        from: self.before(&from, meant),
                        to: to.clone(),
                        stamp,
                    },
                    settled: true,
                    earlier: false,
                };
                if self.is_new(&from, meant)
                    && let Some(mut new) = self.remove(&from, meant)
                {
                    // Still new, whatever its name was in between.
                    results.push((id, None));
                    *place_mut(&mut new.effect) = to.clone();
                    arrived = Tracked {
                        settled: true,
                        ..new
                    };
                }
                results.extend(self.leave(&from, meant));
                if let Effect::Moved { from, to, .. } = &arrived.effect {
                    if meant == Meant::Now && self.is_home(from, to) {
                        // It never left, as far as anybody can tell.
                        results.push((id, None));
                        self.left.remove(from);
                        return;
                    }
                    self.left.insert(from.clone());
                }
                results.extend(arrived.id.map(|id| (id, Some(arrived.effect.clone()))));
                if meant == Meant::Now && self.awaited.contains(&from)
                    || !self.later.is_empty() && self.is_moved_later(&to)
                {
                    match meant {
                        Meant::Now => self.insert(arrived),
                        Meant::AtFirst => self.insert_fresh(arrived),
                    }
                }
                return;
            }
            Effect::FolderRemoved { path, attributes } => {
                // Its contents went one by one.
                self.note(&path, None);
                if self.is_new(&path, meant) {
                    let new = self.remove(&path, meant).and_then(|new| new.id);
                    results.extend([Some(id), new].into_iter().flatten().map(|id| (id, None)));
                    return;
                }
                let before = self.before(&path, meant);
                results.extend(self.leave(&path, meant));
                self.left.insert(before.clone());
                Effect::FolderRemoved {
                    path: before,
                    attributes,
                }
            }
            Effect::Created {
                path,
                source: Some(source),
                stamp,
            } => {
                // The original could not be deleted.
                self.note(&source, Some(&path));
                let source = Some(self.before(&source, meant));
                Effect::Created {
                    path,
                    source,
                    stamp,
                }
            }
            // Something that was in the way.
            Effect::Recycled { path, bin } => {
                let mut before = self.before(&path, meant);
                if before == path {
                    let home = path.ancestors().skip(1).find_map(|above| {
                        let home = self.homes.get(above)?;
                        path.strip_prefix(above).ok().map(|below| join(home, below))
                    });
                    before = home.unwrap_or(before);
                }
                Effect::Recycled { path: before, bin }
            }
            other @ (Effect::Created { .. }
            | Effect::Attributes { .. }
            | Effect::Replaced { .. }) => other,
        };
        results.push((id, Some(effect)));
    }

    /// Whether an item has its old path again, in the same folder as before. Another folder can
    /// have that name now.
    fn is_home(&self, from: &Path, to: &Path) -> bool {
        let mut above = from.ancestors().skip(1);
        from == to && !above.any(|above| self.left.contains(above))
    }

    /// Whether this operation created the folder.
    fn is_new(&self, now: &Path, meant: Meant) -> bool {
        let item = self.get(now, meant);
        item.is_some_and(|item| matches!(item.effect, Effect::Created { .. }))
    }

    fn follow(&mut self, from: &Path, to: &Path, results: &mut Results) {
        if !self.above.contains(from) {
            return;
        }
        let inside: Vec<PathBuf> = self
            .items
            .keys()
            .filter(|now| *now != from && now.starts_with(from))
            .cloned()
            .collect();
        for now in inside {
            let (Some(mut item), Ok(below)) = (self.items.remove(&now), now.strip_prefix(from))
            else {
                continue;
            };
            *place_mut(&mut item.effect) = join(to, below);
            if let Some(id) = item.id {
                results.push((id, Some(item.effect.clone())));
                item.settled = true;
            }
            self.insert(item);
        }
    }

    fn is_moved_later(&self, path: &Path) -> bool {
        path.ancestors()
            .skip(1)
            .any(|above| self.later.contains(above))
    }
}

/// Where the item of an effect is now.
fn place(effect: &Effect) -> &Path {
    match effect {
        Effect::Created { path, .. }
        | Effect::Moved { to: path, .. }
        | Effect::Recycled { path, .. }
        | Effect::Attributes { path, .. }
        | Effect::FolderRemoved { path, .. }
        | Effect::Replaced { path } => path,
    }
}

fn place_mut(effect: &mut Effect) -> &mut PathBuf {
    match effect {
        Effect::Created { path, .. }
        | Effect::Moved { to: path, .. }
        | Effect::Recycled { path, .. }
        | Effect::Attributes { path, .. }
        | Effect::FolderRemoved { path, .. }
        | Effect::Replaced { path } => path,
    }
}

/// `join` would add a separator after an item that has nothing below it.
pub(super) fn join(path: &Path, below: &Path) -> PathBuf {
    if below.as_os_str().is_empty() {
        path.to_owned()
    } else {
        path.join(below)
    }
}

/// What the transfer engine records, seen from before the operation.
pub(super) struct Tracking<'a, 't> {
    pub tools: &'a Tools<'t>,
    pub track: &'a Track,
}

impl Recorder for Tracking<'_, '_> {
    fn prefix(&self) -> &str {
        self.tools.recorder.prefix()
    }

    fn staging(&self, folder: &Path) -> Result<()> {
        self.tools.recorder.staging(folder)
    }

    /// After a crash the names count that the disk has, so most stay as they are.
    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        let again = |(change, through): &(Effect, Option<PathBuf>)| match through {
            // Not for a copy.
            Some(_) => None,
            None => self.track.again(change),
        };
        let again: Vec<_> = changes.iter().map(again).collect();
        if again.iter().all(Option::is_none) {
            return self.tools.recorder.announce(changes);
        }
        let mut rest = vec![];
        for (change, again) in changes.iter().zip(&again) {
            match again {
                None => rest.push(change.clone()),
                Some(Again::Changed(effect)) => rest.push((effect.clone(), None)),
                Some(Again::Announced(_)) => {}
            }
        }
        let mut ids = self.tools.recorder.announce(&rest)?.into_iter();
        let ids = again.iter().filter_map(|again| match again {
            Some(Again::Announced(id)) => Some(*id),
            _ => ids.next(),
        });
        Ok(ids.collect())
    }

    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
        let all = self.track.settle(results);
        self.tools.recorder.settle(&all)
    }

    fn reversed(&self, effects: &[u64]) -> Result<()> {
        self.tools.recorder.reversed(effects)
    }

    fn kept(&self, effect: u64, stamp: Stamp) -> Result<()> {
        self.tools.recorder.kept(effect, stamp)
    }

    fn refine(&self, effect: u64, parts: &[Effect]) -> Result<Vec<u64>> {
        self.tools.recorder.refine(effect, parts)
    }
}
