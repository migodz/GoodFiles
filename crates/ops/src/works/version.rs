use super::careful::Careful;
use super::count_one;
use super::restore::prepare;
use super::transfers::Transfers;
use crate::disk::{Facts, ItemKind};
use crate::names::key;
use crate::paths::{failed, shown};
use crate::recycle;
use crate::transfer::{Entry, Mode, Phase};
use crate::work::{Tools, Work, take_chosen};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Copies an earlier state of an item over the present one, which goes to the recycle bin.
/// Conflicts are meant to be decided with `Replace`.
pub struct RestoreVersion {
    /// Items that are still to be compared, each with its target.
    pairs: Vec<(PathBuf, PathBuf)>,
    copy: Transfers,
    /// Whether the recycle bin takes a file of this size.
    accepts: fn(&Path, u64) -> bool,
}

/// What to do about one item.
#[derive(Default)]
struct Compared {
    entries: Vec<Entry>,
    /// Those that cannot be replaced. Nothing else is held up by them.
    refused: Vec<(ErrorInfo, Entry)>,
}

impl RestoreVersion {
    pub fn new(version: PathBuf, target: PathBuf) -> Result<Self> {
        if let Some(drive) = [&version, &target].iter().find(|p| p.file_name().is_none()) {
            return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(drive)));
        }
        Ok(Self {
            pairs: vec![(version, target)],
            copy: Transfers::of(Mode::Copy, vec![], false),
            accepts: recycle::accepts,
        })
    }

    #[cfg(test)]
    pub(super) fn accepting(self, accepts: fn(&Path, u64) -> bool) -> Self {
        Self { accepts, ..self }
    }

    fn prepare(&self, tools: &Tools<'_>, version: &Path, target: &Path) -> Result<Compared> {
        let compared = self.compare(tools, version, target)?;
        if !compared.entries.is_empty() {
            let folder = target.parent().unwrap_or(target);
            prepare(tools, folder, &mut HashSet::new())?;
        }
        Ok(compared)
    }

    /// Finds out what to copy, before anything is changed. Files inside folders that are the
    /// same are left alone.
    fn compare(&self, tools: &Tools<'_>, version: &Path, target: &Path) -> Result<Compared> {
        let Tools { disk, control, .. } = *tools;
        let facts = disk.facts(version).map_err(|e| failed(&e, version))?;
        let there = match disk.facts(target) {
            Ok(there) => Some(there),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(failed(&e, target)),
        };
        let mut compared = Compared::default();
        let mut pairs = vec![(version.to_owned(), target.to_owned(), facts, there)];
        while let Some((source, target, facts, there)) = pairs.pop() {
            let problem = match &there {
                Some(there) if facts.is_folder() && there.is_folder() => {
                    control.check()?;
                    let there = disk.list_judged(&target, there)?.into_iter();
                    let there: HashMap<_, _> =
                        there.map(|(name, facts)| (key(&name), facts)).collect();
                    for (name, facts) in disk.list_judged(&source, &facts)? {
                        let there = there.get(&key(&name)).copied();
                        if !there.is_some_and(|there| is_same(&facts, &there)) {
                            pairs.push((source.join(&name), target.join(&name), facts, there));
                        }
                    }
                    continue;
                }
                Some(there) if like_folder(&facts) != like_folder(there) => {
                    Some(ErrorCode::AlreadyExists)
                }
                Some(there) if !(self.accepts)(&target, there.size) => {
                    Some(ErrorCode::NoRecycleBin)
                }
                _ => None,
            };
            let error = problem.map(|code| ErrorInfo::new(code).at(shown(&target)));
            let entry = entry(source, target);
            match error {
                Some(error) => compared.refused.push((error, entry)),
                None => compared.entries.push(entry),
            }
        }
        Ok(compared)
    }
}

fn like_folder(facts: &Facts) -> bool {
    facts.is_folder() || facts.kind == ItemKind::Link { folder: true }
}

fn entry(source: PathBuf, target: PathBuf) -> Entry {
    Entry {
        source,
        target,
        decision: None,
    }
}

fn is_same(version: &Facts, present: &Facts) -> bool {
    let files = [version.kind, present.kind] == [ItemKind::File; 2];
    files && (version.size, version.modified) == (present.size, present.modified)
}

impl Work for RestoreVersion {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let mut errors = vec![];
        tools.watch.phase(Phase::Preparing);
        for (version, target) in std::mem::take(&mut self.pairs) {
            match self.prepare(tools, &version, &target) {
                Ok(compared) => {
                    self.copy.add(compared.entries);
                    for (error, entry) in compared.refused {
                        count_one(tools);
                        errors.push(error);
                        // The next attempt looks at it again.
                        self.pairs.push((entry.source, entry.target));
                    }
                }
                Err(error) => {
                    tools.control.check()?;
                    count_one(tools);
                    errors.push(error);
                    self.pairs.push((version, target));
                }
            }
        }
        if self.copy.left().is_empty() {
            return Ok(errors);
        }
        let disk = Careful::losing_nothing(tools.disk);
        let mut failures = self.copy.run(&Tools {
            disk: &disk,
            ..*tools
        })?;
        for (error, entry) in failures.iter_mut().zip(self.copy.left()) {
            if disk.has_kept(&entry.target) {
                *error = ErrorInfo::new(ErrorCode::NoRecycleBin).at(shown(&entry.target));
            }
        }
        errors.extend(failures);
        Ok(errors)
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        // The errors about pairs come first.
        let first = self.pairs.len();
        let (pairs, entries): (Vec<usize>, Vec<usize>) =
            chosen.iter().partition(|chosen| **chosen < first);
        let entries: Vec<usize> = entries.iter().map(|chosen| chosen - first).collect();
        Some(Box::new(Self {
            pairs: take_chosen(&mut self.pairs, &pairs),
            copy: self.copy.take(&entries),
            accepts: self.accepts,
        }))
    }
}
