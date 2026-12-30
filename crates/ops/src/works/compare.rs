use super::careful::Careful;
use super::{count_one, split};
use crate::disk::{Disk, Facts, ItemKind};
use crate::names::key;
use crate::paths::{failed, shown};
use crate::transfer::{
    Confirmed, Decision, Entry, Found, Mode, Phase, TOLERANCE, Transfer, describe,
};
use crate::work::{Tools, Work, take_chosen};
use gf_contracts::ops::{Difference, DifferenceKind, FileFacts, Resolution, Side, SyncChange};
use gf_contracts::{ErrorCode, ErrorInfo, FileKind, path_from_text, path_text};
use gf_runtime::Result;
use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

/// Finds the differences between two folders.
pub struct Compare {
    left: PathBuf,
    right: PathBuf,
    contents: bool,
    /// Also in the folders that both have.
    recursive: bool,
    todo: Vec<Pair>,
}

/// Paths below both folders that belong together. They can differ in the letter case.
#[derive(Clone, Default)]
struct Pair {
    left: PathBuf,
    right: PathBuf,
}

/// Two files of the same size, of which nobody read the contents yet.
struct Same {
    pair: Pair,
    left: Facts,
    right: Facts,
}

/// What a round found and did not finish.
#[derive(Default)]
struct Open {
    folders: Vec<Pair>,
    same: Vec<Same>,
}

/// One of the two chosen folders.
struct Root {
    /// As it was chosen.
    shown: PathBuf,
    /// Where it leads, if it is a link.
    real: PathBuf,
}

impl Root {
    fn open(disk: &dyn Disk, path: &Path) -> Result<Self> {
        let real = follow(disk, path)?;
        let facts = disk.facts(&real).map_err(|e| failed(&e, path))?;
        if !facts.is_folder() {
            return Err(ErrorInfo::new(ErrorCode::NotAFolder).at(shown(path)));
        }
        Ok(Self {
            shown: path.to_owned(),
            real,
        })
    }

    fn list(&self, disk: &dyn Disk, path: &Path) -> Result<Vec<(OsString, Facts)>> {
        let listed = disk.list(&below(&self.real, path));
        listed.map_err(|e| failed(&e, &below(&self.shown, path)))
    }

    fn facts(&self, disk: &dyn Disk, path: &Path) -> Result<Facts> {
        let facts = disk.facts(&below(&self.real, path));
        facts.map_err(|e| failed(&e, &below(&self.shown, path)))
    }
}

/// Where a chosen folder is, which can be a link to one.
fn follow(disk: &dyn Disk, path: &Path) -> Result<PathBuf> {
    let facts = disk.facts(path).map_err(|e| failed(&e, path))?;
    if facts.kind == (ItemKind::Link { folder: true }) {
        std::fs::canonicalize(path).map_err(|e| failed(&e, path))
    } else {
        Ok(path.to_owned())
    }
}

type Item = (OsString, Facts);

/// Puts together what has the same name: exactly the same as far as possible, because folders
/// can have names that differ only in the letter case. Sorted by name.
pub(super) fn pairs(left: Vec<Item>, right: Vec<Item>) -> Vec<(Option<Item>, Option<Item>)> {
    let mut others: HashMap<OsString, Facts> = right.into_iter().collect();
    let mut pairs = vec![];
    let mut rest = vec![];
    for (name, facts) in left {
        match others.remove_entry(&name) {
            Some(other) => pairs.push((Some((name, facts)), Some(other))),
            None => rest.push((name, facts)),
        }
    }
    let mut others: Vec<Item> = others.into_iter().collect();
    others.sort_by(|a, b| a.0.cmp(&b.0));
    let mut similar: HashMap<Vec<u16>, VecDeque<Item>> = HashMap::new();
    for item in others {
        similar.entry(key(&item.0)).or_default().push_back(item);
    }
    rest.sort_by(|a, b| a.0.cmp(&b.0));
    for item in rest {
        let other = similar.get_mut(&key(&item.0)).and_then(VecDeque::pop_front);
        pairs.push((Some(item), other));
    }
    let others = similar.into_values().flatten();
    pairs.extend(others.map(|item| (None, Some(item))));
    pairs.sort_by_cached_key(|(left, right)| {
        let name = left.as_ref().or(right.as_ref()).map(|item| item.0.clone());
        let name = name.unwrap_or_default();
        (key(&name), name)
    });
    pairs
}

