//! Items whose name is taken, and what the user decided about them.

use super::{Decision, Item};
use crate::disk::{Facts, ItemKind};
use crate::names::{folders, key};
use crate::paths::shown;
use gf_contracts::ops::{Conflict, ConflictDecision, FileFacts, Resolution};
use gf_contracts::{ErrorCode, FileKind};
use gf_runtime::Result;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Shared by the threads of an operation and the command that brings the decisions, which may
/// arrive at any time.
pub struct Conflicts {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    last: u32,
    open: Vec<Held>,
    decided: Vec<Item>,
    rest: Option<Resolution>,
    /// Hashes of the paths that this operation gave to an item, as far as they are not inside
    /// one of them. Two that are the same by chance only mean that nothing is replaced.
    own: HashSet<u64>,
}

pub(super) struct Held {
    pub id: u32,
    pub item: Item,
    /// The source as it is shown.
    pub known: PathBuf,
    pub existing: Existing,
    pub identical: Option<bool>,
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
}

impl Conflicts {
    /// `rest` decides in advance, with the limits that [`Conflicts::decide`] describes.
    pub fn new(rest: Option<Resolution>) -> Self {
        Self {
            state: Mutex::new(State {
                rest,
                ..State::default()
            }),
            changed: Condvar::new(),
        }
    }

    /// For another attempt at what failed: with the decision for all others that was made last,
    /// and the knowledge of what this operation has brought already.
    pub fn again(&self) -> Self {
        let state = self.lock();
        Self {
            state: Mutex::new(State {
                rest: state.rest,
                own: state.own.clone(),
                ..State::default()
            }),
            changed: Condvar::new(),
        }
    }

    /// The first open conflicts, oldest first.
    pub fn open(&self, limit: usize) -> Vec<Conflict> {
        let state = self.lock();
        state.open.iter().take(limit).map(Held::describe).collect()
    }

    /// Decisions about conflicts that are no longer open are ignored. `rest` applies to all
    /// others, now and later, but never replaces a folder, anything by a folder, or what this
    /// operation itself has brought: of two sources with the same name both are kept. Nothing
    /// is decided when one of the decisions cannot be carried out.
    pub fn decide(&self, decisions: &[ConflictDecision], rest: Option<Resolution>) -> Result<()> {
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
        for mut held in std::mem::take(&mut state.open) {
            held.item.decision = chosen(&held).map(|resolution| Decision {
                resolution,
                about: Some(held.existing.facts),
            });
            let by_rest = || rest.and_then(|rest| held.action(rest, false));
            if held.item.decision.is_some() || by_rest().is_some() {
                state.decided.push(held.item);
            } else {
                state.open.push(held);
            }
        }
        drop(state);
        self.changed.notify_all();
        Ok(())
    }

    /// Says what to do with an item whose name `existing` has. `None` when the user is asked,
    /// who sees the source as `known`.
    pub(super) fn judge(
        &self,
        mut item: Item,
        existing: Facts,
        known: PathBuf,
    ) -> Option<(Item, Action)> {
        let mut state = self.lock();
        let own = state.has_brought(&item.target);
        let existing = Existing {
            facts: existing,
            own,
        };
        // Another item than the one that the user saw may have the name by now.
        let holds = |decision: &Decision| {
            let about = decision.about.as_ref();
            about.is_none_or(|about| existing.facts.is_still(about))
        };
        item.decision = item.decision.filter(holds);
        let chosen = item.decision.and_then(|decision| {
            if own && decision.about.is_none() {
                spare(decision.resolution, &item.facts, &existing)
            } else {
                action(decision.resolution, true, &item.facts, &existing)
            }
        });
        let action = chosen.or_else(|| {
            let rest = state.rest?;
            if own {
                spare(rest, &item.facts, &existing)
            } else {
                action(rest, false, &item.facts, &existing)
            }
        });
        if let Some(action) = action {
            return Some((item, action));
        }
        state.last += 1;
        let (id, facts) = (state.last, &existing.facts);
        let differ = item.facts.kind != facts.kind || item.facts.size != facts.size;
        let folders = item.facts.is_folder() || facts.is_folder();
        let same = item.facts.id.is_some() && item.facts.id == facts.id;
        let identical = if same {
            Some(true)
        } else {
            (differ && !folders).then_some(false)
        };
        state.open.push(Held {
            id,
            item,
            known,
            existing,
            identical,
        });
        None
    }

    /// Remembers that this operation gives this name to an item.
    pub(super) fn brought(&self, path: &Path) {
        let name = hash(&key(path.as_os_str()));
        self.lock().own.insert(name);
    }

    /// The item has gone again, or left the name to the one from before.
    pub(super) fn withdrew(&self, path: &Path) {
        let name = hash(&key(path.as_os_str()));
        self.lock().own.remove(&name);
    }

    pub(super) fn has_brought(&self, path: &Path) -> bool {
        self.lock().has_brought(path)
    }

    pub(super) fn is_open(&self) -> bool {
        !self.lock().open.is_empty()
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
        let state = self.lock();
        let held = state.open.iter().find(|held| {
            let files = [held.item.facts.kind, held.existing.facts.kind] == [ItemKind::File; 2];
            files && held.identical.is_none()
        })?;
        Some((held.id, held.item.source.clone(), held.item.target.clone()))
    }

    pub(super) fn set_identical(&self, id: u32, identical: bool) {
        if let Some(held) = self.lock().open.iter_mut().find(|held| held.id == id) {
            held.identical = Some(identical);
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl State {
    /// Whether this operation brought the item with this name, or a folder around it.
    fn has_brought(&self, path: &Path) -> bool {
        if self.own.is_empty() {
            return false;
        }
        let path = key(path.as_os_str());
        self.own.contains(&hash(&path))
            || folders(&path).any(|above| self.own.contains(&hash(above)))
    }
}

pub(super) fn hash(path: &[u16]) -> u64 {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    hasher.finish()
}

impl Held {
    fn action(&self, resolution: Resolution, chosen: bool) -> Option<Action> {
        action(resolution, chosen, &self.item.facts, &self.existing)
    }

    fn describe(&self) -> Conflict {
        Conflict {
            id: self.id,
            incoming: describe(&self.known, &self.item.facts),
            existing: describe(&self.item.target, &self.existing.facts),
            identical: self.identical,
            keep_both_name: String::new(),
        }
    }
}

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

/// As [`action`], for an item that this operation brought itself. A decision that was made
/// without knowing about it must not cost one of two sources with the same name.
fn spare(resolution: Resolution, incoming: &Facts, existing: &Existing) -> Option<Action> {
    let folders = incoming.is_folder() && existing.facts.is_folder();
    let resolution = match resolution {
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
