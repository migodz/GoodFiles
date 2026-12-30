use super::careful::Careful;
use super::count_one;
use super::restore::prepare;
use super::transfers::Transfers;
use crate::disk::{Facts, ItemKind};
use crate::paths::{failed, shown};
use crate::recycle;
use crate::transfer::{Entry, Mode, Phase};
use crate::work::{Tools, Work};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Copies an earlier state of an item over the present one, which goes to the recycle bin.
/// Conflicts are meant to be decided with `Replace`, which unites folders.
pub struct RestoreVersion {
    version: PathBuf,
    target: PathBuf,
    /// After the first attempt.
    copy: Option<Transfers>,
}

impl RestoreVersion {
    pub fn new(version: PathBuf, target: PathBuf) -> Result<Self> {
        if let Some(drive) = [&version, &target].iter().find(|p| p.file_name().is_none()) {
            return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(drive)));
        }
        Ok(Self {
            version,
            target,
            copy: None,
        })
    }

    fn prepare(&self, tools: &Tools<'_>) -> Result<Transfers> {
        tools.watch.phase(Phase::Preparing);
        let entries = self.compare(tools)?;
        let folder = self.target.parent().unwrap_or(&self.target);
        prepare(tools, folder, &mut HashSet::new())?;
        Ok(Transfers::of(Mode::Copy, entries, false))
    }

    /// Finds out what to copy. Files inside folders that are the same are left alone. Fails
    /// before anything is changed when the recycle bin cannot take what would be replaced.
    fn compare(&self, tools: &Tools<'_>) -> Result<Vec<Entry>> {
        let Tools { disk, control, .. } = *tools;
        let version = disk
            .facts(&self.version)
            .map_err(|e| failed(&e, &self.version))?;
        let mut entries = vec![];
        let mut folders = vec![(self.version.clone(), self.target.clone(), version)];
        let replace = |path: &Path, facts: &Facts| {
            if recycle::accepts(path, facts.size) {
                return Ok(());
            }
            Err(ErrorInfo::new(ErrorCode::NoRecycleBin).at(shown(path)))
        };
        while let Some((source, target, facts)) = folders.pop() {
            control.check()?;
            let present = match disk.facts(&target) {
                Ok(present) => Some(present),
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                Err(e) => return Err(failed(&e, &target)),
            };
            let Some(present) = present.filter(|there| facts.is_folder() && there.is_folder())
            else {
                if let Some(present) = present.filter(|_| !facts.is_folder()) {
                    replace(&target, &present)?;
                }
                entries.push(entry(source, target));
                continue;
            };
            let there = disk.list_judged(&target, &present)?;
            let there: HashMap<_, _> = there
                .into_iter()
                .map(|(name, facts)| (crate::names::key(&name), facts))
                .collect();
            for (name, facts) in disk.list_judged(&source, &facts)? {
                let (source, target) = (source.join(&name), target.join(&name));
                match there.get(&crate::names::key(&name)) {
                    Some(present) if facts.is_folder() && present.is_folder() => {
                        folders.push((source, target, facts));
                    }
                    Some(present) if is_same(&facts, present) => {}
                    Some(present) if !facts.is_folder() && !present.is_folder() => {
                        replace(&target, present)?;
                        entries.push(entry(source, target));
                    }
                    _ => entries.push(entry(source, target)),
                }
            }
        }
        Ok(entries)
    }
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
        let copy = match &mut self.copy {
            Some(copy) => copy,
            None => match self.prepare(tools) {
                Ok(copy) => self.copy.insert(copy),
                // The next attempt begins here again.
                Err(error) => {
                    tools.control.check()?;
                    count_one(tools);
                    return Ok(vec![error]);
                }
            },
        };
        let disk = Careful::losing_nothing(tools.disk);
        let mut errors = copy.run(&Tools {
            disk: &disk,
            ..*tools
        })?;
        for (error, entry) in errors.iter_mut().zip(copy.left()) {
            if disk.has_kept(&entry.target) {
                *error = ErrorInfo::new(ErrorCode::NoRecycleBin).at(shown(&entry.target));
            }
        }
        Ok(errors)
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        Some(Box::new(Self {
            copy: Some(self.copy.as_mut()?.take(chosen)),
            version: self.version.clone(),
            target: self.target.clone(),
        }))
    }
}
