use super::{count_one, expect, outermost};
use crate::disk::Facts;
use crate::effects::Effect;
use crate::paths::{failed, shown};
use crate::recycle;
use crate::transfer::Phase;
use crate::work::{Tools, Work, take_chosen};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
        for (number, group) in items.chunks(RECYCLED).enumerate() {
            tools.control.check()?;
            let changes: Vec<_> = group
                .iter()
                .map(|path| (effect(path, PathBuf::new()), None))
                .collect();
            let ids = tools.recorder.announce(&changes).inspect_err(|_| {
                // Nothing happened to the rest.
                self.items.extend_from_slice(&items[number * RECYCLED..]);
            })?;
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
///
/// Another attempt only deletes what has failed, and the folders around it that are empty then:
/// whatever came into these since, or took the place of something, the user has never chosen.
pub struct DeletePermanently {
    /// After an attempt, those of which something is left.
    items: Vec<Left>,
}

/// An item that is still to be deleted.
struct Left {
    item: PathBuf,
    /// The item itself, or what failed in it: one for each failure of the last attempt.
    parts: Vec<Part>,
    /// The folders around the parts, as far as they belong to the item.
    around: Arc<Folders>,
}

type Folders = HashMap<PathBuf, Facts>;

struct Part {
    path: PathBuf,
    /// What was to be deleted. `None` as long as the item itself was never found.
    facts: Option<Facts>,
    /// A folder of which everything is deleted but the folder itself.
    emptied: bool,
}

/// What came of an item, or of a part of it.
#[derive(Default)]
struct Came {
    failures: Vec<(Part, ErrorInfo)>,
    /// Folders that stay because of what is in them.
    stay: Folders,
    /// What was deleted, in any order.
    gone: Vec<PathBuf>,
    /// Something was not found any more. On a drive that is gone nothing is.
    missed: bool,
}

impl Came {
    fn fail(&mut self, path: PathBuf, facts: Facts, emptied: bool, error: ErrorInfo) {
        let part = Part {
            path,
            facts: Some(facts),
            emptied,
        };
        self.failures.push((part, error));
    }
}

impl DeletePermanently {
    pub fn new(items: Vec<PathBuf>) -> Result<Self> {
        if let Some(drive) = items.iter().find(|item| item.file_name().is_none()) {
            return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(drive)));
        }
        let left = |item: PathBuf| Left {
            parts: vec![Part {
                path: item.clone(),
                facts: None,
                emptied: false,
            }],
            around: Arc::default(),
            item,
        };
        Ok(Self {
            items: outermost(items).into_iter().map(left).collect(),
        })
    }

    /// Notes what failed of an item for the next attempt.
    fn keep(&mut self, mut left: Left, came: Came) -> Vec<ErrorInfo> {
        let (parts, errors): (Vec<_>, _) = came.failures.into_iter().unzip();
        if !parts.is_empty() {
            left.parts = parts;
            Arc::make_mut(&mut left.around).extend(came.stay);
            self.items.push(left);
        }
        errors
    }
}

impl Work for DeletePermanently {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let mut errors = vec![];
        let mut found = vec![];
        tools.watch.phase(Phase::Preparing);
        for mut left in std::mem::take(&mut self.items) {
            let mut parts = vec![];
            let mut came = Came::default();
            for part in std::mem::take(&mut left.parts) {
                match left.find(tools, &part) {
                    Ok(Some(facts)) => {
                        if part.emptied {
                            tools.watch.total(1, 0);
                        } else {
                            expect(tools, &part.path, &facts, |_| 0)?;
                        }
                        parts.push((part, Some(facts)));
                    }
                    Ok(None) => {
                        count_one(tools);
                        parts.push((part, None));
                    }
                    Err(error) => {
                        count_one(tools);
                        came.failures.push((part, error));
                    }
                }
            }
            if parts.is_empty() {
                errors.extend(self.keep(left, came));
            } else {
                found.push((left, parts, came));
            }
        }
        tools.watch.phase(Phase::Running);
        for (left, parts, mut came) in found {
            let mut parts = parts.into_iter();
            let result =
                parts.try_for_each(|(part, facts)| left.delete(tools, part, facts, &mut came));
            // What is in a folder that is gone is not told.
            for path in outermost(std::mem::take(&mut came.gone)) {
                tools.watch.removed(&path);
            }
            result?;
            errors.extend(self.keep(left, came));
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
            if !here.is_empty() {
                taken.push(Left {
                    item: left.item.clone(),
                    parts: take_chosen(&mut left.parts, &here),
                    around: left.around.clone(),
                });
            }
            if !left.parts.is_empty() {
                kept.push(left);
            }
        }
        self.items = kept;
        Some(Box::new(Self { items: taken }))
    }
}

impl Left {
    /// Facts of a part, if it is still there. Fails with `changed` when something else is.
    fn find(&self, tools: &Tools<'_>, part: &Part) -> Result<Option<Facts>> {
        let Some(before) = &part.facts else {
            let facts = tools.disk.facts(&part.path);
            return facts.map(Some).map_err(|e| failed(&e, &part.path));
        };
        let Some(facts) = self.inside(tools, &part.path)? else {
            return if is_there(tools, &self.item) {
                Ok(None)
            } else {
                Err(ErrorInfo::new(ErrorCode::NotFound).at(shown(&part.path)))
            };
        };
        if before.is_folder() {
            facts.must_be(before, &part.path)?;
        } else if !facts.is_still(before) {
            return Err(changed(&part.path));
        }
        Ok(Some(facts))
    }

