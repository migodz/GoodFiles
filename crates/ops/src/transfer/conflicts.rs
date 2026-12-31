//! Items whose name is taken, and what the user decided about them.

use super::{Decision, Item};
use crate::disk::{Disk, Facts, ItemKind};
use crate::names::{folders, key};
use crate::paths::shown;
use gf_contracts::ops::{Conflict, ConflictDecision, FileFacts, Resolution};
use gf_contracts::{ErrorCode, FileKind, path_text};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Shared by the threads of an operation and the command that brings the decisions, which may
/// arrive at any time.
pub struct Conflicts {
    state: Mutex<State>,
    changed: Condvar,
}

/// A decision for all conflicts that are not decided one by one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rest {
    pub resolution: Resolution,
    /// The user agreed that files which the recycle bin does not take are lost.
    pub for_good: bool,
}

impl Rest {
    /// `kept` tells whether the recycle bin takes the existing file, as far as that is known.
    fn allows(&self, action: &Action, kept: Option<bool>) -> bool {
        self.for_good || !matches!(action, Action::Replace(_)) || kept == Some(true)
    }

    fn may_replace(&self) -> bool {
        matches!(self.resolution, Resolution::Replace | Resolution::KeepNewer)
    }
}

impl From<Resolution> for Rest {
    fn from(resolution: Resolution) -> Self {
        Self {
            resolution,
            for_good: false,
        }
    }
}

#[derive(Default)]
struct State {
    last: u32,
    open: Vec<Held>,
    /// How many of these, from the first one on, need not be compared any more. Looking through
    /// all of them for each next one would take longer than comparing.
    compared: usize,
    /// Hashes of the names for keeping both, of all open conflicts.
    promised: HashSet<u64>,
    decided: Vec<Item>,
    rest: Option<Rest>,
    /// Hashes of the paths that this operation gave to an item, as far as they are not inside
    /// one of them, and how often. Two that are the same by chance only mean that nothing is
    /// replaced.
    own: HashMap<u64, u32>,
    /// The names for keeping both that the user was told before the transfer of these sources.
    told: HashMap<PathBuf, PathBuf>,
    /// Names are compared with the target before anything is written, and the work waits until
    /// the user has decided about all that are taken.
    first: bool,
    /// There is nobody to ask: the decision for all others counts for everything.
    silent: bool,
}

pub(super) struct Held {
    pub id: u32,
    pub item: Item,
    /// The source as it is shown.
    pub known: PathBuf,
    pub existing: Existing,
    pub identical: Option<bool>,
    /// The name that the item gets when both are kept.
    pub both: PathBuf,
    /// The size of the largest file that can be kept when it is replaced; `None` for nothing, and
    /// when the existing item is a folder that is too big.
    pub limit: Option<u64>,
}

/// What came of looking at the files of open conflicts again.
#[derive(Default)]
pub(super) struct Renewed {
    pub changed: bool,
    /// The sources have so many more bytes to copy.
    pub bytes: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    /// Some are decided, and nobody has carried that out yet.
    Decided,
    /// Only the user can go on.
    Open,
    /// None is left.
    Settled,
}

/// What to do with an item whose name is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Merge,
    /// This item and no other.
    Replace(Existing),
    KeepBoth,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Existing {
    pub facts: Facts,
    /// This operation brought it.
    pub own: bool,
    /// The user was told that it is kept when it is replaced.
    pub promised: bool,
}

impl Conflicts {
    /// `rest` decides in advance, with the limits that [`Conflicts::decide`] describes.
    pub fn new(rest: Option<Resolution>) -> Self {
        Self {
            state: Mutex::new(State {
                rest: rest.map(Rest::from),
                ..State::default()
            }),
            changed: Condvar::new(),
        }
    }

    /// The user agreed that files are lost which the recycle bin does not take.
    #[cfg(test)]
    pub fn agreed(self) -> Self {
        let rest = self.lock().rest;
        self.lock().rest = rest.map(|rest| Rest {
            for_good: true,
            ..rest
        });
        self
    }

