//! The thread that walks through the sources, renames items and creates folders.

use super::commit::Job;
use super::conflicts::{self, Action};
use super::{Entry, Item, NUMBERS, Opened, Phase, Root, Run, Transfer, lock};
use crate::disk::FileId;
use crate::effects::Stamp;
use crate::names::key;
use crate::paths::failed;
use gf_contracts::ErrorCode;
use gf_contracts::ops::Resolution;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// State of the walking thread.
pub struct Walk<'a> {
    run: &'a Run<'a>,
    stack: Vec<Item>,
    renames: Vec<(Item, Option<Action>)>,
    folders: Vec<Opened>,
    roots: Vec<Arc<Root>>,
    /// Pairs of folders between which renaming is impossible.
    crossing: HashSet<(PathBuf, PathBuf)>,
    lines: HashMap<PathBuf, Vec<FileId>>,
}

/// Renames that are recorded together.
const RENAMES: usize = 64;

impl<'a> Walk<'a> {
    pub fn new(run: &'a Run<'a>, folders: Vec<Opened>) -> Self {
        Self {
            run,
            stack: vec![],
            renames: vec![],
            folders,
            roots: vec![],
            crossing: HashSet::new(),
            lines: HashMap::new(),
        }
    }

    pub fn prepare(&mut self, entries: Vec<Entry>) {
        let with = self.run.with;
        with.watch.phase(Phase::Preparing);
        for entry in entries.into_iter().rev() {
            if with.control.check().is_err() {
                return;
            }
            let facts = match with.disk.facts(&entry.source) {
                Ok(facts) => facts,
                Err(e) => {
                    with.watch.total(1, 0);
                    let error = failed(&e, &entry.source);
                    self.run.report(error, entry);
                    continue;
                }
            };
            let line = self.line(entry.target.parent().unwrap_or(&entry.target));
            let other_drive = match (line.first(), facts.id) {
                (Some(target), Some(source)) => target.volume != source.volume,
                _ => false,
            };
            let inside = facts.is_folder() && facts.id.is_some_and(|id| line.contains(&id));
            let item = Item {
                source: entry.source,
                target: entry.target,
                facts,
                decision: entry.decision,
                probe: true,
                by_copy: !with.moving() || other_drive,
                root: None,
                tries: 0,
            };
            if inside {
                // A folder cannot contain itself.
                with.watch.total(1, 0);
                self.run.fail_alone(item, ErrorCode::Unsupported.into());
                continue;
            }
            let (items, bytes) = self.run.weigh(&item);
            with.watch.total(items, bytes);
            self.stack.push(item);
        }
    }

    /// Identities of a folder and all folders above it, the innermost first.
    fn line(&mut self, folder: &Path) -> Vec<FileId> {
        if let Some(line) = self.lines.get(folder) {
            return line.clone();
        }
        // The folder may have been opened through a link, whose identity is of no use here.
        let real = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
        let id = |path| self.run.with.disk.facts(path).ok()?.id;
        let line: Vec<FileId> = real.ancestors().filter_map(id).collect();
        self.lines.insert(folder.to_owned(), line.clone());
        line
    }

    pub fn go(&mut self) {
        let Transfer {
            control,
            watch,
            conflicts,
            ..
        } = self.run.with;
        watch.phase(Phase::Running);
        let mut waiting = false;
        loop {
            if control.check().is_err() {
                self.run.queue.wait_idle();
                return;
            }
            self.stack.append(&mut lock(&self.run.again));
            self.stack.extend(conflicts.take_decided());
            if waiting && !self.stack.is_empty() {
                waiting = false;
                watch.phase(Phase::Running);
            }
            if let Some(item) = self.stack.pop() {
                self.step(item);
            } else if !self.renames.is_empty() {
                self.rename();
            } else {
                self.run.queue.wait_idle();
                if !lock(&self.run.again).is_empty() || conflicts.has_decided() {
                    continue;
                }
                if !conflicts.is_open() {
                    return;
                }
                if !waiting {
                    waiting = true;
                    watch.phase(Phase::NeedsDecision);
                }
                self.compare_or_wait();
            }
        }
    }

    /// Uses the time in which the user thinks to find out which files are the same.
    fn compare_or_wait(&self) {
        let with = self.run.with;
        let Some((id, a, b)) = with.conflicts.uncompared() else {
            // Short, because cancelling does not end this wait.
            with.conflicts.wait(Duration::from_millis(50));
            return;
        };
        let mut step = |_| {
            with.control.check()?;
            if with.conflicts.has_decided() {
                return Err(ErrorCode::Cancelled.into());
            }
            Ok(())
        };
        match with.disk.same_contents(&a, &b, &mut step) {
            Ok(identical) => with.conflicts.set_identical(id, identical),
            Err(e) if e.code == ErrorCode::Cancelled => return,
            // A file that cannot be read is not known to be the same.
            Err(_) => with.conflicts.set_identical(id, false),
        }
        with.watch.conflicts();
    }