impl Compare {
    pub fn new(left: PathBuf, right: PathBuf, contents: bool, recursive: bool) -> Result<Self> {
        if key(left.as_os_str()) == key(right.as_os_str()) {
            return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(&right)));
        }
        Ok(Self {
            left,
            right,
            contents,
            recursive,
            todo: vec![Pair::default()],
        })
    }

    fn report(
        &self,
        tools: &Tools<'_>,
        kind: DifferenceKind,
        left: Option<(&Path, &Facts)>,
        right: Option<(&Path, &Facts)>,
    ) {
        let describe = |root: &Path, (path, facts): (&Path, &Facts)| {
            // Joined here, because the path of a chosen folder itself is empty.
            describe(&below(root, path), facts)
        };
        let path = left.or(right).map_or(Path::new(""), |(path, _)| path);
        tools.watch.found(Found::Difference(Difference {
            path: path_text(path),
            kind,
            left: left.map(|side| describe(&self.left, side)),
            right: right.map(|side| describe(&self.right, side)),
        }));
    }

    fn differ(&self, tools: &Tools<'_>, kind: DifferenceKind, same: &Same) {
        let Same { pair, left, right } = same;
        let (left, right) = ((&*pair.left, left), (&*pair.right, right));
        self.report(tools, kind, Some(left), Some(right));
    }

    /// Compares two items with the same name as far as that is possible without reading them.
    fn pair(&self, tools: &Tools<'_>, items: Same, open: &mut Open) {
        let (left, right) = (&items.left, &items.right);
        if left.is_folder() && right.is_folder() {
            open.folders.push(items.pair);
        } else if left.kind != right.kind {
            self.differ(tools, DifferenceKind::Different, &items);
        } else if left.size == right.size && self.contents {
            open.same.push(items);
        } else if left.size != right.size || (left.modified - right.modified).abs() > TOLERANCE {
            self.differ(tools, newer(left, right), &items);
        }
    }

    /// Compares what is directly in two folders.
    fn folder(
        &self,
        tools: &Tools<'_>,
        (left, right): (&Root, &Root),
        folder: &Pair,
        open: &mut Open,
    ) -> Result<()> {
        let left = left.list(tools.disk, &folder.left)?;
        let right = right.list(tools.disk, &folder.right)?;
        let mut inner = Open::default();
        for pair in pairs(left, right) {
            match pair {
                (Some((name, left)), Some((other, right))) => {
                    let pair = Pair {
                        left: folder.left.join(name),
                        right: folder.right.join(other),
                    };
                    self.pair(tools, Same { pair, left, right }, &mut inner);
                }
                (Some((name, facts)), None) => {
                    let path = folder.left.join(name);
                    let kind = DifferenceKind::OnlyLeft;
                    self.report(tools, kind, Some((&path, &facts)), None);
                }
                (None, Some((name, facts))) => {
                    let path = folder.right.join(name);
                    let kind = DifferenceKind::OnlyRight;
                    self.report(tools, kind, None, Some((&path, &facts)));
                }
                (None, None) => {}
            }
        }
        open.same.append(&mut inner.same);
        if self.recursive {
            open.folders.extend(inner.folders.into_iter().rev());
        }
        Ok(())
    }

    fn is_same(&self, tools: &Tools<'_>, roots: (&Root, &Root), same: &Same) -> Result<bool> {
        let left = roots.0.real.join(&same.pair.left);
        let right = roots.1.real.join(&same.pair.right);
        tools.watch.current(&self.left.join(&same.pair.left));
        if same.left.kind != ItemKind::File {
            let target = |path: &Path| std::fs::read_link(path).map_err(|e| failed(&e, path));
            return Ok(target(&left)? == target(&right)?);
        }
        let mut read = 0;
        let mut step = |bytes| {
            read += bytes;
            tools.control.moved(bytes)
        };
        let result = tools.disk.same_contents(&left, &right, &mut step);
        // The rest of files that differ is not read.
        let expected = super::size(&same.left);
        tools.watch.total(0, read as i64 - expected);
        result
    }

    /// An error with the path as it was chosen.
    fn known(&self, roots: (&Root, &Root), mut error: ErrorInfo) -> ErrorInfo {
        for (root, shown_root) in [(roots.0, &self.left), (roots.1, &self.right)] {
            let path = error.path.as_ref().map(|path| path_from_text(path));
            let real = PathBuf::from(shown(&root.real));
            if let Some(rest) = path.as_ref().and_then(|path| path.strip_prefix(&real).ok()) {
                error.path = Some(shown(&below(shown_root, rest)));
                break;
            }
        }
        error
    }
}

