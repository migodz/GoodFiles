//! Creates folders and moves items in any combination, as one change.
//!
//! All moves take effect together: old paths are meant as they are before, new ones as they
//! are after everything. Renames on one drive are made here, in an order in which each name
//! is free when it is needed, see [`plan`]. They are announced together, so that even a long
//! list costs only a few writes to the journal. The transfer engine does the rest: items that
//! go to another drive, and those whose name is taken by something that stays.
//!
//! What gets a new name in a folder whose own new name is taken gets it first. So it goes
//! wherever the folder goes, and stays with it when the folder stays.

mod legal;
mod plan;
mod round;
#[cfg(test)]
mod tests;
mod track;

pub use legal::contradictions;

use crate::disk::Disk;
use crate::look::Look;
use crate::names::{folders, key};
use crate::paths::shown;
use crate::transfer::{Decision, Entry, Mode, Opened, Phase, Transfer};
use crate::work::{Tools, Work, take_chosen};
use gf_contracts::ops::Resolution;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use round::Round;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use track::{Track, Tracking, join};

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
    /// Takes an earlier operation back.
    reversing: bool,
    /// Why nothing is done at all.
    refused: Vec<ErrorInfo>,
    /// The plan was found to be possible.
    checked: bool,
    /// Folders that something else still keeps from being deleted.
    kept: Vec<PathBuf>,
    track: Track,
    /// What the transfer engine could not do in the last attempt.
    entries: Vec<Entry>,
    opened: Vec<Opened>,
    /// Of the errors in the last answer.
    failed: Vec<Option<String>>,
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
    ///
    /// When some of this cannot be done together, whatever is on the disk, the first attempt
    /// changes nothing and says which items are to blame.
    pub fn new(folders: Vec<PathBuf>, moves: Vec<Relocation>, verify: bool) -> Self {
        Self {
            list: List {
                folders: folders.into_iter().map(|path| (path, 0)).collect(),
                moves,
                ..List::default()
            },
            verify,
            ..Self::default()
        }
    }

    /// For taking back an earlier operation, which was possible. `folders` come with their
    /// attributes, `removals` are folders that are deleted once everything has left them.
    pub fn reversing(folders: Vec<(PathBuf, u32)>, removals: Vec<PathBuf>) -> Self {
        Self {
            list: List {
                folders,
                removals,
                ..List::default()
            },
            reversing: true,
            checked: true,
            ..Self::default()
        }
    }

    /// Adds moves before the next attempt.
    pub fn add(&mut self, mut moves: Vec<Relocation>) {
        self.list.moves.append(&mut moves);
    }

    /// Deletes no folder with one of these keys in the next attempt.
    pub fn keep(&mut self, folders: &HashSet<Vec<u16>>) {
        self.list.removals.append(&mut self.kept);
        let is_kept = |path: &mut PathBuf| folders.contains(&key(path.as_os_str()));
        self.kept = self.list.removals.extract_if(.., is_kept).collect();
    }

    /// Refuses everything because of one item.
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
        let removals = self.list.removals.iter().chain(&self.kept);
        let removals = removals.map(PathBuf::as_path);
        moves.chain(entries).chain(opened).chain(removals)
    }
}