    fn step(&mut self, mut item: Item) {
        let with = self.run.with;
        with.watch.current(&with.known(&item.source));
        let existing = if item.probe {
            match with.disk.facts(&item.target) {
                Ok(facts) => Some(facts),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => {
                    let error = failed(&e, &item.target);
                    return self.run.fail(item, error);
                }
            }
        } else {
            None
        };
        let mut action = None;
        if let Some(existing) = existing {
            if item.facts.id.is_none() {
                item.facts.id = with.disk.facts(&item.source).ok().and_then(|f| f.id);
            }
            if item.facts.id.is_some() && item.facts.id == existing.id {
                if !with.moving() {
                    action = Some(Action::KeepBoth);
                } else if !changes_only_case(&item) {
                    return self.run.skip(item);
                }
            } else {
                let decided = |resolution: Option<Resolution>, chosen| {
                    conflicts::action(resolution?, chosen, &item.facts, &existing)
                };
                action =
                    decided(item.decision, true).or_else(|| decided(with.conflicts.rest(), false));
                if action.is_none() {
                    let known = with.known(&item.source);
                    with.conflicts.hold(item, existing, known);
                    with.watch.conflicts();
                    return;
                }
            }
            if action == Some(Action::Replace) && existing.is_folder() {
                let line = self.line(item.source.parent().unwrap_or(&item.source));
                if existing.id.is_some_and(|id| line.contains(&id)) {
                    // The folder contains the item that would replace it.
                    return self.run.fail(item, ErrorCode::Unsupported.into());
                }
            }
        }
        match action {
            Some(Action::Skip) => return self.run.skip(item),
            Some(Action::Merge) => return self.open(item, None, true),
            _ => {}
        }
        if !item.by_copy && !self.crossing.is_empty() && self.crossing.contains(&folders_of(&item))
        {
            self.copy_instead(&mut item);
        }
        if !item.by_copy {
            self.renames.push((item, action));
            if self.renames.len() >= RENAMES {
                self.rename();
            }
        } else if item.facts.is_folder() {
            self.create(item, action);
        } else {
            self.run.queue.push(Job { item, action });
        }
    }

    fn rename(&mut self) {
        let crossing = self.run.rename(std::mem::take(&mut self.renames));
        for mut item in crossing {
            self.crossing.insert(folders_of(&item));
            self.copy_instead(&mut item);
            // The decision about its name is made again.
            item.probe = true;
            self.stack.push(item);
        }
    }

    fn copy_instead(&self, item: &mut Item) {
        item.by_copy = true;
        let (items, bytes) = self.run.weigh(item);
        self.run.with.watch.total(items - 1, bytes);
    }

    /// Creates the target of a folder that is copied.
    fn create(&mut self, mut item: Item, action: Option<Action>) {
        let run = self.run;
        let with = run.with;
        let mut cleared = None;
        if action == Some(Action::Replace) {
            match run.clear_for_folder(&item.target) {
                Ok(done) => cleared = Some(done),
                Err(error) => return run.fail(item, error),
            }
        }
        let wanted = item.target.clone();
        let mut number = 2;
        if action == Some(Action::KeepBoth) {
            item.target = run.free_name(&wanted, true, &mut number);
        }
        let root = loop {
            let mut root = None;
            if item.root.is_none() {
                let effect = with.arrival(&item.source, &item.target, Stamp::default(), true);
                match run.announce(&[(effect, None)]) {
                    Ok(ids) => {
                        root = ids.first().map(|id| {
                            Arc::new(Root {
                                effect: *id,
                                source: item.source.clone(),
                                path: item.target.clone(),
                                stamp: Mutex::default(),
                                gone: AtomicBool::new(false),
                            })
                        });
                    }
                    Err(error) => {
                        run.restore(cleared, &wanted);
                        return run.fail(item, error);
                    }
                }
            }
            let Err(e) = with.disk.create_folder(&item.target, Some(&item.source)) else {
                break root;
            };
            if let Some(root) = root {
                run.settle(vec![(root.effect, None)]);
            }
            if e.kind() == ErrorKind::AlreadyExists {
                if action == Some(Action::KeepBoth) && number < NUMBERS {
                    item.target = run.free_name(&wanted, true, &mut number);
                    continue;
                }
                run.restore(cleared, &wanted);
                return run.look_again(item);
            }
            run.restore(cleared, &wanted);
            let error = failed(&e, &item.target);
            return run.fail(item, error);
        };
        run.settle(cleared.map(|c| c.result(&wanted)).into_iter().collect());
        if let Some(root) = &root {
            item.root = Some(root.clone());
            self.roots.push(root.clone());
            if !with.moving() {
                with.watch.created(&item.target);
            }
        }
        if let Some(root) = &item.root {
            root.add(&item.target, &item.facts);
        }
        self.open(item, root, false);
    }

