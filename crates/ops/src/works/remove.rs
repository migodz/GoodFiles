use super::{count_one, expect, outermost};
use crate::disk::Facts;
use crate::effects::Effect;
use crate::paths::{failed, shown};
use crate::recycle;
use crate::transfer::Phase;
use crate::work::{Tools, Work, take_chosen};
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

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        Some(Box::new(Self {
            items: take_chosen(&mut self.items, chosen),
        }))
    }
}

/// Deletes items for good, with everything inside. Goes on after a failure.
pub struct DeletePermanently {
    /// After an attempt, those of which something is left.
    items: Vec<Left>,
}

/// An item that is still to be deleted.
struct Left {
    item: PathBuf,
    /// What failed in it, or the item itself: one path for each failure of the last attempt.
    parts: Vec<PathBuf>,
    /// Only the parts are deleted, and the folders around them that are empty then. The user has
    /// not chosen what else is left in the item.
    only_parts: bool,
}

type Failures = Vec<(PathBuf, ErrorInfo)>;

impl DeletePermanently {
    pub fn new(items: Vec<PathBuf>) -> Result<Self> {
        if let Some(drive) = items.iter().find(|item| item.file_name().is_none()) {
            return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(drive)));
        }
        let left = |item| Left {
            item,
            parts: vec![],
            only_parts: false,
        };
        Ok(Self {
            items: outermost(items).into_iter().map(left).collect(),
        })
    }
}

impl Work for DeletePermanently {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let mut errors = vec![];
        let mut found = vec![];
        tools.watch.phase(Phase::Preparing);
        for mut left in std::mem::take(&mut self.items) {
            if left.only_parts {
                let mut parts = vec![];
                for part in std::mem::take(&mut left.parts) {
                    let facts = facts_inside(tools, &left.item, &part);
                    if let Some(facts) = &facts {
                        expect(tools, &part, facts, |_| 0)?;
                    } else {
                        count_one(tools);
                    }
                    parts.push((part, facts));
                }
                found.push((left, parts));
                continue;
            }
            match tools.disk.facts(&left.item) {
                Ok(facts) => {
                    expect(tools, &left.item, &facts, |_| 0)?;
                    let item = left.item.clone();
                    found.push((left, vec![(item, Some(facts))]));
                }
                Err(e) => {
                    count_one(tools);
                    errors.push(failed(&e, &left.item));
                    left.parts = vec![left.item.clone()];
                    self.items.push(left);
                }
            }
        }
        tools.watch.phase(Phase::Running);
        for (mut left, parts) in found {
            let mut failures = vec![];
            for (path, facts) in parts {
                let before = failures.len();
                if let Some(facts) = facts {
                    delete(tools, &path, &facts, &mut failures)?;
                    if failures.len() == before {
                        tools.watch.removed(&path);
                    }
                }
                if left.only_parts && failures.len() == before {
                    clear_away(tools, &left.item, &path, &mut failures);
                }
            }
            if !failures.is_empty() {
                let (parts, failed): (_, Vec<_>) = failures.into_iter().unzip();
                errors.extend(failed);
                left.parts = parts;
                self.items.push(left);
            }
        }
        Ok(errors)
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        let mut first = 0;
        let mut taken = vec![];
        let mut kept = vec![];
        for mut left in std::mem::take(&mut self.items) {
            let next = first + left.parts.len();
            let here = chosen.iter().filter(|place| (first..next).contains(place));
            let here: Vec<usize> = here.map(|place| place - first).collect();
            first = next;
            if here.is_empty() {
                kept.push(left);
            } else if here.len() == left.parts.len() {
                taken.push(left);
            } else {
                left.only_parts = true;
                taken.push(Left {
                    item: left.item.clone(),
                    parts: take_chosen(&mut left.parts, &here),
                    only_parts: true,
                });
                kept.push(left);
            }
        }
        self.items = kept;
        Some(Box::new(Self { items: taken }))
    }
}

/// Facts of something in an item. `None` when it is gone, also when a link has taken the place of
/// a folder around it, which leads elsewhere.
fn facts_inside(tools: &Tools<'_>, item: &Path, part: &Path) -> Option<Facts> {
    let around = part.ancestors().skip(1);
    for folder in around.take_while(|folder| folder.starts_with(item)) {
        if !tools.disk.facts(folder).ok()?.is_folder() {
            return None;
        }
    }
    tools.disk.facts(part).ok()
}

/// Deletes the folders around a part of an item that is gone, as far as they are empty.
fn clear_away(tools: &Tools<'_>, item: &Path, part: &Path, failures: &mut Failures) {
    let around = part.ancestors().skip(1);
    for folder in around.take_while(|folder| folder.starts_with(item)) {
        let Some(facts) = facts_inside(tools, item, folder).filter(Facts::is_folder) else {
            continue;
        };
        match tools.disk.remove_folder_judged(folder, &facts) {
            Ok(()) => tools.watch.removed(folder),
            Err(error) => {
                let empty = tools.disk.list(folder).is_ok_and(|list| list.is_empty());
                let told = failures.iter().any(|(path, _)| path == folder);
                if empty && !told {
                    count_one(tools);
                    failures.push((folder.to_owned(), error));
                }
                return;
            }
        }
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
fn delete(tools: &Tools<'_>, item: &Path, facts: &Facts, errors: &mut Failures) -> Result<()> {
    tools.recorder.erasing();
    if !facts.is_folder() {
        return match delete_file(tools, item, facts) {
            Err(error) if error.code != ErrorCode::Cancelled => {
                errors.push((item.to_owned(), error));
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
    errors: &mut Failures,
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
                errors.push((folder.path.clone(), error));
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
                        errors.push((path, error));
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
                    errors.push((folder.path.clone(), error));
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

impl Purge {
    fn take(&mut self, chosen: &[usize]) -> Self {
        Self {
            items: take_chosen(&mut self.items, chosen),
        }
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
            tools.recorder.erasing();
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

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        Some(Box::new(self.take(chosen)))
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

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        Some(Box::new(Self {
            found: vec![],
            items: Some(self.items.as_mut()?.take(chosen)),
        }))
    }
}
