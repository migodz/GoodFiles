//! Creates folders and moves items in any combination, as one change.
//!
//! All moves take effect together: old paths are meant as they are before, new ones as they
//! are after everything. Renames on one drive are made here, in an order in which each name
//! is free when it is needed, see [`plan`]. They are announced together, so that even a long
//! list costs only a few writes to the journal. The transfer engine does the rest: items that
//! go to another drive, and those whose name is taken by something that stays.

mod plan;
mod round;
#[cfg(test)]
mod tests;

use crate::names::{folders, key};
use crate::paths::shown;
use crate::transfer::{Entry, Mode, Opened, Phase, Transfer};
use crate::work::{Tools, Work};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use round::Round;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Both paths are exact and include the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relocation {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Default)]
pub struct Arrange {
    list: List,
    /// Compares copies on another drive with the original.
    verify: bool,
    /// Items that never had a chance.
    refused: Vec<ErrorInfo>,
    /// What the transfer engine could not do in the last attempt.
    entries: Vec<Entry>,
    opened: Vec<Opened>,
}

#[derive(Default)]
struct List {
    /// New folders by their final paths, with their attributes, 0 for ordinary ones.
    folders: Vec<(PathBuf, u32)>,
    /// Folders that are deleted once they are empty, by their old paths.
    removals: Vec<PathBuf>,
    moves: Vec<Relocation>,
}

impl Arrange {
    /// `folders` are created first, each after the one that contains it. One that exists
    /// already is used as it is.
    pub fn new(folders: Vec<PathBuf>, moves: Vec<Relocation>, verify: bool) -> Self {
        let folders = folders.into_iter().map(|path| (path, 0)).collect();
        let mut arrange = Self::reversing(folders, vec![]);
        arrange.verify = verify;
        arrange.add(moves);
        arrange
    }

    /// For taking back an earlier operation. `folders` come with their attributes, `removals`
    /// are folders that are deleted once everything has left them.
    pub fn reversing(folders: Vec<(PathBuf, u32)>, removals: Vec<PathBuf>) -> Self {
        Self {
            list: List {
                folders,
                removals,
                ..List::default()
            },
            ..Self::default()
        }
    }

    /// Adds moves before the next attempt.
    pub fn add(&mut self, moves: Vec<Relocation>) {
        let moves_now = self.list.moves.iter();
        let mut known: HashSet<Vec<u16>> = moves_now.map(|m| key(m.from.as_os_str())).collect();
        for relocation in moves {
            let from = key(relocation.from.as_os_str());
            let to = key(relocation.to.as_os_str());
            let refuse = |code| ErrorInfo::new(code).at(shown(&relocation.from));
            if folders(&to).any(|folder| folder == from) {
                // A folder cannot contain itself.
                self.refused.push(refuse(ErrorCode::Unsupported));
            } else if !known.insert(from) {
                self.refused.push(refuse(ErrorCode::InvalidRequest));
            } else {
                self.list.moves.push(relocation);
            }
        }
    }

    /// Reports an item for which there is no move.
    pub fn refuse(&mut self, error: ErrorInfo) {
        self.refused.push(error);
    }

    /// Old paths of folders that are in both places, because they moved only in part.
    pub fn in_parts(&self) -> impl Iterator<Item = &Path> {
        self.opened.iter().map(Opened::source)
    }

    /// Items that did not get to their places in the last attempt, by their old paths, and
    /// folders that are still there.
    pub fn unfinished(&self) -> impl Iterator<Item = &Path> {
        let moves = self.list.moves.iter().map(|relocation| &*relocation.from);
        let entries = self.entries.iter().map(|entry| &*entry.source);
        let opened = self.opened.iter().map(Opened::source);
        let removals = self.list.removals.iter().map(PathBuf::as_path);
        moves.chain(entries).chain(opened).chain(removals)
    }
}

impl Work for Arrange {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let mut errors = std::mem::take(&mut self.refused);
        tools.watch.total(errors.len() as i64, 0);
        errors.iter().for_each(|_| tools.control.finished_item());

        let mut todo = std::mem::take(&mut self.list);
        // What was not decided yet may have to wait for others again.
        let all = std::mem::take(&mut self.entries).into_iter();
        let (mut entries, again) = all.partition::<Vec<_>, _>(|entry| entry.decision.is_some());
        todo.moves.extend(again.into_iter().map(|entry| Relocation {
            from: entry.source,
            to: entry.target,
        }));
        let mut opened = std::mem::take(&mut self.opened);
        tools.watch.total(todo.len() as i64, 0);
        let source = |entry: &Entry| key(entry.source.as_os_str());
        // Names that nobody can get for now, because their items could not leave.
        let mut stuck: HashSet<Vec<u16>> = entries.iter().map(source).collect();
        loop {
            tools.watch.phase(Phase::Preparing);
            let mut round = Round::new(tools, &todo, &stuck, self.verify);
            let result = round.go();
            let done = round.finish();
            self.list.append(done.failed);
            self.entries.extend(done.failed_entries);
            self.opened.extend(done.opened);
            errors.extend(done.errors);
            entries.extend(done.entries);
            if result.is_err() {
                self.entries.extend(entries);
                self.opened.extend(opened);
                self.list.append(done.blocked);
                result?;
                return Ok(errors);
            }
            let tried = entries.len();
            let mut moved = 0;
            if !entries.is_empty() || !opened.is_empty() {
                let transfer = Transfer {
                    verify: self.verify,
                    ..Transfer::new(tools, Mode::Move)
                };
                let outcome =
                    transfer.run(std::mem::take(&mut entries), std::mem::take(&mut opened));
                moved = tried.saturating_sub(outcome.failures.len());
                self.opened.extend(outcome.folders);
                for failure in outcome.failures {
                    errors.push(failure.error);
                    self.entries.push(failure.entry);
                }
            }
            if let Err(error) = tools.control.check() {
                self.list.append(done.blocked);
                return Err(error);
            }
            stuck.extend(self.entries.iter().map(source));
            let failed = self.list.moves.iter();
            stuck.extend(failed.map(|relocation| key(relocation.from.as_os_str())));
            if moved == 0 || done.blocked.len() == 0 {
                for _ in 0..done.blocked.len() {
                    tools.control.finished_item();
                }
                errors.extend(done.blocked_errors);
                self.list.append(done.blocked);
                return Ok(errors);
            }
            // What the transfer engine moved may have been in the way of these.
            todo = done.blocked;
        }
    }
}

impl List {
    fn len(&self) -> usize {
        self.folders.len() + self.removals.len() + self.moves.len()
    }

    fn append(&mut self, mut other: Self) {
        self.folders.append(&mut other.folders);
        self.removals.append(&mut other.removals);
        self.moves.append(&mut other.moves);
    }
}
