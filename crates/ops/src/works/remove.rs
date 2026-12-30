use super::{count_one, expect, outermost};
use crate::disk::Facts;
use crate::effects::Effect;
use crate::paths::{failed, shown};
use crate::recycle;
use crate::transfer::Phase;
use crate::work::{Tools, Work};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::path::{Path, PathBuf};

/// Moves items to the recycle bin.
pub struct Recycle {
    items: Vec<PathBuf>,
}

/// Recycling takes long enough that larger groups would save nothing.
const RECYCLED: usize = 64;

impl Recycle {
    pub fn new(items: Vec<PathBuf>) -> Self {
        Self {
            items: outermost(items),
        }
    }
}

impl Work for Recycle {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let items = std::mem::take(&mut self.items);
        tools.watch.total(items.len() as i64, 0);
        tools.watch.phase(Phase::Running);
        let effect = |path: &PathBuf, bin| Effect::Recycled {
            path: path.clone(),
            bin,
        };
        let mut errors = vec![];
        for group in items.chunks(RECYCLED) {
            tools.control.check()?;
            let changes: Vec<_> = group
                .iter()
                .map(|path| (effect(path, PathBuf::new()), None))
                .collect();
            let ids = tools.recorder.announce(&changes)?;
            let mut settled = vec![];
            for (path, id) in group.iter().zip(ids) {
                tools.watch.current(path);
                let recycled = tools
                    .control
                    .check()
                    .and_then(|()| tools.disk.recycle(path));
                match recycled {
                    Ok(bin) => {
                        settled.push((id, Some(effect(path, bin))));
                        tools.watch.removed(path);
                    }
                    Err(error) => {
                        settled.push((id, None));
                        if error.code == ErrorCode::Cancelled {
                            continue;
                        }
                        errors.push(error.at(shown(path)));
                        self.items.push(path.clone());
                    }
                }
                tools.control.finished_item();
            }
            // The items are where they are; the recovery completes a record that failed.
            let _ = tools.recorder.settle(&settled);
        }
        tools.control.check()?;
        Ok(errors)
    }
}

/// Deletes items for good, with everything inside. Goes on after a failure.
pub struct DeletePermanently {
    /// After an attempt, those of which something is left.
    items: Vec<PathBuf>,
}

impl DeletePermanently {
    pub fn new(items: Vec<PathBuf>) -> Result<Self> {
        if let Some(drive) = items.iter().find(|item| item.file_name().is_none()) {
            return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(drive)));
        }
        Ok(Self {
            items: outermost(items),
        })
    }
}

impl Work for DeletePermanently {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let mut errors = vec![];
        let mut found = vec![];
        tools.watch.phase(Phase::Preparing);
        for item in std::mem::take(&mut self.items) {
            match tools.disk.facts(&item) {
                Ok(facts) => {
                    expect(tools, &item, &facts, |_| 0)?;
                    found.push((item, facts));
                }
                Err(e) => {
                    count_one(tools);
                    errors.push(failed(&e, &item));
                    self.items.push(item);
                }
            }
        }
        tools.watch.phase(Phase::Running);
        for (item, facts) in found {
            let before = errors.len();
            delete(tools, &item, &facts, &mut errors)?;
            if errors.len() > before {
                self.items.push(item);
            } else {
                tools.watch.removed(&item);
            }
        }
        Ok(errors)
    }
}

/// A folder whose contents are being deleted.
struct Open {
    path: PathBuf,
    facts: Facts,
    folders: Vec<(PathBuf, Facts)>,
    /// What was deleted in it. Only matters when the folder itself stays.
    gone: Vec<PathBuf>,
    stays: bool,
}

/// Never leaves the item: whatever takes the place of a folder or file meanwhile is another
/// item, and stays.
fn delete(
    tools: &Tools<'_>,
    item: &Path,
    facts: &Facts,
    errors: &mut Vec<ErrorInfo>,
) -> Result<()> {
    if !facts.is_folder() {
        return match delete_file(tools, item, facts) {
            Err(error) if error.code != ErrorCode::Cancelled => {
                errors.push(error);
                Ok(())
            }
            result => result,
        };
    }
    let mut open = vec![];
    let result = delete_folder(tools, item, facts, &mut open, errors);
    // Not empty when the work was cancelled.
    let gone = open.iter().flat_map(|folder| &folder.gone);
    gone.for_each(|path| tools.watch.removed(path));
    result
}

fn delete_file(tools: &Tools<'_>, path: &Path, facts: &Facts) -> Result<()> {
    let Tools { disk, control, .. } = *tools;
    control.check()?;
    tools.watch.current(path);
    let deleted = match disk.remove_file(path, facts) {
        // A folder can list an old size and date of a file.
        Err(error) if error.code == ErrorCode::Changed => {
            let now = disk.facts(path).map_err(|e| failed(&e, path));
            now.and_then(|now| {
                now.must_be(facts, path)?;
                disk.remove_file(path, &now)
            })
        }
        result => result,
    };
    control.finished_item();
    match deleted {
        Err(error) if error.code == ErrorCode::NotFound => Ok(()),
        result => result,
    }
}