    /// Leaves an item out whenever its name is taken, and never asks.
    pub fn leaving() -> Self {
        let conflicts = Self::new(Some(Resolution::Skip));
        conflicts.lock().silent = true;
        conflicts
    }

    /// The first run of the transfer engine asks about all taken names before it begins.
    pub fn asking_first(self) -> Self {
        self.lock().first = true;
        self
    }

    /// For another attempt at what failed: with the decision for all others that was made last,
    /// and the knowledge of what this operation has brought already. No number is used again, so
    /// that a decision that comes late finds nothing.
    pub fn again(&self) -> Self {
        let state = self.lock();
        Self {
            state: Mutex::new(State {
                last: state.last,
                rest: state.rest,
                own: state.own.clone(),
                first: state.first,
                ..State::default()
            }),
            changed: Condvar::new(),
        }
    }

    /// For an operation that begins again somewhere else: every decision is void.
    pub fn anew(&self) -> Self {
        Self {
            state: Mutex::new(State {
                last: self.lock().last,
                ..State::default()
            }),
            changed: Condvar::new(),
        }
    }

    /// Frees what only another attempt would need.
    pub fn forget(&self) {
        let mut state = self.lock();
        state.own = HashMap::new();
        state.told = HashMap::new();
        state.decided = vec![];
        if state.open.is_empty() {
            (state.open, state.promised) = (vec![], HashSet::new());
        }
    }

    #[cfg(test)]
    pub fn remembers(&self) -> usize {
        self.lock().own.len()
    }

    /// The first open conflicts, oldest first.
    pub fn open(&self, limit: usize) -> Vec<Conflict> {
        let state = self.lock();
        state.open.iter().take(limit).map(Held::describe).collect()
    }

    /// Number of all open conflicts.
    pub fn count(&self) -> usize {
        self.lock().open.len()
    }

    /// Decisions about conflicts that are no longer open are ignored. `rest` applies to all
    /// others, now and later, but never replaces a folder, anything by a folder, or what this
    /// operation itself has brought: of two sources with the same name both are kept. Neither
    /// does it apply to a conflict that came back because a file was changed, or lose a file that
    /// the recycle bin does not take, unless the user agreed. Nothing is decided when one of the
    /// decisions cannot be carried out.
    pub fn decide(&self, decisions: &[ConflictDecision], rest: Option<Rest>) -> Result<()> {
        let mut state = self.lock();
        let chosen = |held: &Held| {
            let decision = decisions.iter().find(|d| d.conflict == held.id)?;
            Some(decision.resolution)
        };
        for held in &state.open {
            if chosen(held).is_some_and(|c| held.action(c, true).is_none()) {
                return Err(ErrorCode::InvalidRequest.into());
            }
        }
        if rest.is_some() {
            state.rest = rest;
        }
        state.compared = 0;
        for mut held in std::mem::take(&mut state.open) {
            let own = chosen(&held);
            let by_rest = rest
                .filter(|_| own.is_none() && !held.item.alone)
                .filter(|rest| {
                    let action = held.action(rest.resolution, false);
                    action.is_some_and(|action| rest.allows(&action, Some(held.keeps())))
                })
                .map(|rest| rest.resolution);
            held.item.decision = own.or(by_rest).map(|resolution| Decision {
                resolution,
                about: Some(held.existing.facts),
                incoming: Some(held.item.facts),
                for_all: own.is_none(),
                promised: held.keeps(),
            });
            if held.item.decision.is_some() {
                held.item.alone = false;
                held.item.both = Some(held.both);
                state.decided.push(held.item);
            } else {
                state.open.push(held);
            }
        }
        state.promised = state.open.iter().map(|held| hash_of(&held.both)).collect();
        drop(state);
        self.changed.notify_all();
        Ok(())
    }

