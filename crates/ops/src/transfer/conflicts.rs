//! Items whose name is taken, and what the user decided about them.

use super::Item;
use crate::disk::{Facts, ItemKind};
use crate::paths::shown;
use gf_contracts::ops::{Conflict, ConflictDecision, FileFacts, Resolution};
use gf_contracts::{ErrorCode, FileKind};
use gf_runtime::Result;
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
}

pub(super) struct Held {
    pub id: u32,
    pub item: Item,
    /// The source as it is shown.
    pub known: PathBuf,
    pub existing: Facts,
    pub identical: Option<bool>,
}

/// What to do with an item whose name is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Merge,
    Replace,
    KeepBoth,
    Skip,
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

    /// The first open conflicts, oldest first.
    pub fn open(&self, limit: usize) -> Vec<Conflict> {
        let state = self.lock();
        state.open.iter().take(limit).map(Held::describe).collect()
    }

    /// Decisions about conflicts that are no longer open are ignored. `rest` applies to all
    /// others, now and later, but never replaces a folder, or anything by a folder. Nothing is
    /// decided when one of the decisions cannot be carried out.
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
            held.item.decision = chosen(&held);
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

    /// The decision for all others that was made last.
    pub fn rest(&self) -> Option<Resolution> {
        self.lock().rest
    }

    pub(super) fn hold(&self, item: Item, existing: Facts, known: PathBuf) {
        let mut state = self.lock();
        state.last += 1;
        let id = state.last;
        let sizes_differ = item.facts.kind != existing.kind || item.facts.size != existing.size;
        let folders = item.facts.is_folder() || existing.is_folder();
        state.open.push(Held {
            id,
            item,
            known,
            existing,
            identical: (sizes_differ && !folders).then_some(false),
        });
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
            let files = [held.item.facts.kind, held.existing.kind] == [ItemKind::File; 2];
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

impl Held {
    fn action(&self, resolution: Resolution, chosen: bool) -> Option<Action> {
        action(resolution, chosen, &self.item.facts, &self.existing)
    }

    fn describe(&self) -> Conflict {
        Conflict {
            id: self.id,
            incoming: describe(&self.known, &self.item.facts),
            existing: describe(&self.item.target, &self.existing),
            identical: self.identical,
        }
    }
}

/// Dates of FAT drives are exact to two seconds.
pub const TOLERANCE: i64 = 20_000_000;

/// `None` asks the user. `chosen` tells a decision about this very conflict from one for all.
pub(super) fn action(
    resolution: Resolution,
    chosen: bool,
    incoming: &Facts,
    existing: &Facts,
) -> Option<Action> {
    let folder = |facts: &Facts| facts.is_folder() || facts.kind == ItemKind::Link { folder: true };
    Some(match resolution {
        Resolution::Skip => Action::Skip,
        Resolution::KeepBoth => Action::KeepBoth,
        Resolution::Replace if chosen => Action::Replace,
        _ if incoming.is_folder() && existing.is_folder() => Action::Merge,
        _ if !chosen && (folder(incoming) || folder(existing)) => return None,
        Resolution::Merge => return None,
        Resolution::Replace => Action::Replace,
        Resolution::KeepNewer if incoming.modified > existing.modified + TOLERANCE => {
            Action::Replace
        }
        Resolution::KeepNewer => Action::Skip,
    })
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