/// `open` has the folders that are not complete when the work is cancelled. They lie in each
/// other, sometimes thousands deep, so this does not call itself.
fn delete_folder(
    tools: &Tools<'_>,
    item: &Path,
    facts: &Facts,
    open: &mut Vec<Open>,
    errors: &mut Vec<ErrorInfo>,
) -> Result<()> {
    let Tools { disk, control, .. } = *tools;
    let mut next = Some((item.to_owned(), *facts));
    loop {
        if let Some((path, facts)) = next.take() {
            control.check()?;
            let listed = disk.list_judged(&path, &facts);
            open.push(Open {
                path,
                facts,
                folders: vec![],
                gone: vec![],
                stays: false,
            });
            let Some(folder) = open.last_mut() else {
                return Ok(());
            };
            let entries = listed.unwrap_or_else(|error| {
                errors.push(error);
                folder.stays = true;
                vec![]
            });
            for (name, facts) in entries {
                let path = folder.path.join(name);
                if facts.is_folder() {
                    folder.folders.push((path, facts));
                    continue;
                }
                match delete_file(tools, &path, &facts) {
                    Ok(()) => folder.gone.push(path),
                    Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
                    Err(error) => {
                        errors.push(error);
                        folder.stays = true;
                    }
                }
            }
        }
        let Some(folder) = open.last_mut() else {
            return Ok(());
        };
        next = folder.folders.pop();
        if next.is_some() {
            continue;
        }
        let Some(folder) = open.pop() else {
            return Ok(());
        };
        let mut stays = folder.stays;
        if !stays {
            match disk.remove_folder_judged(&folder.path, &folder.facts) {
                Err(error) if error.code != ErrorCode::NotFound => {
                    errors.push(error);
                    stays = true;
                }
                _ => {}
            }
        }
        control.finished_item();
        if stays {
            folder.gone.iter().for_each(|p| tools.watch.removed(p));
        }
        if let Some(above) = open.last_mut() {
            above.stays |= stays;
            if !stays {
                above.gone.push(folder.path);
            }
        }
    }
}

/// Deletes items of the recycle bin for good.
pub struct Purge {
    /// Those that are left, each with the path by which the user knows it as soon as that was
    /// read.
    items: Vec<(PathBuf, Option<PathBuf>)>,
}

impl Purge {
    pub fn new(ids: &[String]) -> Result<Self> {
        if ids.is_empty() {
            return Err(ErrorCode::InvalidRequest.into());
        }
        let item = |id: &String| Ok((recycle::place(id)?, None));
        Ok(Self {
            items: ids.iter().map(item).collect::<Result<_>>()?,
        })
    }
}

impl Work for Purge {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        tools.watch.total(self.items.len() as i64, 0);
        tools.watch.phase(Phase::Running);
        let mut errors = vec![];
        for (place, known) in std::mem::take(&mut self.items) {
            tools.control.check()?;
            let known = known
                .or_else(|| Some(recycle::original(&place).ok()?.0))
                .unwrap_or_else(|| place.clone());
            tools.watch.current(&known);
            match recycle::delete(tools.disk, &place, &mut || tools.control.check()) {
                Ok(()) => {}
                Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
                Err(error) => {
                    // Its place in the recycle bin says nothing to the user.
                    errors.push(ErrorInfo {
                        path: Some(shown(&known)),
                        ..error
                    });
                    self.items.push((place, Some(known)));
                }
            }
            tools.control.finished_item();
        }
        Ok(errors)
    }
}

/// Deletes everything for good that is in the recycle bins of some drives when this is made.
///
/// Windows could do that in one step, but it would also delete what somebody else recycles
/// meanwhile, and could not be stopped. What is in the folders of the bin without being one of
/// its items stays: nobody has seen it in the list.
pub struct EmptyRecycleBin {
    found: Vec<recycle::Record>,
    /// Since the first attempt.
    items: Option<Purge>,
}

impl EmptyRecycleBin {
    pub fn new(roots: &[PathBuf]) -> Result<Self> {
        Ok(Self {
            found: recycle::listed(roots)?,
            items: None,
        })
    }
}

impl Work for EmptyRecycleBin {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let items = match &mut self.items {
            Some(items) => items,
            empty => {
                tools.watch.phase(Phase::Preparing);
                let found = recycle::read_listed(&self.found, &|| tools.control.check())?;
                let items = found
                    .into_iter()
                    .map(|item| (item.place, Some(item.original)));
                empty.insert(Purge {
                    items: items.collect(),
                })
            }
        };
        let result = items.run(tools);
        recycle::refresh();
        result
    }
}