    /// Says what to do with an item whose name `existing` has. `Err` gives the item back when
    /// the user is to be asked, see [`Conflicts::ask`]. `kept` tells whether the recycle bin
    /// takes the existing file, as far as that is known.
    pub(super) fn judge(
        &self,
        item: Item,
        existing: &Facts,
        kept: Option<bool>,
    ) -> std::result::Result<(Item, Action), Box<Item>> {
        self.lock().judge(item, existing, kept)
    }

    /// Whether [`Conflicts::judge`] has to know what the recycle bin takes.
    pub(super) fn spares(&self) -> bool {
        let rest = self.lock().rest;
        rest.is_some_and(|rest| rest.may_replace() && !rest.for_good)
    }

    /// Asks the user, who sees the source as `known`. `both` is the name that the item gets
    /// when both are kept. Gives the item back when that was promised to another one meanwhile.
    /// `limit` as in [`Held::limit`].
    pub(super) fn ask(
        &self,
        item: Item,
        (existing, limit): (Facts, Option<u64>),
        known: PathBuf,
        both: PathBuf,
    ) -> std::result::Result<(), Box<Item>> {
        let mut state = self.lock();
        if state.promised.contains(&hash_of(&both)) {
            return Err(Box::new(item));
        }
        // The decision for all others may have come in the last moment.
        match state.judge(item, &existing, Some(is_kept(&existing, limit))) {
            Ok((mut item, _)) => {
                item.both = Some(both);
                state.decided.push(item);
            }
            Err(item) => {
                state.last += 1;
                let existing = Existing {
                    facts: existing,
                    own: state.has_brought(&item.target),
                    promised: false,
                };
                let held = Held {
                    id: state.last,
                    identical: compare(&item.facts, &existing.facts),
                    item: *item,
                    known,
                    existing,
                    both,
                    limit,
                };
                state.promised.insert(hash_of(&held.both));
                state.open.push(held);
            }
        }
        drop(state);
        self.changed.notify_all();
        Ok(())
    }

    /// Whether a name was promised for one of the open conflicts.
    pub(super) fn is_promised(&self, path: &Path) -> bool {
        self.lock().promised.contains(&hash_of(path))
    }

    /// Whoever carries this out finds out itself what was left out.
    pub(super) fn is_silent(&self) -> bool {
        self.lock().silent
    }

    /// Nothing was written yet, and all that can be asked is asked before that.
    pub fn asks_first(&self) -> bool {
        self.lock().first
    }

    /// Something is about to be written.
    pub(super) fn begin(&self) {
        self.lock().first = false;
    }

    /// Calls `look` about once a second while conflicts are open, until `over`.
    pub(super) fn follow(&self, over: &AtomicBool, look: impl Fn()) {
        let goes_on = || !over.load(Ordering::Relaxed);
        let mut state = self.lock();
        while goes_on() {
            state = self
                .changed
                .wait_while(state, |state| state.open.is_empty() && goes_on())
                .unwrap_or_else(|e| e.into_inner());
            (state, _) = self
                .changed
                .wait_timeout_while(state, LOOK_AGAIN, |_| goes_on())
                .unwrap_or_else(|e| e.into_inner());
            if goes_on() && !state.open.is_empty() {
                drop(state);
                look();
                state = self.lock();
            }
        }
    }

    /// Wakes [`Conflicts::follow`].
    pub(super) fn wake(&self) {
        // Under the lock, so that it is not missed.
        let _state = self.lock();
        self.changed.notify_all();
    }