    /// Facts of something in the item. `None` when it is gone, also when a link has taken the
    /// place of a folder around it, which leads elsewhere.
    fn inside(&self, tools: &Tools<'_>, path: &Path) -> Result<Option<Facts>> {
        let look = |path: &Path| match tools.disk.facts(path) {
            Ok(facts) => Ok(Some(facts)),
            Err(e) if is_gone(e.kind()) => Ok(None),
            Err(e) => Err(failed(&e, path)),
        };
        let mut is_other = false;
        let around = path.ancestors().skip(1);
        for folder in around.take_while(|folder| folder.starts_with(&self.item)) {
            let Some(facts) = look(folder)?.filter(Facts::is_folder) else {
                return Ok(None);
            };
            let known = self.around.get(folder);
            is_other |= known.is_some_and(|known| !facts.is_same_item(known));
        }
        match look(path)? {
            Some(_) if is_other => Err(changed(path)),
            facts => Ok(facts),
        }
    }

    fn delete(
        &self,
        tools: &Tools<'_>,
        part: Part,
        facts: Option<Facts>,
        came: &mut Came,
    ) -> Result<()> {
        let before = came.failures.len();
        came.missed = false;
        let path = part.path;
        if let Some(facts) = facts {
            if part.emptied {
                tools.recorder.erasing();
                let removed = tools.disk.remove_folder_judged(&path, &facts);
                tools.control.finished_item();
                match removed {
                    Err(error) if error.code == ErrorCode::NotFound => came.missed = true,
                    Err(error) => came.fail(path.clone(), facts, true, error),
                    Ok(()) => {}
                }
            } else {
                delete(tools, &path, &facts, came)?;
            }
            if came.missed && !is_there(tools, &self.item) {
                // Nobody knows what is left of it.
                came.failures.truncate(before);
                let error = ErrorInfo::new(ErrorCode::NotFound).at(shown(&path));
                came.fail(path, facts, part.emptied, error);
                return Ok(());
            }
            if came.failures.len() == before {
                came.gone.push(path.clone());
            }
        }
        if part.facts.is_some() && came.failures.len() == before {
            self.clear_away(tools, &path, came);
        }
        Ok(())
    }

    /// Deletes the folders around a part that is gone, as far as they are empty.
    fn clear_away(&self, tools: &Tools<'_>, part: &Path, came: &mut Came) {
        for folder in part.ancestors().skip(1) {
            let Some(known) = self.around.get(folder) else {
                return;
            };
            let facts = match self.inside(tools, folder) {
                Ok(Some(facts)) if facts.is_same_item(known) => facts,
                // Gone with another part.
                Ok(None) => continue,
                _ => return,
            };
            match tools.disk.remove_folder_judged(folder, &facts) {
                Ok(()) => came.gone.push(folder.to_owned()),
                Err(error) => {
                    let empty = tools.disk.list(folder).is_ok_and(|list| list.is_empty());
                    let told = came.failures.iter().any(|(part, _)| part.path == folder);
                    if empty && !told {
                        count_one(tools);
                        came.fail(folder.to_owned(), facts, true, error);
                    }
                    return;
                }
            }
        }
    }
}

/// Whether the folder of an item can be read, so that something in it that is not found is gone.
fn is_there(tools: &Tools<'_>, item: &Path) -> bool {
    tools.disk.facts(item.parent().unwrap_or(item)).is_ok()
}

fn is_gone(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::NotFound | ErrorKind::NotADirectory)
}

fn changed(path: &Path) -> ErrorInfo {
    ErrorInfo::new(ErrorCode::Changed).at(shown(path))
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
fn delete(tools: &Tools<'_>, item: &Path, facts: &Facts, came: &mut Came) -> Result<()> {
    tools.recorder.erasing();
    if !facts.is_folder() {
        return match delete_file(tools, item, facts, came) {
            Err(error) if error.code != ErrorCode::Cancelled => {
                came.fail(item.to_owned(), *facts, false, error);
                Ok(())
            }
            result => result,
        };
    }
    let mut open = vec![];
    let result = delete_folder(tools, item, facts, &mut open, came);
    // Not empty when the work was cancelled.
    let gone = open.iter().flat_map(|folder| &folder.gone);
    gone.for_each(|path| tools.watch.removed(path));
    result
}

fn delete_file(tools: &Tools<'_>, path: &Path, facts: &Facts, came: &mut Came) -> Result<()> {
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
        Err(error) if error.code == ErrorCode::NotFound => {
            came.missed = true;
            Ok(())
        }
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
    came: &mut Came,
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
                came.fail(folder.path.clone(), folder.facts, false, error);
                folder.stays = true;
                vec![]
            });
            for (name, facts) in entries {
                let path = folder.path.join(name);
                if facts.is_folder() {
                    folder.folders.push((path, facts));
                    continue;
                }
                match delete_file(tools, &path, &facts, came) {
                    Ok(()) => folder.gone.push(path),
                    Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
                    Err(error) => {
                        came.fail(path, facts, false, error);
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
        if stays {
            came.stay.insert(folder.path.clone(), folder.facts);
        } else {
            match disk.remove_folder_judged(&folder.path, &folder.facts) {
                Err(error) if error.code == ErrorCode::NotFound => came.missed = true,
                Err(error) => {
                    came.fail(folder.path.clone(), folder.facts, true, error);
                    stays = true;
                }
                Ok(()) => {}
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
