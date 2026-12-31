//! The thread that walks through the sources, renames items and creates folders.

use super::commit::Job;
use super::commit::{Cleared, NotPlaced};
use super::conflicts::{Action, Next, is_kept};
use super::{Entry, Item, Mode, NUMBERS, Opened, Phase, Root, Run, Share, Transfer, lock};

use crate::disk::{Facts, FileId};
use crate::effects::Stamp;
use crate::names::{self, SLASH, key};
use crate::paths::{failed, shown};
use crate::room;
use crate::trouble;
use gf_contracts::ops::Resolution;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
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
    lines: HashMap<PathBuf, Arc<Line>>,
    /// What the recycle bins for the items in these folders take.
    limits: HashMap<PathBuf, Option<u64>>,
    /// Bytes that are still to be copied to each drive.
    shares: HashMap<Option<u64>, Share>,
    sources: Sources,
    /// Items whose name another source has, which is about to leave it.
    waiting: Vec<Item>,
}

/// Where the sources are, once one of them is in the place of another one or in a target. Then
/// a target can be a source, too, and must not be replaced before it was transferred.
#[derive(Default)]
struct Sources {
    /// Keys of the real paths.
    paths: HashSet<Vec<u16>>,
    /// Those of the folders around them.
    around: HashSet<Vec<u16>>,
    ids: HashSet<FileId>,
    /// Whether that can happen at all.
    nested: bool,
    /// Whether a source is in another one.
    inside: bool,
}

/// A folder and all folders above it.
struct Line {
    /// The innermost first.
    ids: Vec<FileId>,
    /// Every one of them has an identity.
    complete: bool,
    /// Key of the real path of the folder.
    path: Vec<u16>,
}

