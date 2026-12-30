//! The operations, each as something that runs, and runs again for what failed. All paths are
//! exact, see [`crate::paths`].

mod archives;
mod attributes;
mod careful;
mod checksum;
mod compare;
mod create;
mod remove;
mod restore;
#[cfg(test)]
mod tests;
mod transfers;
mod version;

pub use archives::{Compress, Extract};
pub use attributes::SetAttributes;
pub use checksum::Checksum;
pub use compare::{Compare, Synchronise};
pub use create::{CreateFile, CreateFolder, CreateFromClipboard, CreateShortcut};
pub use remove::{DeletePermanently, EmptyRecycleBin, Purge, Recycle};
pub use restore::Restore;
pub use transfers::Transfers;
pub use version::RestoreVersion;

use crate::disk::{Disk, Facts, ItemKind};
use crate::paths::{exact, failed, shown};
use crate::transfer::{Conflicts, Decision, Entry, Mode, Names, Outcome, Transfer};
use crate::work::Tools;
use careful::Careful;
use gf_contracts::ops::Resolution;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Changes that are recorded together. Each group waits for the drive twice.
const GROUP: usize = 512;

/// Calls `each` for an item and everything below it, folders before their contents. Links are
/// not followed, and neither is one that takes the place of a folder meanwhile. An error from `each` ends the walk; folders that cannot be read are returned.
fn walk(
    tools: &Tools<'_>,
    path: &Path,
    facts: &Facts,
    each: &mut dyn FnMut(&Path, &Facts) -> Result<()>,
) -> Result<Vec<(PathBuf, ErrorInfo)>> {
    let mut errors = vec![];
    let mut folders = vec![];
    each(path, facts)?;
    if facts.is_folder() {
        folders.push((path.to_owned(), *facts));
    }
    while let Some((folder, facts)) = folders.pop() {
        tools.control.check()?;
        let entries = match tools.disk.list_judged(&folder, &facts) {
            Ok(entries) => entries,
            Err(error) => {
                errors.push((folder, error));
                continue;
            }
        };
        for (name, facts) in entries {
            let path = folder.join(name);
            each(&path, &facts)?;
            if facts.is_folder() {
                folders.push((path, facts));
            }
        }
    }
    Ok(errors)
}

/// Adds an item and what is below it to the work that is known. What cannot be read is
/// reported when its turn comes.
fn expect(tools: &Tools<'_>, path: &Path, facts: &Facts, weigh: fn(&Facts) -> i64) -> Result<()> {
    let (mut items, mut bytes) = (0, 0);
    walk(tools, path, facts, &mut |_, facts| {
        items += 1;
        bytes += weigh(facts);
        Ok(())
    })?;
    tools.watch.total(items, bytes);
    Ok(())
}

fn size(facts: &Facts) -> i64 {
    if facts.kind == ItemKind::File {
        facts.size as i64
    } else {
        0
    }
}

/// Counts an item that was not expected, as done.
fn count_one(tools: &Tools<'_>) {
    tools.watch.total(1, 0);
    tools.control.finished_item();
}

/// Leaves out items that are inside others of the list, and repetitions.
fn outermost(items: Vec<PathBuf>) -> Vec<PathBuf> {
    let all: HashSet<PathBuf> = items.iter().cloned().collect();
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter(|item| !item.ancestors().skip(1).any(|above| all.contains(above)))
        .filter(|item| seen.insert(item.clone()))
        .collect()
}

/// Deletes an item of our own with everything inside, as far as that is possible. Returns
/// whether nothing is left.
fn discard(disk: &dyn Disk, path: &Path, facts: &Facts) -> bool {
    if !facts.is_folder() {
        return disk.remove_file(path, facts).is_ok();
    }
    for (name, facts) in disk.list_judged(path, facts).unwrap_or_default() {
        discard(disk, &path.join(name), &facts);
    }
    disk.remove_folder_judged(path, facts).is_ok()
}

/// A folder in which new items wait until they are complete. Deleted in the end with what was
/// not placed, by the recovery if the application ends before.
struct Staging<'a> {
    tools: &'a Tools<'a>,
    path: PathBuf,
    /// Not in the folder that gets the new items, and so with other permissions.
    apart: bool,
}

impl<'a> Staging<'a> {
    /// Creates it in the folder that gets the new items, or among the temporary files of the
    /// user: with administrator rights for this operation, `tools` can write where this
    /// process cannot.
    fn new(tools: &'a Tools<'a>, folder: &Path) -> Result<Self> {
        let staging = Self::create(tools, folder)?;
        let probe = staging.path.join("probe");
        match std::fs::File::create_new(&probe) {
            Ok(file) => {
                drop(file);
                std::fs::remove_file(&probe).map_err(|e| failed(&e, folder))?;
                Ok(staging)
            }
            Err(e) if e.kind() == ErrorKind::PermissionDenied => {
                drop(staging);
                Self::apart(tools)
            }
            Err(e) => Err(failed(&e, folder)),
        }
    }

