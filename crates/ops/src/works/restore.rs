use super::create::create_folder;
use super::{count_one, split};
use crate::paths::{failed, shown};
use crate::recycle;
use crate::transfer::{Entry, Mode, Names, Opened, Transfer};
use crate::work::{Tools, Work};
use gf_contracts::ErrorInfo;
use gf_runtime::Result;
use std::collections::{BTreeMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Puts items of the recycle bin back where they were.
pub struct Restore {
    places: Vec<PathBuf>,
    entries: Vec<Entry>,
    /// Folders in the recycle bin whose contents went to an existing folder.
    folders: Vec<Opened>,
    /// All items and where they came from.
    names: Names,
    original: fn(&Path) -> Result<PathBuf>,
}

impl Restore {
    pub fn new(ids: &[String]) -> Result<Self> {
        let places = ids.iter().map(|id| recycle::place(id));
        Ok(Self::of(places.collect::<Result<_>>()?, recycle::original))
    }

    pub(super) fn of(places: Vec<PathBuf>, original: fn(&Path) -> Result<PathBuf>) -> Self {
        Self {
            places,
            entries: vec![],
            folders: vec![],
            names: Names::new(),
            original,
        }
    }

    /// Creates folders that are gone in the meantime.
    fn prepare(tools: &Tools<'_>, folder: &Path, known: &mut HashSet<PathBuf>) -> Result<()> {
        let mut missing = vec![];
        for folder in folder.ancestors() {
            if known.contains(folder) {
                break;
            }
            match tools.disk.facts(folder) {
                Ok(_) => break,
                Err(e) if e.kind() == ErrorKind::NotFound && folder.parent().is_some() => {
                    missing.push(folder);
                }
                Err(e) => return Err(failed(&e, folder)),
            }
        }
        for folder in missing.into_iter().rev() {
            create_folder(tools, folder)?;
        }
        known.insert(folder.to_owned());
        Ok(())
    }
}

impl Work for Restore {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let mut errors = vec![];
        let mut entries = std::mem::take(&mut self.entries);
        for place in std::mem::take(&mut self.places) {
            tools.control.check()?;
            match (self.original)(&place) {
                Ok(target) => {
                    self.names.insert(place.clone(), target.clone());
                    entries.push(Entry {
                        source: place,
                        target,
                        decision: None,
                    });
                }
                Err(error) => {
                    count_one(tools);
                    errors.push(error);
                    self.places.push(place);
                }
            }
        }
        // A folder and what was deleted from it before: the folder goes first.
        let targets: HashSet<PathBuf> = entries.iter().map(|e| e.target.clone()).collect();
        let mut turns: BTreeMap<usize, Vec<Entry>> = BTreeMap::new();
        for entry in entries {
            let above = entry.target.ancestors().skip(1);
            let turn = above.filter(|above| targets.contains(*above)).count();
            turns.entry(turn).or_default().push(entry);
        }
        let mut known = HashSet::new();
        for entries in turns.into_values() {
            let mut ready = vec![];
            for entry in entries {
                let folder = entry.target.parent().unwrap_or(&entry.target);
                match Self::prepare(tools, folder, &mut known) {
                    Ok(()) => ready.push(entry),
                    Err(error) => {
                        tools.control.check()?;
                        count_one(tools);
                        errors.push(ErrorInfo {
                            path: Some(shown(&entry.target)),
                            ..error
                        });
                        self.entries.push(entry);
                    }
                }
            }
            let mut outcome = Transfer {
                names: Some(&self.names),
                ..Transfer::new(tools, Mode::Restore)
            }
            .run(ready, std::mem::take(&mut self.folders));
            self.folders = std::mem::take(&mut outcome.folders);
            // Does nothing for those that are still there.
            self.names.keys().for_each(|place| recycle::forget(place));
            let (failures, left) = split(outcome);
            errors.extend(failures);
            self.entries.extend(left);
            tools.control.check()?;
        }
        Ok(errors)
    }
}