/// Joining an empty path would add a separator.
fn below(root: &Path, path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        root.to_owned()
    } else {
        root.join(path)
    }
}

fn newer(left: &Facts, right: &Facts) -> DifferenceKind {
    if left.modified > right.modified + TOLERANCE {
        DifferenceKind::NewerLeft
    } else if right.modified > left.modified + TOLERANCE {
        DifferenceKind::NewerRight
    } else {
        DifferenceKind::Different
    }
}

impl Work for Compare {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let Tools { disk, watch, .. } = *tools;
        let mut errors = vec![];
        let mut again = vec![];
        let mut open = Open::default();
        watch.phase(Phase::Preparing);
        if self.todo.is_empty() {
            return Ok(errors);
        }
        let left = Root::open(disk, &self.left)?;
        let right = Root::open(disk, &self.right)?;
        let roots = (&left, &right);
        for pair in std::mem::take(&mut self.todo).into_iter().rev() {
            let facts = left
                .facts(disk, &pair.left)
                .and_then(|a| Ok((a, right.facts(disk, &pair.right)?)));
            match facts {
                Ok((left, right)) => self.pair(tools, Same { pair, left, right }, &mut open),
                Err(error) => {
                    count_one(tools);
                    errors.push(error);
                    again.push(pair);
                }
            }
        }
        while let Some(folder) = open.folders.pop() {
            tools.control.check()?;
            watch.current(&below(&self.left, &folder.left));
            count_one(tools);
            if let Err(error) = self.folder(tools, roots, &folder, &mut open) {
                errors.push(error);
                again.push(folder);
            }
        }
        let same = open.same;
        watch.total(
            same.len() as i64,
            same.iter().map(|same| super::size(&same.left)).sum(),
        );
        watch.phase(Phase::Running);
        for same in same {
            tools.control.check()?;
            match self.is_same(tools, roots, &same) {
                Ok(true) => {}
                Ok(false) => self.differ(tools, newer(&same.left, &same.right), &same),
                Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
                Err(error) => {
                    errors.push(self.known(roots, error));
                    again.push(same.pair);
                }
            }
            tools.control.finished_item();
        }
        self.todo = again;
        Ok(errors)
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        Some(Box::new(Self {
            left: self.left.clone(),
            right: self.right.clone(),
            todo: take_chosen(&mut self.todo, chosen),
            ..*self
        }))
    }
}

/// Copies differences to the other folder.
pub struct Synchronise {
    left: PathBuf,
    right: PathBuf,
    verify: bool,
    /// The user agreed that files are lost which the recycle bin does not take.
    for_good: bool,
    todo: Vec<Todo>,
}

enum Todo {
    /// Confirmed again before each attempt.
    Change(Change),
    /// The rest of a new folder that is there already.
    Rest(Entry),
}

struct Change {
    /// Below both folders.
    path: PathBuf,
    /// Its difference holds the facts of both sides that the user saw.
    chosen: SyncChange,
}

