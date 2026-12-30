use super::{count_one, expect, outermost};
use crate::disk::Facts;
use crate::effects::Effect;
use crate::paths::{failed, shown};
use crate::recycle;
use crate::transfer::Phase;
use crate::work::{Tools, Work};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::io::ErrorKind;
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
    folders: Vec<PathBuf>,
    /// What was deleted in it. Only matters when the folder itself stays.
    gone: Vec<PathBuf>,
    stays: bool,
}

fn delete(
    tools: &Tools<'_>,
    item: &Path,
    facts: &Facts,
    errors: &mut Vec<ErrorInfo>,
) -> Result<()> {
    let Tools { disk, control, .. } = *tools;
    let file = |path: &Path, facts: &Facts| -> Result<()> {
        control.check()?;
        tools.watch.current(path);
        let deleted = match disk.remove_file(path, facts) {
            // A folder can list an old size and date of a file.
            Err(error) if error.code == ErrorCode::Changed => {
                let now = disk.facts(path).map_err(|e| failed(&e, path))?;
                disk.remove_file(path, &now)
            }
            result => result,
        };
        control.finished_item();
        match deleted {
            Err(error) if error.code == ErrorCode::NotFound => Ok(()),
            result => result,
        }
    };
    if !facts.is_folder() {
        return match file(item, facts) {
            Err(error) if error.code != ErrorCode::Cancelled => {
                errors.push(error);
                Ok(())
            }
            result => result,
        };
    }
    // Not recursive, because folders can be nested thousands deep.
    let mut open: Vec<Open> = vec![];
    let mut next = Some(item.to_owned());
    loop {
        if let Some(path) = next.take() {
            control.check()?;
            let mut folder = Open {
                path,
                folders: vec![],
                gone: vec![],
                stays: false,
            };
            match disk.list(&folder.path) {
                Ok(entries) => {
                    for (name, facts) in entries {
                        let path = folder.path.join(name);
                        if facts.is_folder() {
                            folder.folders.push(path);
                            continue;
                        }
                        match file(&path, &facts) {
                            Ok(()) => folder.gone.push(path),
                            Err(error) if error.code == ErrorCode::Cancelled => {
                                folder.gone.iter().for_each(|p| tools.watch.removed(p));
                                return Err(error);
                            }
                            Err(error) => {
                                errors.push(error);
                                folder.stays = true;
                            }
                        }
                    }
                }
                Err(e) => {
                    errors.push(failed(&e, &folder.path));
                    folder.stays = true;
                }
            }
            open.push(folder);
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
            match disk.remove_folder(&folder.path) {
                Err(e) if e.kind() != ErrorKind::NotFound => {
                    errors.push(failed(&e, &folder.path));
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
    places: Vec<PathBuf>,
}

impl Purge {
    pub fn new(ids: &[String]) -> Result<Self> {
        if ids.is_empty() {
            return Err(ErrorCode::InvalidRequest.into());
        }
        let places = ids.iter().map(|id| recycle::place(id));
        Ok(Self {
            places: places.collect::<Result<_>>()?,
        })
    }
}

impl Work for Purge {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let places = std::mem::take(&mut self.places);
        let (errors, left) = purge(tools, places)?;
        self.places = left;
        Ok(errors)
    }
}

fn purge(tools: &Tools<'_>, places: Vec<PathBuf>) -> Result<(Vec<ErrorInfo>, Vec<PathBuf>)> {
    tools.watch.total(places.len() as i64, 0);
    tools.watch.phase(Phase::Running);
    let mut errors = vec![];
    let mut left = vec![];
    for place in places {
        tools.control.check()?;
        // Its place in the recycle bin says nothing to the user.
        let known = recycle::original(&place).unwrap_or_else(|_| place.clone());
        tools.watch.current(&known);
        match recycle::purge(&place, &mut || tools.control.check()) {
            Ok(()) => {}
            Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
            Err(error) => {
                errors.push(ErrorInfo {
                    path: Some(shown(&known)),
                    ..error
                });
                left.push(place);
            }
        }
        tools.control.finished_item();
    }
    Ok((errors, left))
}

/// Deletes everything in the recycle bin for good.
pub struct EmptyRecycleBin;

impl Work for EmptyRecycleBin {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        // Windows does it in one step that shows no progress and cannot be cancelled, so it only
        // gets the rest: items of unknown kinds, and the icon on the desktop.
        let items = recycle::list(&|| tools.control.check())?;
        let (mut errors, left) = purge(tools, items.into_iter().map(|i| i.place).collect())?;
        match recycle::empty() {
            Ok(()) => {
                let mut left = left.iter();
                errors.retain(|_| {
                    let place = left.next();
                    place.is_none_or(|place| tools.disk.facts(place).is_ok())
                });
            }
            Err(error) if errors.is_empty() => errors.push(error),
            Err(_) => {}
        }
        Ok(errors)
    }
}