impl Work for Arrange {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        if !self.checked {
            tools.watch.phase(Phase::Preparing);
            self.refused.extend(legal::problems(tools.disk, &self.list));
            self.checked = self.refused.is_empty();
        }
        if !self.refused.is_empty() {
            // Another attempt finds the same.
            self.checked = true;
            tools.watch.total(self.refused.len() as i64, 0);
            self.refused
                .iter()
                .for_each(|_| tools.control.finished_item());
            return Ok(self.refused.clone());
        }
        let result = self.attempt(tools);
        let mut left: HashSet<&Path> = self.entries.iter().map(|entry| &*entry.source).collect();
        let moves = self.list.moves.iter().map(|relocation| &*relocation.from);
        left.extend(moves);
        let again = |path: &Path| left.contains(path);
        self.track.close(tools.recorder, again);
        let failed = result.iter().flatten().map(|error| error.path.clone());
        self.failed = failed.collect();
        result
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        if !self.refused.is_empty() {
            return None;
        }
        let taken = take_chosen(&mut self.failed, chosen);
        let taken: HashSet<String> = taken.into_iter().flatten().collect();
        // An error names the item or its new place.
        let is_taken = |a: &Path, b: &Path| taken.contains(&shown(a)) || taken.contains(&shown(b));
        let take = |item: &mut Relocation| is_taken(&item.from, &item.to);
        let mut list = List {
            moves: self.list.moves.extract_if(.., take).collect(),
            ..List::default()
        };
        let take = |entry: &mut Entry| is_taken(&entry.source, &entry.target);
        let entries: Vec<Entry> = self.entries.extract_if(.., take).collect();
        let take = |path: &mut PathBuf| is_taken(path, path);
        list.removals = self.list.removals.extract_if(.., take).collect();
        // Both parts create the folders that they need, those above them included.
        let needed = |list: &List, entries: &[Entry]| {
            let moves = list.moves.iter().map(|relocation| &relocation.to);
            above(moves.chain(entries.iter().map(|entry| &entry.target)))
        };
        let (here, there) = (needed(&self.list, &self.entries), needed(&list, &entries));
        for folder in std::mem::take(&mut self.list.folders) {
            let own = key(folder.0.as_os_str());
            let is_chosen = is_taken(&folder.0, &folder.0);
            if is_chosen || there.contains(&own) {
                list.folders.push(folder.clone());
            }
            if !is_chosen || here.contains(&own) {
                self.list.folders.push(folder);
            }
        }
        Some(Box::new(Self {
            list,
            verify: self.verify,
            reversing: self.reversing,
            refused: vec![],
            checked: self.checked,
            kept: vec![],
            track: self.track.clone(),
            entries,
            opened: self.opened.iter().map(Opened::again).collect(),
            failed: vec![],
        }))
    }
}

/// What the user decided about a source and a target.
type Decisions = HashMap<(PathBuf, PathBuf), Decision>;

/// Has the user decide about all names that are taken by something that stays, before anything is
/// created or moved.
fn decide_first(tools: &Tools<'_>, list: &List, decisions: &mut Decisions) -> Result<()> {
    if !tools.conflicts.asks_first() {
        return Ok(());
    }
    tools.watch.phase(Phase::Preparing);
    let old = |relocation: &Relocation| key(relocation.from.as_os_str());
    let mut leaving: HashSet<Vec<u16>> = list.moves.iter().map(old).collect();
    leaving.extend(list.removals.iter().map(|path| key(path.as_os_str())));
    let mut look = Look::new(tools.disk, list.moves.iter().map(|r| r.to.as_path()));
    let mut taken = vec![];
    for Relocation { from, to } in &list.moves {
        tools.control.check()?;
        let new = key(to.as_os_str());
        let leaves = leaving.contains(&new) || folders(&new).any(|above| leaving.contains(above));
        if !leaves && look.is_taken(to) {
            taken.push(Entry {
                source: from.clone(),
                target: to.clone(),
                decision: decisions.get(&(from.clone(), to.clone())).copied(),
            });
        }
    }
    for entry in Transfer::new(tools, Mode::Move).ask_first(taken)? {
        if let Some(decision) = entry.decision {
            decisions.insert((entry.source, entry.target), decision);
        }
    }
    Ok(())
}

