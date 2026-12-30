use super::{Transfers, count_one};
use crate::disk::{Facts, ItemKind};
use crate::names::key;
use crate::paths::{failed, shown};
use crate::transfer::{Decision, Entry, Found, Mode, Phase, TOLERANCE, describe};
use crate::work::{Tools, Work};
use gf_contracts::ops::{Difference, DifferenceKind, FileFacts, Resolution, Side, SyncChange};
use gf_contracts::{ErrorCode, ErrorInfo, FileKind, path_from_text, path_text};
use gf_runtime::Result;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Finds the differences between two folders with everything inside.
pub struct Compare {
    left: PathBuf,
    right: PathBuf,
    contents: bool,
    /// Paths below both folders that are to be compared; at first the empty one.
    todo: Vec<PathBuf>,
}

/// Two files of the same size, of which nobody read the contents yet.
struct Same {
    path: PathBuf,
    left: Facts,
    right: Facts,
}

impl Compare {
    pub fn new(left: PathBuf, right: PathBuf, contents: bool) -> Result<Self> {
        if key(left.as_os_str()) == key(right.as_os_str()) {
            return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(&right)));
        }
        Ok(Self {
            left,
            right,
            contents,
            todo: vec![PathBuf::new()],
        })
    }

    fn report(
        &self,
        tools: &Tools<'_>,
        path: &Path,
        kind: DifferenceKind,
        left: Option<&Facts>,
        right: Option<&Facts>,
    ) {
        let describe = |root: &Path, facts: &Facts| describe(&below(root, path), facts);
        tools.watch.found(Found::Difference(Difference {
            path: path_text(path),
            kind,
            left: left.map(|facts| describe(&self.left, facts)),
            right: right.map(|facts| describe(&self.right, facts)),
        }));
    }

    /// Compares two items with the same name as far as that is possible without reading them.
    fn pair(
        &self,
        tools: &Tools<'_>,
        path: PathBuf,
        left: Facts,
        right: Facts,
        folders: &mut Vec<PathBuf>,
        same: &mut Vec<Same>,
    ) {
        if left.is_folder() && right.is_folder() {
            folders.push(path);
            return;
        }
        if left.kind != right.kind {
            let kind = DifferenceKind::Different;
            return self.report(tools, &path, kind, Some(&left), Some(&right));
        }
        if left.size == right.size && self.contents {
            same.push(Same { path, left, right });
        } else if left.size != right.size || (left.modified - right.modified).abs() > TOLERANCE {
            self.report(
                tools,
                &path,
                newer(&left, &right),
                Some(&left),
                Some(&right),
            );
        }
    }

    fn is_same(&self, tools: &Tools<'_>, same: &Same) -> Result<bool> {
        let (left, right) = (self.left.join(&same.path), self.right.join(&same.path));
        tools.watch.current(&left);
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
        let mut folders = vec![];
        let mut same = vec![];
        watch.phase(Phase::Preparing);
        for path in std::mem::take(&mut self.todo).into_iter().rev() {
            let facts = |root: &Path| {
                let path = below(root, &path);
                disk.facts(&path).map_err(|e| failed(&e, &path))
            };
            let pair = facts(&self.left).and_then(|left| Ok((left, facts(&self.right)?)));
            match pair {
                Ok((left, right)) => {
                    if path.as_os_str().is_empty() {
                        for (root, facts) in [(&self.left, &left), (&self.right, &right)] {
                            if !facts.is_folder() {
                                let error = ErrorInfo::new(ErrorCode::NotAFolder);
                                return Err(error.at(shown(root)));
                            }
                        }
                    }
                    self.pair(tools, path, left, right, &mut folders, &mut same);
                }
                Err(error) => {
                    count_one(tools);
                    errors.push(error);
                    again.push(path);
                }
            }
        }
        while let Some(folder) = folders.pop() {
            tools.control.check()?;
            watch.current(&below(&self.left, &folder));
            count_one(tools);
            let list = |root: &Path| {
                let path = below(root, &folder);
                disk.list(&path).map_err(|e| failed(&e, &path))
            };
            let lists = list(&self.left).and_then(|left| Ok((left, list(&self.right)?)));
            let (mut left, right) = match lists {
                Ok(lists) => lists,
                Err(error) => {
                    errors.push(error);
                    again.push(folder);
                    continue;
                }
            };
            left.sort_by_cached_key(|(name, _)| key(name));
            let mut right: HashMap<Vec<u16>, (OsString, Facts)> =
                right.into_iter().map(|item| (key(&item.0), item)).collect();
            let mut inner = vec![];
            for (name, facts) in left {
                let path = folder.join(&name);
                match right.remove(&key(&name)) {
                    Some((_, other)) => {
                        self.pair(tools, path, facts, other, &mut inner, &mut same);
                    }
                    None => self.report(tools, &path, DifferenceKind::OnlyLeft, Some(&facts), None),
                }
            }
            let mut right: Vec<_> = right.into_iter().collect();
            right.sort_by(|a, b| a.0.cmp(&b.0));
            for (_, (name, facts)) in right {
                let (path, kind) = (folder.join(name), DifferenceKind::OnlyRight);
                self.report(tools, &path, kind, None, Some(&facts));
            }
            folders.extend(inner.into_iter().rev());
        }
        watch.total(
            same.len() as i64,
            same.iter().map(|same| super::size(&same.left)).sum(),
        );
        watch.phase(Phase::Running);
        for same in same {
            tools.control.check()?;
            match self.is_same(tools, &same) {
                Ok(true) => {}
                Ok(false) => {
                    let (left, right) = (&same.left, &same.right);
                    self.report(
                        tools,
                        &same.path,
                        newer(left, right),
                        Some(left),
                        Some(right),
                    );
                }
                Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
                Err(error) => {
                    errors.push(error);
                    again.push(same.path);
                }
            }
            tools.control.finished_item();
        }
        self.todo = again;
        Ok(errors)
    }
}