    /// Creates it among the temporary files of the user.
    fn apart(tools: &'a Tools<'a>) -> Result<Self> {
        let mut staging = Self::create(tools, &exact(&std::env::temp_dir())?)?;
        staging.apart = true;
        Ok(staging)
    }

    fn create(tools: &'a Tools<'a>, folder: &Path) -> Result<Self> {
        const HIDDEN: u32 = 2;
        tools.recorder.staging(folder)?;
        let mut number = 0;
        loop {
            let path = folder.join(format!("{}new{number}", tools.recorder.prefix()));
            match tools.disk.create_folder(&path, None) {
                Ok(()) => {
                    // Only spares the user a strange name.
                    let _ = tools.disk.set_attributes(&path, HIDDEN);
                    return Ok(Self {
                        tools,
                        path,
                        apart: false,
                    });
                }
                // Left behind by an earlier step of this operation.
                Err(e) if e.kind() == ErrorKind::AlreadyExists && number < 1000 => number += 1,
                Err(e) => return Err(failed(&e, folder)),
            }
        }
    }

    /// Gives prepared items, which must be flushed, their places. Their permissions are those
    /// that the folder there gives to new items.
    fn place(&self, tools: &Tools<'_>, entries: Vec<Entry>, names: &Names) -> Outcome {
        let copying = Careful::copying_from(tools.disk, &self.path);
        let copying = Tools {
            disk: &copying,
            ..*tools
        };
        let tools = if self.apart { &copying } else { tools };
        Transfer {
            names: Some(names),
            ..Transfer::new(tools, Mode::Place)
        }
        .run(entries, vec![])
    }

    /// Places one item under a name that must be free.
    fn place_new(&self, source: PathBuf, target: &Path) -> Result<()> {
        self.place_as(&source, target, None)
    }

    /// Places one item. Fails with `alreadyExists` when something else has the name than the
    /// item that `decision` is about; then the new one is still here.
    fn place_as(&self, source: &Path, target: &Path, decision: Option<Decision>) -> Result<()> {
        let conflicts = Conflicts::new(Some(Resolution::Skip));
        let tools = Tools {
            conflicts: &conflicts,
            ..*self.tools
        };
        let names = Names::from([(source.to_owned(), target.to_owned())]);
        let entry = Entry {
            source: source.to_owned(),
            target: target.to_owned(),
            decision,
        };
        let outcome = self.place(&tools, vec![entry], &names);
        self.tools.control.check()?;
        if let Some(failure) = outcome.failures.into_iter().next() {
            return Err(failure.error);
        }
        if self.tools.disk.facts(source).is_ok() {
            return Err(ErrorInfo::new(ErrorCode::AlreadyExists).at(shown(target)));
        }
        Ok(())
    }

    /// Makes everything in here durable.
    fn flush(&self) -> Result<()> {
        let Tools { disk, control, .. } = *self.tools;
        let facts = disk.facts(&self.path).map_err(|e| failed(&e, &self.path))?;
        let mut files = vec![];
        let flush = |files: &mut Vec<PathBuf>| {
            let paths: Vec<&Path> = files.iter().map(|file| &**file).collect();
            let result = disk.flush(&paths).map_err(|e| failed(&e, &self.path));
            files.clear();
            result
        };
        let errors = walk(self.tools, &self.path, &facts, &mut |path, facts| {
            control.check()?;
            if !facts.is_folder() {
                files.push(path.to_owned());
            }
            if files.len() < GROUP {
                return Ok(());
            }
            flush(&mut files)
        })?;
        if let Some((_, error)) = errors.into_iter().next() {
            return Err(error);
        }
        if files.is_empty() {
            return Ok(());
        }
        flush(&mut files)
    }
}

impl Drop for Staging<'_> {
    fn drop(&mut self) {
        // Virus scanners like to hold new files open for a moment.
        for wait in [20, 100, 0] {
            match self.tools.disk.facts(&self.path) {
                Ok(facts) if discard(self.tools.disk, &self.path, &facts) => return,
                Err(e) if e.kind() == ErrorKind::NotFound => return,
                _ => std::thread::sleep(Duration::from_millis(wait)),
            }
        }
    }
}

/// Splits what happened into the errors and the entries to try again.
fn split(outcome: Outcome) -> (Vec<ErrorInfo>, Vec<Entry>) {
    let failures = outcome.failures.into_iter();
    failures.map(|f| (f.error, f.entry)).unzip()
}