    /// Looks at the files of the conflicts that the user sees. A changed one gets another number,
    /// so that no decision applies to a file that nobody has seen. Where one of the two is gone,
    /// so is the conflict. `free` finds another name when the one for keeping both is taken.
    pub(super) fn renew(&self, disk: &dyn Disk, free: impl Fn(&Path, bool) -> PathBuf) -> Renewed {
        let paths = |held: &Held| {
            let item = &held.item;
            let paths = [&item.source, &item.target, &held.both].map(PathBuf::clone);
            (held.id, paths)
        };
        let seen: Vec<_> = self.lock().open.iter().take(SEEN).map(paths).collect();
        let mut result = Renewed::default();
        for (id, [source, target, both]) in seen {
            let is_gone = |e: &std::io::Error| e.kind() == ErrorKind::NotFound;
            let (source, target) = (disk.facts(&source), disk.facts(&target));
            let is_taken = disk.facts(&both).is_ok();
            let mut state = self.lock();
            let Some(at) = state.open.iter().position(|held| held.id == id) else {
                continue;
            };
            let gone = source.as_ref().is_err_and(is_gone);
            if gone || target.as_ref().is_err_and(is_gone) {
                let mut item = state.open.remove(at).item;
                state.compared -= usize::from(at < state.compared);
                state.promised.remove(&hash_of(&both));
                item.gone = gone;
                // Whatever has the name after this is another item than the one from before.
                item.alone = true;
                state.decided.push(item);
                self.changed.notify_all();
                result.changed = true;
                continue;
            }
            let new = state.last + 1;
            let held = &mut state.open[at];
            let changed = |now: &std::io::Result<Facts>, before: &Facts| {
                now.as_ref()
                    .ok()
                    .filter(|now| !now.is_still(before))
                    .copied()
            };
            let incoming = changed(&source, &held.item.facts);
            let existing = changed(&target, &held.existing.facts);
            if incoming.is_some() || existing.is_some() {
                if let Some(facts) = incoming {
                    let more = held.item.set_facts(facts);
                    held.item.share.fetch_add(more, Ordering::Relaxed);
                    result.bytes += more;
                }
                held.existing.facts = existing.unwrap_or(held.existing.facts);
                held.identical = compare(&held.item.facts, &held.existing.facts);
                held.id = new;
                held.item.alone = true;
                state.last = new;
                state.compared = state.compared.min(at);
                result.changed = true;
            }
            if is_taken {
                let held = &state.open[at];
                let (id, folder) = (held.id, held.item.facts.is_folder());
                let wanted = held.item.target.clone();
                drop(state);
                let other = free(&wanted, folder);
                let mut state = self.lock();
                if let Some(at) = state.open.iter().position(|held| held.id == id)
                    // Otherwise another name is looked for the next time.
                    && !state.promised.contains(&hash_of(&other))
                {
                    state.promised.remove(&hash_of(&both));
                    state.promised.insert(hash_of(&other));
                    state.open[at].both = other;
                    result.changed = true;
                }
            }
        }
        result
    }

    /// Remembers that this operation gives this name to an item.
    pub(super) fn brought(&self, path: &Path) {
        *self.lock().own.entry(hash_of(path)).or_default() += 1;
    }

    /// The item has gone again or did not get the name. Another one that this operation brought
    /// may still have it.
    pub(super) fn withdrew(&self, path: &Path) {
        let mut state = self.lock();
        let name = hash_of(path);
        if let Some(count) = state.own.get_mut(&name) {
            *count -= 1;
            if *count == 0 {
                state.own.remove(&name);
            }
        }
    }

    /// Remembers for the transfer which name an item gets when both are kept.
    pub(super) fn tell(&self, source: &Path, both: PathBuf) {
        self.lock().told.insert(source.to_owned(), both);
    }

    pub(super) fn told(&self, source: &Path) -> Option<PathBuf> {
        let mut state = self.lock();
        if state.told.is_empty() {
            return None;
        }
        state.told.remove(source)
    }

    pub(super) fn has_brought(&self, path: &Path) -> bool {
        self.lock().has_brought(path)
    }

    /// What there is to do about conflicts, seen at one moment: a decision that comes between
    /// two questions would get lost.
    pub(super) fn next(&self) -> Next {
        let state = self.lock();
        if !state.decided.is_empty() {
            Next::Decided
        } else if state.open.is_empty() {
            Next::Settled
        } else {
            Next::Open
        }
    }

    pub(super) fn has_decided(&self) -> bool {
        !self.lock().decided.is_empty()
    }

    pub(super) fn take_decided(&self) -> Vec<Item> {
        std::mem::take(&mut self.lock().decided)
    }