/// Copies differences to the other folder.
pub struct Synchronise {
    left: PathBuf,
    right: PathBuf,
    changes: Vec<(PathBuf, SyncChange)>,
    transfers: Transfers,
}

impl Synchronise {
    pub fn new(
        left: PathBuf,
        right: PathBuf,
        changes: Vec<SyncChange>,
        verify: bool,
    ) -> Result<Self> {
        let changes = changes.into_iter().map(|change| {
            let path = path_from_text(&change.difference.path);
            let inside = |part: Component<'_>| match part {
                // A colon would lead to alternate data.
                Component::Normal(name) => !name.as_encoded_bytes().contains(&b':'),
                _ => false,
            };
            if path.as_os_str().is_empty() || !path.components().all(inside) {
                return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(&change.difference.path));
            }
            Ok((path.components().collect(), change))
        });
        Ok(Self {
            changes: changes.collect::<Result<_>>()?,
            transfers: Transfers::of(Mode::Copy, vec![], verify),
            left,
            right,
        })
    }

    /// Fails unless both sides are as they were compared.
    fn entry(&self, tools: &Tools<'_>, path: &Path, change: &SyncChange) -> Result<Entry> {
        let Difference { left, right, .. } = &change.difference;
        let (left_path, right_path) = (self.left.join(path), self.right.join(path));
        let (from, source, to, target) = match change.to {
            Side::Right => (left, left_path, right, right_path),
            Side::Left => (right, right_path, left, left_path),
        };
        let from = from.as_ref().ok_or(ErrorCode::InvalidRequest)?;
        let changed = |path: &Path| ErrorInfo::new(ErrorCode::Changed).at(shown(path));
        let now = tools.disk.facts(&source).map_err(|e| failed(&e, &source))?;
        if !is_as(&now, from) {
            return Err(changed(&source));
        }
        let about = match (to, tools.disk.facts(&target)) {
            (None, Err(e)) if e.kind() == std::io::ErrorKind::NotFound => None,
            (_, Err(e)) => return Err(failed(&e, &target)),
            (Some(to), Ok(now)) if is_as(&now, to) => Some(now),
            (_, Ok(_)) => return Err(changed(&target)),
        };
        let other = |to: &FileFacts| (to.kind == FileKind::Folder) != now.is_folder();
        if to.as_ref().is_some_and(other) {
            return Err(ErrorInfo::new(ErrorCode::AlreadyExists).at(shown(&target)));
        }
        Ok(Entry {
            source,
            target,
            // Holds only for what was compared.
            decision: about.map(|about| Decision {
                resolution: Resolution::Replace,
                about: Some(about),
            }),
        })
    }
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
        for (path, change) in std::mem::take(&mut self.changes) {
            tools.control.check()?;
            match self.entry(tools, &path, &change) {
                Ok(entry) => entries.push(entry),
                Err(error) => {
                    count_one(tools);
                    let place = match change.to {
                        Side::Right => &self.left,
                        Side::Left => &self.right,
                    };
                    errors.push(match error.path {
                        Some(_) => error,
                        None => error.at(shown(&place.join(&path))),
                    });
                    self.changes.push((path, change));
                }
            }
        }
        self.transfers.add(entries);
        errors.extend(self.transfers.run(tools)?);
        Ok(errors)
    }
}