impl Arrange {
    fn attempt(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let mut errors = vec![];
        let mut todo = std::mem::take(&mut self.list);
        // These may have to wait for others again, or others for them.
        let mut decisions = Decisions::new();
        for entry in std::mem::take(&mut self.entries) {
            if let Some(decision) = entry.decision {
                decisions.insert((entry.source.clone(), entry.target.clone()), decision);
            }
            todo.moves.push(Relocation {
                from: entry.source,
                to: entry.target,
            });
        }
        if let Err(error) = decide_first(tools, &todo, &mut decisions) {
            self.list = todo;
            return Err(error);
        }
        let mut opened = std::mem::take(&mut self.opened);
        // Such a folder has to go before the item that leaves it gets its name, and not when all
        // moves were made.
        let successors: Vec<&Path> = todo
            .moves
            .iter()
            .filter(|relocation| relocation.from.starts_with(&relocation.to))
            .map(|relocation| &*relocation.to)
            .collect();
        let has_successor = |folder: &mut Opened| {
            let mut above = successors.iter();
            above.any(|above| folder.source().starts_with(above))
        };
        let mut ready: Vec<Opened> = match successors.is_empty() {
            true => vec![],
            false => opened.extract_if(.., has_successor).collect(),
        };
        // Some are moved again, and deleted with that.
        let moving: HashSet<&Path> = todo.moves.iter().map(|r| &*r.from).collect();
        let is_moved = |folder: &Opened| {
            let mut above = folder.source().ancestors();
            above.any(|above| moving.contains(above))
        };
        ready.retain(|folder| !is_moved(folder));
        let ready = ready.iter().map(|folder| folder.source().to_owned());
        todo.removals.extend(ready);
        tools.watch.total(todo.len() as i64, 0);
        // Names that nobody can get for now, because their items could not leave.
        let of_folder = |folder: &Opened| key(folder.source().as_os_str());
        let mut stuck: HashSet<Vec<u16>> = opened.iter().map(of_folder).collect();
        loop {
            tools.watch.phase(Phase::Preparing);
            let mut round = Round::new(
                tools,
                &todo,
                &stuck,
                &decisions,
                &self.track,
                (self.verify, self.reversing),
            );
            let result = round.go();
            let mut done = round.finish();
            self.list.append(done.failed);
            self.entries.extend(done.failed_entries);
            self.opened.extend(done.opened);
            errors.extend(done.errors);
            if let Err(error) = result {
                self.entries.extend(done.entries);
                self.opened.extend(opened);
                self.list.append(done.blocked);
                return Err(error);
            }
            let mut moved = 0;
            if !done.entries.is_empty() || !opened.is_empty() {
                let folders = std::mem::take(&mut opened);
                let blocked = (&mut done.blocked, &mut done.blocked_errors);
                moved = self.transfer(tools, done.entries, folders, blocked, &mut errors);
            }
            if let Err(error) = tools.control.check() {
                self.list.append(done.blocked);
                return Err(error);
            }
            let source = |entry: &Entry| key(entry.source.as_os_str());
            stuck = self.entries.iter().map(source).collect();
            stuck.extend(self.opened.iter().map(of_folder));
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

    /// Hands items to the transfer engine, those first that go into folders which it moves, too.
    /// Returns the number of those that did not fail.
    fn transfer(
        &mut self,
        tools: &Tools<'_>,
        mut entries: Vec<Entry>,
        mut folders: Vec<Opened>,
        blocked: (&mut List, &mut Vec<ErrorInfo>),
        errors: &mut Vec<ErrorInfo>,
    ) -> usize {
        let mut moved = 0;
        while !entries.is_empty() || !folders.is_empty() {
            let (waits, able) = self.without_failed(entries);
            for entry in waits {
                // As when it would have moved at once.
                tools.watch.total(1, 0);
                let error = ErrorInfo::new(ErrorCode::AlreadyExists).at(shown(&entry.source));
                blocked.1.push(error);
                blocked.0.moves.push(Relocation {
                    from: entry.source,
                    to: entry.target,
                });
            }
            let (later, now) = in_order(able);
            entries = later;
            let targets: HashMap<PathBuf, PathBuf> = now
                .iter()
                .map(|entry| (entry.source.clone(), entry.target.clone()))
                .collect();
            let sources = entries.iter().map(|entry| entry.source.clone()).collect();
            let waiting = blocked.0.moves.iter().chain(&self.list.moves);
            let awaited = waiting.map(|relocation| relocation.from.clone());
            self.track.begin(targets, sources, awaited.collect());
            let emptied: Vec<PathBuf> = folders.iter().map(|f| f.source().to_owned()).collect();
            let outcome = Transfer {
                verify: self.verify,
                ..Transfer::new(
                    &Tools {
                        recorder: &Tracking {
                            tools,
                            track: &self.track,
                        },
                        ..*tools
                    },
                    Mode::Move,
                )
            }
            .run(now.clone(), folders);
            let cancelled = tools.control.check().is_err();
            moved += now.len().saturating_sub(outcome.failures.len());
            let gone = |path: &&PathBuf| tools.disk.facts(path).is_err();
            moved += emptied.iter().filter(gone).count();
            let mut failed: HashSet<PathBuf> = HashSet::new();
            for failure in outcome.failures {
                failed.insert(failure.entry.source.clone());
                errors.push(failure.error);
                self.entries.push(failure.entry);
            }
            for entry in &now {
                let went = self.track.went(&entry.source);
                if failed.contains(&entry.source) {
                    continue;
                }
                if cancelled && tools.disk.facts(&entry.source).is_ok() {
                    // Nobody says so of what was not tried.
                    let rest = unfinished(tools.disk, entry.clone(), &outcome.folders);
                    let rest = rest.into_iter();
                    self.entries
                        .extend(rest.filter(|entry| !failed.contains(&entry.source)));
                    continue;
                }
                // What belongs into a folder goes where the folder is now.
                let place = went.unwrap_or_else(|| entry.source.clone());
                if place != entry.target {
                    blocked.0.follow(&entry.target, &place);
                    self.list.follow(&entry.target, &place);
                }
            }
            // Of a folder that went to another drive in part, some items are where they were.
            let find = |path: &mut PathBuf| {
                if let Some(now) = self.track.now(path)
                    && tools.disk.facts(path).is_err()
                {
                    self.track.followed(path, &now);
                    *path = now;
                }
            };
            let lists = [&mut *blocked.0, &mut self.list];
            for relocation in lists.into_iter().flat_map(|list| &mut list.moves) {
                find(&mut relocation.from);
            }
            for entry in &mut self.entries {
                find(&mut entry.source);
                if let Some(now) = self.track.now(&entry.target) {
                    entry.target = now;
                }
            }
            folders = outcome.folders;
            if entries.is_empty() || cancelled {
                break;
            }
        }
        self.entries.append(&mut entries);
        self.opened.append(&mut folders);
        moved
    }
}

impl Arrange {
    /// Splits off folders in which something could not get its new name. They would take it
    /// along under the old one.
    fn without_failed(&self, entries: Vec<Entry>) -> (Vec<Entry>, Vec<Entry>) {
        let moves = self.list.moves.iter().map(|relocation| &relocation.from);
        let failed = moves.chain(self.entries.iter().map(|entry| &entry.source));
        let above = above(failed);
        entries
            .into_iter()
            .partition(|entry| above.contains(&key(entry.source.as_os_str())))
    }
}

/// Keys of all folders around the paths.
fn above<'a>(paths: impl Iterator<Item = &'a PathBuf>) -> HashSet<Vec<u16>> {
    let mut above = HashSet::new();
    for path in paths {
        for folder in folders(&key(path.as_os_str())) {
            if !above.insert(folder.to_vec()) {
                break;
            }
        }
    }
    above
}

/// What is left of an entry whose transfer was cancelled, for another attempt. Of a folder that
/// is there in part these are the items that did not follow it yet.
fn unfinished(disk: &dyn Disk, entry: Entry, opened: &[Opened]) -> Vec<Entry> {
    let inside = |folder: &&Opened| folder.source().starts_with(&entry.source);
    let opened: Vec<&Opened> = opened.iter().filter(inside).collect();
    if opened.is_empty() {
        return vec![entry];
    }
    let sources: HashSet<&Path> = opened.iter().map(|folder| folder.source()).collect();
    let mut rest = vec![];
    for folder in opened {
        let Ok(children) = disk.list(folder.source()) else {
            rest.push(Entry {
                source: folder.source().to_owned(),
                target: folder.target().to_owned(),
                decision: Some(Resolution::Merge.into()),
            });
            continue;
        };
        for (name, _) in children {
            let source = folder.source().join(&name);
            if !sources.contains(&*source) {
                rest.push(Entry {
                    source,
                    target: folder.target().join(&name),
                    decision: None,
                });
            }
        }
    }
    rest
}

/// Splits off entries that have to wait: folders into which, or out of which, others go.
fn in_order(entries: Vec<Entry>) -> (Vec<Entry>, Vec<Entry>) {
    let paths = entries
        .iter()
        .flat_map(|entry| [&entry.source, &entry.target]);
    let above = above(paths);
    let waits = |entry: &Entry| above.contains(&key(entry.source.as_os_str()));
    let (later, now): (Vec<_>, Vec<_>) = entries.into_iter().partition(waits);
    // Cannot happen: they would be inside each other.
    if now.is_empty() {
        (now, later)
    } else {
        (later, now)
    }
}

impl List {
    fn len(&self) -> usize {
        self.folders.len() + self.removals.len() + self.moves.len()
    }

    /// Changes new paths in the folder `planned`, which is at `now` instead.
    fn follow(&mut self, planned: &Path, now: &Path) {
        let targets = self.moves.iter_mut().map(|relocation| &mut relocation.to);
        let targets = targets.chain(self.folders.iter_mut().map(|(path, _)| path));
        for path in targets {
            if let Ok(below) = path.strip_prefix(planned)
                && !below.as_os_str().is_empty()
            {
                *path = join(now, below);
            }
        }
    }

    fn append(&mut self, mut other: Self) {
        self.folders.append(&mut other.folders);
        self.removals.append(&mut other.removals);
        self.moves.append(&mut other.moves);
    }
}