impl Line {
    fn path_of(&self, name: &OsStr) -> Vec<u16> {
        let mut path = self.path.clone();
        if path.last() != Some(&SLASH) {
            path.push(SLASH);
        }
        path.extend(key(name));
        path
    }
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
            limits: HashMap::new(),
            shares: HashMap::new(),
            sources: Sources::default(),
            waiting: vec![],
        }
    }

    pub fn prepare(&mut self, entries: Vec<Entry>) {
        let with = self.run.with;
        with.watch.phase(Phase::Preparing);
        // Sources that stay, and are not to be replaced by others any more than those that go.
        let mut refused = vec![];
        for entry in entries.into_iter().rev() {
            if with.control.check().is_err() {
                return;
            }
            let facts = match with.disk.facts(&entry.source) {
                Ok(facts) => facts,
                Err(e) => {
                    self.run.count(1, 0);
                    let error = failed(&e, &entry.source);
                    self.run.report(error, entry);
                    continue;
                }
            };
            let confirmed = with.exact.and_then(|exact| exact.get(&entry.source));
            if confirmed.is_some_and(|confirmed| !facts.is_still(confirmed)) {
                self.run.count(1, 0);
                let error = ErrorInfo::new(ErrorCode::Changed).at(shown(&entry.source));
                self.run.report(error, entry);
                continue;
            }
            let folder = entry.target.parent().unwrap_or(&entry.target).to_owned();
            for place in [&entry.source, &folder] {
                trouble::know(with.disk, with.control, place);
            }
            let line = self.line(&folder);
            let other_drive = match (line.ids.first(), facts.id) {
                (Some(target), Some(source)) => target.volume != source.volume,
                _ => false,
            };
            let inside = facts.is_folder() && self.is_within(&entry.source, facts.id, &folder);
            let both = with.conflicts.told(&entry.source);
            let mut item = Item::new(entry, facts, !with.moving() || other_drive);
            item.both = both;
            let volume = line.ids.first().map(|id| id.volume);
            item.share = self.shares.entry(volume).or_default().clone();
            if inside {
                // A folder cannot contain itself.
                self.run.count(1, 0);
                refused.push((item.source.clone(), item.facts.id));
                self.run.fail_alone(item, ErrorCode::Unsupported.into());
                continue;
            }
            let (items, bytes) = self.run.weigh(&item);
            item.weight = Some((items, bytes));
            self.run.total(&item, items, bytes);
            self.stack.push(item);
        }
        self.know_sources(&refused);
        if self.sources.inside && self.leave_to_folders() {
            self.sources = Sources::default();
            self.know_sources(&refused);
        }
    }

    /// Takes out items that go with a folder around them, which was selected, too, as in the
    /// results of a search. Otherwise it would depend on the order whether they are in the new
    /// folder, beside it, or both. Copies are made of both. Returns whether there were any.
    fn leave_to_folders(&mut self) -> bool {
        let with = self.run.with;
        if with.mode != Mode::Move || with.exact.is_some() {
            return false;
        }
        let items = std::mem::take(&mut self.stack);
        let mut folders = HashSet::new();
        let goes = |item: &&Item| {
            let stays = item.decision.map(|d| d.resolution) == Some(Resolution::Skip);
            item.facts.is_folder() && !stays
        };
        for item in items.iter().filter(goes) {
            let source = self.path_of(&item.source);
            // One that is in its place already takes nothing along.
            if source != self.path_of(&item.target) {
                folders.insert(source);
            }
        }
        let count = items.len();
        for item in items {
            let path = self.path_of(&item.source);
            if names::folders(&path).any(|above| folders.contains(above)) {
                let (items, bytes) = self.run.weigh(&item);
                self.run.total(&item, -items, -bytes);
            } else {
                self.stack.push(item);
            }
        }
        self.stack.len() < count
    }

    /// Looks whether sources and targets are in the places of others, or in them.
    fn know_sources(&mut self, refused: &[(PathBuf, Option<FileId>)]) {
        let mut sources = Sources {
            ids: (self.stack.iter().map(|item| item.facts.id))
                .chain(refused.iter().map(|(_, id)| *id))
                .flatten()
                .collect(),
            ..Sources::default()
        };
        let mut targets = HashSet::new();
        let mut above_targets = HashSet::new();
        let folders_above = |path: &[u16], above: &mut HashSet<Vec<u16>>| {
            for folder in names::folders(path) {
                if !above.insert(folder.to_vec()) {
                    break;
                }
            }
        };
        let items = std::mem::take(&mut self.stack);
        for item in &items {
            let folder = item.target.parent().unwrap_or(&item.target);
            let line = self.line(folder);
            sources.nested |= line.ids.iter().any(|id| sources.ids.contains(id));
            let (source, target) = (self.path_of(&item.source), self.path_of(&item.target));
            folders_above(&source, &mut sources.around);
            folders_above(&target, &mut above_targets);
            if source != target {
                targets.insert(target);
            }
            sources.paths.insert(source);
        }
        self.stack = items;
        for (path, _) in refused {
            let path = self.path_of(path);
            folders_above(&path, &mut sources.around);
            sources.paths.insert(path);
        }
        let mut paths = sources.paths.iter();
        sources.nested |= paths.any(|path| above_targets.contains(path) || targets.contains(path))
            || targets.iter().any(|path| sources.around.contains(path));
        sources.inside = sources.paths.iter().any(|p| sources.around.contains(p));
        if sources.nested || sources.inside {
            self.sources = sources;
        }
    }

    /// An item that was selected together with a folder around it was counted twice, and one that
    /// came into a folder which is transferred itself not at all.
    pub fn count_again(&self, items: i64, bytes: i64) {
        if (self.sources.inside || self.sources.nested) && self.run.with.control.check().is_ok() {
            let known = |sum: &AtomicI64| sum.load(Ordering::Relaxed);
            let (all, all_bytes) = (known(&self.run.items), known(&self.run.bytes));
            self.run.count(items - all, bytes - all_bytes);
        }
    }

    /// Whether an existing item is one of the sources, or in one of them.
    fn is_source(&mut self, path: &Path, id: Option<FileId>) -> bool {
        if !self.sources.nested {
            return false;
        }
        let line = self.line(path.parent().unwrap_or(path));
        let path = self.path_of(path);
        let ids = &self.sources.ids;
        id.is_some_and(|id| ids.contains(&id))
            || line.ids.iter().any(|id| ids.contains(id))
            || self.sources.paths.contains(&path)
            || names::folders(&path).any(|above| self.sources.paths.contains(above))
    }

    /// Whether an existing folder contains one of the sources.
    fn has_sources(&mut self, folder: &Path) -> bool {
        self.sources.nested && {
            let path = self.path_of(folder);
            self.sources.around.contains(&path)
        }
    }

    /// Before anything is written: asks about names that are taken, and looks whether there is
    /// enough space.
    pub fn clear_the_way(&mut self) {
        let conflicts = self.run.with.conflicts;
        if conflicts.asks_first() && !self.stack.is_empty() {
            let items = std::mem::take(&mut self.stack);
            for (mut item, action) in self.settle_names(items.into_iter().rev().collect()) {
                if action == Some(Action::Skip) {
                    self.run.skip(item);
                    continue;
                }
                // Whoever takes the name in the meantime is noticed.
                item.probe = action.is_some();
                self.stack.push(item);
            }
            self.stack.reverse();
        }
        self.wait_for_space();
        conflicts.begin();
    }

    /// See [`Transfer::ask_first`].
    pub fn ask_about(&mut self, entries: Vec<Entry>) -> Vec<Entry> {
        let with = self.run.with;
        let mut items = vec![];
        let mut others = vec![];
        for entry in entries {
            match with.disk.facts(&entry.source) {
                Ok(facts) => items.push(Item::new(entry, facts, false)),
                Err(_) => others.push(entry),
            }
        }
        let settled = self.settle_names(items);
        with.conflicts.begin();
        with.watch.phase(Phase::Preparing);
        others.extend(settled.into_iter().map(|(mut item, action)| {
            if action == Some(Action::KeepBoth)
                && let Some(both) = item.both.take()
            {
                with.conflicts.tell(&item.source, both);
            }
            item.into_entry()
        }));
        others
    }

    /// Finds out what to do with each item, and waits until the user has decided about all whose
    /// names are taken. What fails, or is in its place already, is left out.
    fn settle_names(&mut self, items: Vec<Item>) -> Vec<(Item, Option<Action>)> {
        let Transfer {
            control,
            watch,
            conflicts,
            ..
        } = self.run.with;
        let mut settled = vec![];
        let mut open = items;
        while control.check().is_ok() {
            for item in open.drain(..) {
                if control.check().is_err() {
                    return settled;
                }
                settled.extend(self.judge(item));
            }
            match conflicts.next() {
                Next::Decided => open = conflicts.take_decided(),
                Next::Settled => break,
                Next::Open => {
                    watch.phase(Phase::NeedsDecision);
                    self.compare_or_wait();
                }
            }
        }
        settled
    }

    /// Pauses while the drives of the targets have less space than the copies need.
    fn wait_for_space(&mut self) {
        let with = self.run.with;
        loop {
            // The folder and the bytes for each drive, and whether all of them are certain.
            let mut drives: HashMap<Option<u64>, (PathBuf, i64, bool)> = HashMap::new();
            for index in 0..self.stack.len() {
                let item = &self.stack[index];
                let bytes = item.weight.map_or(0, |(_, bytes)| bytes);
                if !item.by_copy || bytes == 0 {
                    continue;
                }
                let folder = item.target.parent().unwrap_or(&item.target).to_owned();
                // Of a folder that is united with another one, some may be skipped.
                let certain = !(item.probe && item.facts.is_folder());
                let volume = self.line(&folder).ids.first().map(|id| id.volume);
                let drive = drives.entry(volume).or_insert((folder, 0, true));
                drive.1 += bytes;
                drive.2 &= certain;
            }
            let missing = drives.into_values().find_map(|(folder, bytes, certain)| {
                let reason = trouble::missing(with.disk, &folder, bytes.max(0).cast_unsigned())?;
                Some((reason, certain))
            });
            let Some((reason, certain)) = missing else {
                return;
            };
            if with.control.halt(reason).is_err() || !certain {
                return;
            }
        }
    }

    /// Whether a folder is `outer` or somewhere inside it.
    fn is_within(&mut self, outer: &Path, id: Option<FileId>, folder: &Path) -> bool {
        let line = self.line(folder);
        if let Some(id) = id
            && (line.complete || line.ids.contains(&id))
        {
            return line.ids.contains(&id);
        }
        // Drives that do not number their items leave only the path.
        let outer = self.path_of(outer);
        let rest = line.path.strip_prefix(outer.as_slice());
        rest.is_some_and(|rest| rest.is_empty() || outer.last() == Some(&SLASH) || rest[0] == SLASH)
    }

    /// Whether two paths are one place, however they lead there.
    fn is_same_place(&mut self, a: &Path, b: &Path) -> bool {
        a == b || self.path_of(a) == self.path_of(b)
    }

    /// Key of the real path of an item, which is not followed itself.
    fn path_of(&mut self, item: &Path) -> Vec<u16> {
        match (item.parent(), item.file_name()) {
            (Some(folder), Some(name)) => self.line(folder).path_of(name),
            _ => self.line(item).path.clone(),
        }
    }

    fn line(&mut self, folder: &Path) -> Arc<Line> {
        if let Some(line) = self.lines.get(folder) {
            return line.clone();
        }
        // The folder may have been opened through a link, whose identity is of no use here.
        let real = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
        let id = |path| self.run.with.disk.facts(path).ok()?.id;
        let ids: Vec<_> = real.ancestors().map(id).collect();
        let line = Arc::new(Line {
            complete: ids.iter().all(Option::is_some),
            ids: ids.into_iter().flatten().collect(),
            path: key(real.as_os_str()),
        });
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
                if !lock(&self.run.again).is_empty() {
                    continue;
                }
                if !self.waiting.is_empty() {
                    self.stack.append(&mut self.waiting);
                    continue;
                }
                match conflicts.next() {
                    Next::Decided => continue,
                    Next::Settled => return,
                    Next::Open => {}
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

    /// Says what to do with an item, `None` for the action when its name is free. `None` at all
    /// when the user is asked, or when nothing is left to do.
    fn judge(&mut self, mut item: Item) -> Option<(Item, Option<Action>)> {
        let with = self.run.with;
        item.meets_source = false;
        if item.gone {
            let error = ErrorInfo::new(ErrorCode::NotFound).at(shown(&item.source));
            self.run.fail(item, error);
            return None;
        }
        if !item.probe {
            return self.confirm(item, None);
        }
        let existing = loop {
            match with.disk.facts(&item.target) {
                Ok(facts) => break facts,
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    let stays = item.decision.map(|d| d.resolution) == Some(Resolution::Skip);
                    let (item, _) = self.confirm(item, None)?;
                    // What the user leaves out stays, although the name is free by now.
                    return Some((item, stays.then_some(Action::Skip)));
                }
                Err(e) => {
                    let error = failed(&e, &item.target);
                    if !self.run.passes(&mut item, &error) {
                        self.run.fail(item, error);
                        return None;
                    }
                }
            }
        };
        (item, _) = self.confirm(item, Some(&existing))?;
        match with.disk.facts(&item.source) {
            Ok(facts) if with.exact.is_some() && !facts.is_still(&item.facts) => {
                let error = ErrorInfo::new(ErrorCode::Changed).at(shown(&item.source));
                self.run.fail(item, error);
                return None;
            }
            // What its folder said may be old, or it was changed since the user saw it.
            Ok(facts) => {
                let more = item.set_facts(facts);
                if more != 0 {
                    self.run.total(&item, 0, more);
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let error = failed(&e, &item.source);
                self.run.fail(item, error);
                return None;
            }
            // Shows when it is read.
            Err(_) => {}
        }
        let differ = |(a, b)| a != b;
        // Two names of one file, which share its number, are still two places.
        let same = !item.facts.id.zip(existing.id).is_some_and(differ)
            && self.is_same_place(&item.source, &item.target);
        if same {
            if !with.moving() {
                return Some((item, Some(Action::KeepBoth)));
            }
            if changes_only_case(&item) {
                return Some((item, None));
            }
            self.run.leave(item);
            return None;
        }
        if !(item.facts.is_folder() && existing.is_folder())
            && self.is_source(&item.target, existing.id)
        {
            if with.moving() && !item.waited && !with.conflicts.asks_first() {
                item.waited = true;
                self.waiting.push(item);
                return None;
            }
            item.meets_source = true;
        }
        let kept = (!existing.is_folder() && with.conflicts.spares())
            .then(|| is_kept(&existing, self.bin_limit(&item.target)));
        let (item, action) = match with.conflicts.judge(item, &existing, kept) {
            Ok(judged) => judged,
            Err(mut item) => {
                let folder = item.facts.is_folder();
                let known = with.known(&item.source);
                let mut limit = self.bin_limit(&item.target);
                if existing.is_folder() {
                    let mut step = || with.control.check();
                    let fits = room::fits(with.disk, &item.target, limit, &mut step);
                    limit = limit.filter(|_| fits);
                }
                loop {
                    let both = self.run.free_name(&item.target, folder, &mut 2);
                    match with
                        .conflicts
                        .ask(*item, (existing, limit), known.clone(), both)
                    {
                        Ok(()) => break,
                        Err(back) => item = back,
                    }
                }
                with.watch.conflicts();
                return None;
            }
        };
        if matches!(action, Action::Replace(_)) && self.costs_a_source(&item, &existing) {
            self.run.fail(item, ErrorCode::Unsupported.into());
            return None;
        }
        Some((item, Some(action)))
    }

    /// Whether replacing the existing item would take away something that is to be transferred.
    fn costs_a_source(&mut self, item: &Item, existing: &Facts) -> bool {
        if item.meets_source {
            return true;
        }
        if !existing.is_folder() {
            return false;
        }
        let folder = item.source.parent().unwrap_or(&item.source).to_owned();
        self.is_within(&item.target, existing.id, &folder)
            || self.has_sources(&item.target)
            || self.is_source(&item.target, existing.id)
            // Perhaps the folder itself by another path, where nothing could tell.
            || (item.facts.is_folder()
                && (item.facts.id.is_none() || existing.id.is_none())
                && item.facts.is_same_item(existing))
    }

    /// See [`Disk::bin_limit`].
    fn bin_limit(&mut self, path: &Path) -> Option<u64> {
        let disk = self.run.with.disk;
        let folder = path.parent().unwrap_or(path);
        if let Some(limit) = self.limits.get(folder) {
            return *limit;
        }
        let limit = disk.bin_limit(path);
        self.limits.insert(folder.to_owned(), limit);
        limit
    }

    /// `None` when an exact transfer finds another item than the one that was decided about.
    fn confirm(&self, item: Item, existing: Option<&Facts>) -> Option<(Item, Option<Action>)> {
        if self.run.with.exact.is_none() || is_as_decided(&item, existing) {
            return Some((item, None));
        }
        let error = ErrorInfo::new(ErrorCode::Changed).at(shown(&item.target));
        self.run.fail(item, error);
        None
    }

    fn step(&mut self, item: Item) {
        let with = self.run.with;
        with.watch.current(&with.known(&item.source));
        let Some((mut item, action)) = self.judge(item) else {
            return;
        };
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
        item.weight = None;
        let (items, bytes) = self.run.weigh(item);
        item.weight = Some((items, bytes));
        self.run.total(item, items - 1, bytes);
    }

    /// Creates the target of a folder that is copied.
    fn create(&mut self, mut item: Item, action: Option<Action>) {
        let run = self.run;
        let with = run.with;
        let mut cleared = None;
        let mut claim = None;
        if let Some(Action::Replace(existing)) = action {
            claim = Some(run.claim(&item.target));
            match run.clear_for_folder(&item.target, &existing) {
                Ok(done) => cleared = Some(done),
                Err(NotPlaced::Failed(error)) => return run.fail(item, error),
                Err(_) => return run.look_again(item),
            }
        }
        let wanted = item.target.clone();
        let mut number = 2;
        if action == Some(Action::KeepBoth) {
            item.target = run.name_beside(item.both.take(), &wanted, true, &mut number);
        }
        let recorded = run.is_recorded(&item, action);
        let root = loop {
            let mut root = None;
            if recorded {
                let effect = with.arrival(&item.source, &item.target, Stamp::default(), true);
                match run.announce(&[(effect, None)]) {
                    Ok(ids) => {
                        root = ids.first().map(|id| Arc::new(Root::new(*id, &item)));
                    }
                    Err(error) => {
                        run.restore(cleared, &wanted);
                        return run.fail(item, error);
                    }
                }
            }
            let created = with.disk.create_folder(&item.target, Some(&item.source));
            let kept = created.map(|()| {
                loop {
                    if !with.moving() {
                        break Ok(());
                    }
                    match run.keeps_all(&item.source, &item.target) {
                        Err(error) if run.passes(&mut item, &error) => {}
                        kept => break kept,
                    }
                }
            });
            if matches!(kept, Ok(Ok(()))) {
                break root;
            }
            if let Some(root) = root {
                run.settle(vec![(root.effect, None)]);
            }
            let e = match kept {
                Ok(lost) => {
                    let _ = with.disk.remove_folder(&item.target);
                    run.restore(cleared, &wanted);
                    return run.fail(item, lost.err().unwrap_or(ErrorCode::Internal.into()));
                }
                Err(e) => e,
            };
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
            item.target = wanted;
            drop(claim);
            return run.fail_or_repeat(item, error);
        };
        if cleared.as_ref().is_some_and(Cleared::is_done) {
            if with.moving() {
                // The new folder is told when all of it is there.
                with.watch.removed(&wanted);
            } else {
                with.watch.replaced(&wanted);
            }
        }
        run.settle(cleared.map(|c| c.result(&wanted)).into_iter().collect());
        if root.is_some() {
            with.conflicts.brought(&item.target);
        }
        drop(claim);
        if let Some(root) = &root {
            if let Some(around) = item.root.replace(root.clone()) {
                around.set_apart(&item.target);
            }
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
        let list = |item: &Item| {
            let children = listed(&item.source)?;
            let taken = if merge { listed(&item.target)? } else { vec![] };
            Ok((children, taken))
        };
        let mut contents = list(&item);
        while let Err(error) = &contents
            && run.passes(&mut item, error)
        {
            contents = list(&item);
        }
        let (mut children, taken) = match contents {
            Ok(contents) => contents,
            Err(error) => {
                if !merge {
                    self.folders.push(Opened::new(&item, root, true, true));
                }
                item.decision = Some(Resolution::Merge.into());
                return run.fail(item, error);
            }
        };
        // What this operation is about to bring there is transferred from where it comes.
        children.retain(|(name, _)| !with.is_temporary(name));
        if !item.by_copy {
            self.run.count(children.len() as i64, 0);
        }
        let taken: HashSet<Vec<u16>> = taken.iter().map(|(name, _)| key(name)).collect();
        self.folders
            .push(Opened::new(&item, root, !merge, children.is_empty()));
        self.stack
            .extend(children.into_iter().rev().map(|(name, facts)| {
                let entry = Entry {
                    source: item.source.join(&name),
                    target: item.target.join(&name),
                    decision: None,
                };
                Item {
                    probe: !taken.is_empty() && taken.contains(&key(&name)),
                    root: item.root.clone(),
                    share: item.share.clone(),
                    ..Item::new(entry, facts, item.by_copy)
                }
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
        let mut removed = vec![];
        if with.moving() {
            left = self.remove_sources(&mut removed);
        }
        let mut settled = vec![];
        let whole = with.control.check().is_ok() && lock(&run.failures).is_empty();
        // Those inside others first: what is in a folder that moves stays as it is then.
        for root in self.roots.into_iter().rev() {
            let gone = root.gone.load(Ordering::Relaxed);
            if with.moving() {
                with.arrived(&root.source, &root.path, gone);
            }
            if !gone && (with.moving() || !whole) {
                tell_parts(with, &root);
            }
            let stamp = *lock(&root.stamp);
            let effect = with.arrival(&root.source, &root.path, stamp, true);
            settled.push((root.effect, Some(effect)));
        }
        run.settle(settled);
        // After what left them, or that would seem to be gone, too.
        removed.iter().for_each(|path| with.watch.removed(path));
        left
    }

    /// `removed` receives the folders that had their contents taken one by one.
    fn remove_sources(&self, removed: &mut Vec<PathBuf>) -> Vec<Opened> {
        let run = self.run;
        let with = run.with;
        // Folders with contents are as durable as these already.
        let empty = self.folders.iter().filter(|folder| folder.empty);
        for folders in empty.collect::<Vec<_>>().chunks(RENAMES) {
            let targets: Vec<_> = folders.iter().map(|folder| &*folder.target).collect();
            if run
                .persist(folders[0], || with.disk.flush(&targets))
                .is_ok()
            {
                continue;
            }
            let flushed = run.flush(targets).into_iter().collect::<Result<Vec<()>>>();
            if let Err(error) = flushed {
                return self.keep_sources(&error);
            }
        }
        // Nobody knows the folders of prepared items.
        let recorded = |folder: &&Opened| folder.recorded && with.mode != Mode::Place;
        let effects: Vec<_> = self
            .folders
            .iter()
            .rev()
            .filter(recorded)
            .map(|folder| (folder.removal(), None))
            .collect();
        let mut ids = match run.announce(&effects) {
            Ok(ids) => ids.into_iter(),
            // Without a record the folders stay, empty.
            Err(error) => return self.keep_sources(&error),
        };
        let mut settled = vec![];
        let mut left = vec![];
        let mut gone: HashSet<&Path> = HashSet::new();
        for folder in self.folders.iter().rev() {
            let recorded = recorded(&folder);
            let id = if recorded { ids.next() } else { None };
            if recorded && id.is_none() {
                continue;
            }
            let result = run.persist(folder, || with.disk.remove_folder(&folder.source));
            if let Some(id) = id {
                settled.push((id, result.is_ok().then(|| folder.removal())));
            }
            match result {
                Ok(()) => {
                    gone.insert(&folder.source);
                    if let Some(root) = &folder.root {
                        root.gone.store(true, Ordering::Relaxed);
                    }
                    if recorded {
                        removed.push(folder.source.clone());
                    }
                }
                Err(e)
                    if e.kind() == ErrorKind::NotFound
                        && (folder.source.ancestors().any(|above| gone.contains(above))
                            || with.is_gone(&folder.source)) => {}
                Err(e) => {
                    left.push(folder.again());
                    // Something was skipped, failed or is new.
                    if e.kind() != ErrorKind::DirectoryNotEmpty {
                        self.report(folder, failed(&e, &folder.source));
                    }
                }
            }
        }
        run.settle(settled);
        left.reverse();
        left
    }

    /// Reports that the source folders are still there, once for each that is not inside
    /// another one.
    fn keep_sources(&self, error: &ErrorInfo) -> Vec<Opened> {
        if error.code != ErrorCode::Cancelled {
            let all: HashSet<&Path> = self.folders.iter().map(Opened::source).collect();
            let inside = |folder: &Opened| {
                let mut above = folder.source.ancestors().skip(1);
                above.any(|above| all.contains(above))
            };
            for folder in self.folders.iter().filter(|folder| !inside(folder)) {
                self.report(folder, error.clone());
            }
        }
        self.folders.iter().map(Opened::again).collect()
    }

    fn report(&self, folder: &Opened, error: ErrorInfo) {
        let entry = Entry {
            source: folder.source.clone(),
            target: folder.target.clone(),
            decision: Some(Resolution::Merge.into()),
        };
        self.run.count(1, 0);
        self.run.report(error, entry);
    }
}

/// Tells what is in a new folder that is not complete, item by item: whoever follows an item needs
/// to know on which side it is now. Compares the disk, because that is rarely needed, and noting
/// every file would take memory each time.
fn tell_parts(with: &Transfer<'_>, root: &Root) {
    let mut arrived = vec![];
    let mut complete = true;
    let mut open = vec![(root.source.clone(), root.path.clone())];
    while let Some((source, target)) = open.pop() {
        let Ok(there) = with.disk.list(&target) else {
            complete = false;
            continue;
        };
        // What cannot be read is not known to be gone.
        let left = with.disk.list(&source).ok();
        let left = left.map(|left| left.iter().map(|(name, _)| key(name)).collect());
        let left: Option<HashSet<Vec<u16>>> = left;
        let known = left.as_ref().map_or(0, HashSet::len);
        let mut both = 0;
        for (name, facts) in there {
            if with.is_temporary(&name) {
                continue;
            }
            let stays = left.as_ref().is_none_or(|left| left.contains(&key(&name)));
            both += usize::from(stays);
            let paths = (source.join(&name), target.join(&name));
            if lock(&root.apart).contains(&key(paths.1.as_os_str())) {
                // Was told with its own old name.
                continue;
            }
            // Everything in a folder that is gone from there has arrived with it.
            if stays && facts.is_folder() {
                open.push(paths.clone());
            }
            arrived.push((paths, !stays));
        }
        complete &= left.is_some() && both == known;
    }
    // Moving leaves nothing behind when it is complete.
    if with.mode != Mode::Copy || !complete {
        for ((source, target), gone) in arrived {
            with.arrived(&source, &target, gone);
        }
    }
}

/// Whether a name still belongs to the item for which the decision about it was made.
fn is_as_decided(item: &Item, existing: Option<&Facts>) -> bool {
    match (item.decision, existing) {
        (None, None) => true,
        (Some(decision), Some(existing)) => match decision.about {
            Some(about) => existing.is_still(&about),
            // A folder of this operation that is continued.
            None => decision.resolution == Resolution::Merge && existing.is_folder(),
        },
        (Some(decision), None) => decision.about.is_none(),
        (None, Some(_)) => false,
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