    /// Goes on with the contents of a folder whose target exists.
    fn open(&mut self, mut item: Item, root: Option<Arc<Root>>, merge: bool) {
        let run = self.run;
        let with = run.with;
        let listed = |folder: &Path| with.disk.list(folder).map_err(|e| failed(&e, folder));
        let contents = listed(&item.source).and_then(|children| {
            let taken = if merge { listed(&item.target)? } else { vec![] };
            Ok((children, taken))
        });
        let (children, taken) = match contents {
            Ok(contents) => contents,
            Err(error) => {
                if !merge {
                    self.folders.push(Opened::new(&item, root, true));
                }
                item.decision = Some(Resolution::Merge);
                return run.fail(item, error);
            }
        };
        if !item.by_copy {
            with.watch.total(children.len() as i64, 0);
        }
        let taken: HashSet<Vec<u16>> = taken.iter().map(|(name, _)| key(name)).collect();
        self.folders.push(Opened::new(&item, root, !merge));
        self.stack
            .extend(children.into_iter().rev().map(|(name, facts)| Item {
                source: item.source.join(&name),
                target: item.target.join(&name),
                facts,
                decision: None,
                probe: !taken.is_empty() && taken.contains(&key(&name)),
                by_copy: item.by_copy,
                root: item.root.clone(),
                tries: 0,
            }));
        with.control.finished_item();
    }

    /// Dates of the new folders, then the emptied source folders, both from the inside out.
    pub fn finish(self) -> Vec<Opened> {
        let run = self.run;
        let with = run.with;
        for folder in self.folders.iter().rev().filter(|folder| folder.created) {
            let mut like = folder.facts;
            if !with.moving() {
                // A copy of a folder counts as changed now, as in File Explorer.
                like.modified = 0;
            }
            // Without its date the folder is still complete.
            let _ = with.disk.finish_folder(&folder.target, &like);
        }
        let mut left = vec![];
        if with.moving() {
            left = self.remove_sources();
        }
        let mut settled = vec![];
        for root in self.roots {
            if with.moving() {
                let gone = root.gone.load(Ordering::Relaxed);
                with.arrived(&root.source, &root.path, gone);
            }
            let stamp = *lock(&root.stamp);
            let effect = with.arrival(&root.source, &root.path, stamp, true);
            settled.push((root.effect, Some(effect)));
        }
        run.settle(settled);
        left
    }

    fn remove_sources(&self) -> Vec<Opened> {
        let run = self.run;
        let with = run.with;
        let recorded = |folder: &&Opened| folder.recorded;
        let effects: Vec<_> = self
            .folders
            .iter()
            .rev()
            .filter(recorded)
            .map(|folder| (folder.removal(), None))
            .collect();
        // Without a record the folders stay, empty.
        let mut ids = run.announce(&effects).unwrap_or_default().into_iter();
        let mut settled = vec![];
        let mut left = vec![];
        for folder in self.folders.iter().rev() {
            let id = if folder.recorded { ids.next() } else { None };
            if folder.recorded && id.is_none() {
                continue;
            }
            let result = with.disk.remove_folder(&folder.source);
            if let Some(id) = id {
                settled.push((id, result.is_ok().then(|| folder.removal())));
            }
            match result {
                Ok(()) => {
                    if let Some(root) = &folder.root {
                        root.gone.store(true, Ordering::Relaxed);
                    }
                    if folder.recorded {
                        with.watch.removed(&folder.source);
                    }
                }
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => {
                    left.push(folder.again());
                    // Something was skipped, failed or is new.
                    if e.kind() != ErrorKind::DirectoryNotEmpty {
                        let entry = Entry {
                            source: folder.source.clone(),
                            target: folder.target.clone(),
                            decision: Some(Resolution::Merge),
                        };
                        run.report(failed(&e, &folder.source), entry);
                    }
                }
            }
        }
        run.settle(settled);
        left.reverse();
        left
    }
}

fn changes_only_case(item: &Item) -> bool {
    let name = |path: &Path| path.file_name().map(key);
    item.source != item.target
        && item.source.parent() == item.target.parent()
        && name(&item.source) == name(&item.target)
}

fn folders_of(item: &Item) -> (PathBuf, PathBuf) {
    let folder = |path: &Path| path.parent().unwrap_or(path).to_owned();
    (folder(&item.source), folder(&item.target))
}