impl Synchronise {
    pub fn new(
        left: PathBuf,
        right: PathBuf,
        changes: Vec<SyncChange>,
        verify: bool,
    ) -> Result<Self> {
        let changes = changes.into_iter().map(|chosen| {
            let path = path_from_text(&chosen.difference.path);
            let inside = |part: Component<'_>| match part {
                // A colon would lead to alternate data.
                Component::Normal(name) => !name.as_encoded_bytes().contains(&b':'),
                _ => false,
            };
            if path.as_os_str().is_empty() || !path.components().all(inside) {
                return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(&chosen.difference.path));
            }
            let path = path.components().collect();
            Ok(Todo::Change(Change { path, chosen }))
        });
        Ok(Self {
            todo: changes.collect::<Result<_>>()?,
            verify,
            for_good: false,
            left,
            right,
        })
    }

    pub fn replacing_for_good(self, for_good: bool) -> Self {
        Self { for_good, ..self }
    }

    /// The entry and the facts of its source. Fails unless both sides are as they were compared.
    fn entry(&self, tools: &Tools<'_>, change: &Change) -> Result<(Entry, Facts)> {
        let disk = tools.disk;
        let Difference { left, right, .. } = &change.chosen.difference;
        let (from, to, source_root, target_root) = match change.chosen.to {
            Side::Right => (left, right, &self.left, &self.right),
            Side::Left => (right, left, &self.right, &self.left),
        };
        let from = from.as_ref().ok_or(ErrorCode::InvalidRequest)?;
        let source = named_like(disk, source_root, &change.path, Some(from));
        let target = named_like(disk, target_root, &change.path, to.as_ref());
        let changed = |path: &Path| ErrorInfo::new(ErrorCode::Changed).at(shown(path));
        let facts = |path: &Path| match disk.facts(path) {
            Ok(facts) => Ok(Some(facts)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(failed(&e, path)),
        };
        let now = facts(&source)?.filter(|now| is_as(now, from));
        let now = now.ok_or_else(|| changed(&source))?;
        let about = match (to, facts(&target)?) {
            (None, None) => None,
            (Some(to), Some(now)) if is_as(&now, to) => Some(now),
            _ => return Err(changed(&target)),
        };
        let other = |to: &FileFacts| (to.kind == FileKind::Folder) != now.is_folder();
        if to.as_ref().is_some_and(other) {
            return Err(ErrorInfo::new(ErrorCode::AlreadyExists).at(shown(&target)));
        }
        let entry = Entry {
            source,
            target,
            // Holds only for what was compared.
            decision: about.map(|about| Decision {
                about: Some(about),
                ..Resolution::Replace.into()
            }),
        };
        Ok((entry, now))
    }

    /// Fails for a file that would be lost although the user has not agreed. `limits` are those
    /// of the folders, see [`Disk::bin_limit`].
    fn keep(
        &self,
        tools: &Tools<'_>,
        (entry, facts): (Entry, Facts),
        limits: &mut HashMap<PathBuf, Option<u64>>,
    ) -> Result<(Entry, Facts)> {
        let replaced = entry.decision.and_then(|decision| decision.about);
        if let Some(replaced) = replaced.filter(|replaced| !self.for_good && !replaced.is_folder())
        {
            let folder = entry.target.parent().unwrap_or(&entry.target);
            let limit = match limits.get(folder) {
                Some(limit) => *limit,
                None => {
                    let limit = tools.disk.bin_limit(&entry.target);
                    limits.insert(folder.to_owned(), limit);
                    limit
                }
            };
            if limit.is_none_or(|limit| replaced.size > limit) {
                return Err(no_bin(&entry.target));
            }
        }
        Ok((entry, facts))
    }
}

fn no_bin(path: &Path) -> ErrorInfo {
    ErrorInfo::new(ErrorCode::NoRecycleBin).at(shown(path))
}