    /// Waits a short time for a decision.
    pub(super) fn wait(&self, limit: Duration) {
        let _ = self
            .changed
            .wait_timeout_while(self.lock(), limit, |state| state.decided.is_empty());
    }

    /// Two files of which it is not known whether they have the same contents.
    pub(super) fn uncompared(&self) -> Option<(u32, PathBuf, PathBuf)> {
        let mut state = self.lock();
        let next = state.open.iter().skip(state.compared).position(|held| {
            let files = [held.item.facts.kind, held.existing.facts.kind] == [ItemKind::File; 2];
            files && held.identical.is_none()
        });
        state.compared = next.map_or(state.open.len(), |next| state.compared + next);
        let held = state.open.get(state.compared)?;
        Some((held.id, held.item.source.clone(), held.item.target.clone()))
    }

    pub(super) fn set_identical(&self, id: u32, identical: bool) {
        let mut state = self.lock();
        // Mostly the one that was found last.
        let next = state.compared;
        let at = match state.open.get(next) {
            Some(held) if held.id == id => Some(next),
            _ => state.open.iter().position(|held| held.id == id),
        };
        if let Some(at) = at {
            state.open[at].identical = Some(identical);
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl State {
    fn judge(
        &self,
        mut item: Item,
        existing: &Facts,
        kept: Option<bool>,
    ) -> std::result::Result<(Item, Action), Box<Item>> {
        let own = self.has_brought(&item.target);
        let spares = own || item.meets_source;
        let mut existing = Existing {
            facts: *existing,
            own,
            promised: false,
        };
        // One of the two may be another item by now than the one that the user saw.
        let holds = |decision: &Decision| decision.holds(&item.facts, &existing.facts);
        if item.decision.as_ref().is_some_and(|d| !holds(d)) {
            item.decision = None;
            // What this operation brought itself is no change that the user has to see.
            item.alone |= !own;
        }
        existing.promised = item.decision.is_some_and(|d| d.promised);
        let chosen = item.decision.filter(|d| !d.for_all).and_then(|decision| {
            if spares && decision.about.is_none() {
                spare(decision.resolution, &item.facts, &existing)
            } else {
                action(decision.resolution, true, &item.facts, &existing)
            }
        });
        if let Some(action) = chosen {
            return Ok((item, action));
        }
        let by = |resolution, existing: &Existing| {
            if spares {
                spare(resolution, &item.facts, existing)
            } else {
                action(resolution, false, &item.facts, existing)
            }
        };
        // What the recycle bin takes was considered when this was decided.
        let earlier = item.decision.filter(|d| d.for_all).map(|d| d.resolution);
        let decided = earlier.and_then(|earlier| Some((by(earlier, &existing)?, earlier)));
        let rest = self.rest.filter(|_| self.silent || !item.alone);
        let rest = rest.filter(|_| earlier.is_none()).and_then(|rest| {
            // Nobody was asked, so a file that should be kept must not be lost.
            existing.promised = !rest.for_good || kept == Some(true);
            let action = by(rest.resolution, &existing);
            let action = action.filter(|action| rest.allows(action, kept))?;
            Some((action, rest.resolution))
        });
        let Some((action, resolution)) = decided.or(rest) else {
            return Err(Box::new(item));
        };
        // Until it is carried out, it holds for these two and nothing else.
        item.decision = Some(Decision {
            resolution,
            about: Some(existing.facts),
            incoming: Some(item.facts),
            for_all: true,
            promised: existing.promised,
        });
        Ok((item, action))
    }

    /// Whether this operation brought the item with this name, or a folder around it.
    fn has_brought(&self, path: &Path) -> bool {
        if self.own.is_empty() {
            return false;
        }
        let path = key(path.as_os_str());
        self.own.contains_key(&hash(&path))
            || folders(&path).any(|above| self.own.contains_key(&hash(above)))
    }
}

fn hash(path: &[u16]) -> u64 {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn hash_of(path: &Path) -> u64 {
    hash(&key(path.as_os_str()))
}

impl Held {
    fn action(&self, resolution: Resolution, chosen: bool) -> Option<Action> {
        action(resolution, chosen, &self.item.facts, &self.existing)
    }

    /// Whether undo can bring the existing item back when it is replaced.
    fn keeps(&self) -> bool {
        is_kept(&self.existing.facts, self.limit)
    }

    fn describe(&self) -> Conflict {
        Conflict {
            id: self.id,
            incoming: describe(&self.known, &self.item.facts),
            existing: describe(&self.item.target, &self.existing.facts),
            identical: self.identical,
            replaced_is_kept: self.keeps(),
            keep_both_name: self.both.file_name().map(path_text).unwrap_or_default(),
        }
    }
}

/// Whether a recycle bin with this limit, see [`Disk::bin_limit`], takes an item.
pub(super) fn is_kept(existing: &Facts, limit: Option<u64>) -> bool {
    limit.is_some_and(|limit| existing.size <= limit)
}

/// Whether two items have the same contents, as far as their facts tell.
fn compare(incoming: &Facts, existing: &Facts) -> Option<bool> {
    let differ = incoming.kind != existing.kind || incoming.size != existing.size;
    let folders = incoming.is_folder() || existing.is_folder();
    if incoming.id.is_some() && incoming.id == existing.id {
        Some(true)
    } else {
        (differ && !folders).then_some(false)
    }
}

/// How often the files of open conflicts are looked at.
const LOOK_AGAIN: Duration = Duration::from_secs(1);
/// As many conflicts as a status shows.
const SEEN: usize = 100;

/// Dates of FAT drives are exact to two seconds.
pub const TOLERANCE: i64 = 20_000_000;

/// `None` asks the user. `chosen` tells a decision about this very conflict from one for all.
fn action(
    resolution: Resolution,
    chosen: bool,
    incoming: &Facts,
    taken: &Existing,
) -> Option<Action> {
    let existing = &taken.facts;
    let folder = |facts: &Facts| facts.is_folder() || facts.kind == ItemKind::Link { folder: true };
    Some(match resolution {
        Resolution::Skip => Action::Skip,
        Resolution::KeepBoth => Action::KeepBoth,
        Resolution::Replace if chosen => Action::Replace(*taken),
        // Which of two folders is newer says nothing about what is in them.
        Resolution::KeepNewer if chosen && (incoming.is_folder() || existing.is_folder()) => {
            return None;
        }
        _ if incoming.is_folder() && existing.is_folder() => Action::Merge,
        _ if !chosen && (folder(incoming) || folder(existing)) => return None,
        Resolution::Merge => return None,
        Resolution::Replace => Action::Replace(*taken),
        Resolution::KeepNewer if incoming.modified > existing.modified + TOLERANCE => {
            Action::Replace(*taken)
        }
        Resolution::KeepNewer => Action::Skip,
    })
}

/// As [`action`], for an item that this operation brought itself, or still has to transfer. A
/// decision that was made without knowing about it must not cost one of two sources with the same
/// name.
fn spare(resolution: Resolution, incoming: &Facts, existing: &Existing) -> Option<Action> {
    let folders = incoming.is_folder() && existing.facts.is_folder();
    let resolution = match resolution {
        // Asked about like any other two of which one is a folder.
        Resolution::Replace | Resolution::KeepNewer
            if incoming.is_folder() != existing.facts.is_folder() =>
        {
            return None;
        }
        Resolution::Replace | Resolution::KeepNewer if !folders => Resolution::KeepBoth,
        other => other,
    };
    action(resolution, false, incoming, existing)
}

pub fn describe(path: &Path, facts: &Facts) -> FileFacts {
    let extension = path.extension().and_then(|e| e.to_str());
    FileFacts {
        path: shown(path),
        kind: if facts.is_folder() {
            FileKind::Folder
        } else {
            extension.map_or(FileKind::Other, FileKind::of_extension)
        },
        size: (!facts.is_folder()).then_some(facts.size as f64),
        modified_ms: facts.modified_ms(),
    }
}