/// The path of an item in one of the two folders, where the letter case of its name and of the
/// folders around it can be another one than in `path`. Where nothing has a similar name, it is
/// `path` itself.
fn named_like(disk: &dyn Disk, root: &Path, path: &Path, facts: Option<&FileFacts>) -> PathBuf {
    let name = path.file_name().unwrap_or_default();
    let known = facts.map(|facts| path_from_text(&facts.path));
    let known = known.as_ref().and_then(|known| known.file_name());
    let name = known
        .filter(|known| key(known) == key(name))
        .unwrap_or(name);
    let above = path.parent().unwrap_or(Path::new(""));
    let mut folder = below(root, above);
    if disk.facts(&folder).is_err() {
        folder = above.iter().fold(root.to_owned(), |folder, name| {
            let similar = similar(disk, &folder, name);
            folder.join(similar.as_deref().unwrap_or(name))
        });
    }
    folder.join(name)
}

/// The name of a folder in `folder` that differs from `name` only in the letter case, when
/// there is none with exactly this name.
fn similar(disk: &dyn Disk, folder: &Path, name: &OsStr) -> Option<OsString> {
    match disk.facts(&folder.join(name)) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        _ => return None,
    }
    let list = disk.list(&follow(disk, folder).ok()?).ok()?;
    let mut names = list.into_iter().map(|(name, _)| name);
    names.find(|other| key(other) == key(name))
}

fn is_as(now: &Facts, then: &FileFacts) -> bool {
    let folder = then.kind == FileKind::Folder;
    now.is_folder() == folder
        && (folder || (then.size == Some(now.size as f64) && then.modified_ms == now.modified_ms()))
}

impl Work for Synchronise {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        tools.watch.phase(Phase::Preparing);
        let mut errors = vec![];
        let mut entries = vec![];
        let mut confirmed = Confirmed::new();
        let mut running = HashMap::new();
        let mut limits = HashMap::new();
        for todo in std::mem::take(&mut self.todo) {
            tools.control.check()?;
            let change = match todo {
                Todo::Change(change) => change,
                Todo::Rest(entry) => {
                    entries.push(entry);
                    continue;
                }
            };
            let entry = self.entry(tools, &change);
            match entry.and_then(|entry| self.keep(tools, entry, &mut limits)) {
                Ok((entry, facts)) => {
                    confirmed.insert(entry.source.clone(), facts);
                    running.insert(entry.source.clone(), change);
                    entries.push(entry);
                }
                Err(error) => {
                    count_one(tools);
                    let place = match change.chosen.to {
                        Side::Right => &self.left,
                        Side::Left => &self.right,
                    };
                    errors.push(match error.path {
                        Some(_) => error,
                        None => error.at(shown(&place.join(&change.path))),
                    });
                    self.todo.push(Todo::Change(change));
                }
            }
        }
        // The recycle bin may have become smaller since.
        let disk = Careful::losing_nothing(tools.disk);
        let careful = Tools {
            disk: &disk,
            ..*tools
        };
        let outcome = Transfer {
            verify: self.verify,
            exact: Some(&confirmed),
            ..Transfer::new(if self.for_good { tools } else { &careful }, Mode::Copy)
        }
        .run(entries, vec![]);
        let (failures, failed) = split(outcome);
        for (mut error, entry) in failures.into_iter().zip(failed) {
            let merge = |decision: Decision| decision.resolution == Resolution::Merge;
            let begun = entry.decision.is_some_and(merge);
            if disk.has_kept(&entry.target) {
                error = no_bin(&entry.target);
            }
            match running.remove(&entry.source) {
                Some(change) if !begun => {
                    if error.code == ErrorCode::NotFound {
                        // One of the sides went away in the meantime.
                        error.code = ErrorCode::Changed;
                    }
                    self.todo.push(Todo::Change(change));
                }
                _ => self.todo.push(Todo::Rest(entry)),
            }
            errors.push(error);
        }
        tools.control.check()?;
        Ok(errors)
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        Some(Box::new(Self {
            left: self.left.clone(),
            right: self.right.clone(),
            verify: self.verify,
            for_good: self.for_good,
            todo: take_chosen(&mut self.todo, chosen),
        }))
    }
}
