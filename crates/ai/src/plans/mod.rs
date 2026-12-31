//! Proposed changes, from the question to the model up to the task of `ops` that makes them.
//!
//! What a model writes only ever chooses among what the application offers. The user's decision
//! is checked against the stored plan again, and nothing here changes a file.

pub mod identity;
mod names;
mod organise;
mod rename;
#[cfg(test)]
mod tests;

use crate::asking;
use crate::clock::Date;
use crate::job::{Item, Job};
use gf_access::{Closed, Folders};
use gf_contracts::ai::{
    Applied, ApplyPlan, ArrangeNames, ChangeKind, ChangePlan, KeptItem, NameRule, ProposedChange,
};
use gf_contracts::ops::{
    Operation, Origin, Relocation, RenameChange, Start, StartOperation, TransferOptions,
};
use gf_contracts::path::{path_from_text, path_text};
use gf_contracts::{ErrorCode, ErrorInfo, FileKind, ItemRef, TimestampMs};
use gf_runtime::{Context, Result};
use identity::Identity;
use names::{Existing, Source, Wish};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

const KEPT: usize = 50;

/// The plans that were made lately.
#[derive(Default)]
pub struct Plans(Mutex<VecDeque<Arc<Plan>>>);

#[derive(Debug, Clone)]
struct Plan {
    id: String,
    model: String,
    /// The position is the number of the item in the contract.
    items: Vec<Known>,
    made: Made,
    applied: Arc<AtomicBool>,
}

#[derive(Debug, Clone)]
enum Made {
    Names {
        rules: Vec<NameRule>,
    },
    /// Items of one folder go to others.
    Places,
}

/// An item as it was when the plan was made.
#[derive(Debug, Clone)]
struct Known {
    item: Item,
    identity: Identity,
    taken_ms: Option<TimestampMs>,
    label: Option<String>,
    /// The user has seen what is proposed for it. Everything else in a plan that was not
    /// finished stays as it is.
    offered: bool,
}

impl Plans {
    /// Proposes new names for files. Returns whether there were more than it can handle.
    pub fn rename(
        &self,
        job: &Job,
        items: &[ItemRef],
        instruction: &str,
        rules: Option<Vec<NameRule>>,
    ) -> Result<bool> {
        rename::rename(self, job, items, instruction, rules)
    }

    /// Three names for one file.
    pub fn suggest_names(&self, job: &Job, item: &ItemRef) -> Result<bool> {
        rename::suggest(self, job, item)
    }

    /// Proposes folders for the items of a folder. Returns whether there were more than it can
    /// handle.
    pub fn organise(
        &self,
        job: &Job,
        folder: &str,
        items: &[ItemRef],
        instruction: &str,
    ) -> Result<bool> {
        organise::organise(self, job, folder, items, instruction)
    }

    pub fn arrange(&self, _ctx: &Context, params: ArrangeNames) -> Result<ChangePlan> {
        let mut plan = self.find(&params.plan)?;
        if plan.applied.load(Ordering::SeqCst) {
            return Err(ErrorCode::PlanExpired.into());
        }
        if !matches!(plan.made, Made::Names { .. }) || !names::are_valid(&params.rules) {
            return Err(ErrorCode::InvalidRequest.into());
        }
        let mut wishes = vec![Wish::Rules; plan.items.len()];
        for own in &params.names {
            match plan
                .offered(own.change)
                .and(wishes.get_mut(own.change as usize))
            {
                Some(wish @ Wish::Rules) => *wish = Wish::Own(&own.name),
                _ => return Err(ErrorCode::InvalidRequest.into()),
            }
        }
        for excluded in &params.excluded {
            let wish = plan.offered(*excluded);
            let wish = wish.and(wishes.get_mut(*excluded as usize));
            *wish.ok_or(ErrorCode::InvalidRequest)? = Wish::Keep;
        }
        let rules = params.rules;
        Arc::make_mut(&mut plan).made = Made::Names { rules };
        let existing = names_beside(plan.items.iter().map(|known| &known.item))?;
        Ok(plan.names(&wishes, existing))
    }

    pub fn apply(&self, ctx: &Context, decision: ApplyPlan) -> Result<Applied> {
        let plan = self.find(&decision.plan)?;
        if plan.applied.swap(true, Ordering::SeqCst) {
            return Err(ErrorCode::PlanExpired.into());
        }
        let result = plan.start(ctx, &decision.changes);
        if !matches!(result, Ok(Applied::Started { .. })) {
            plan.applied.store(false, Ordering::SeqCst);
        }
        result
    }

    fn all(&self) -> MutexGuard<'_, VecDeque<Arc<Plan>>> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn find(&self, id: &str) -> Result<Arc<Plan>> {
        let found = self.all().iter().find(|plan| plan.id == id).cloned();
        found.ok_or_else(|| ErrorCode::PlanExpired.into())
    }

    /// Replaces an earlier state of the same plan.
    fn keep(&self, plan: Plan) {
        let mut all = self.all();
        if let Some(earlier) = all.iter_mut().find(|earlier| earlier.id == plan.id) {
            *earlier = Arc::new(plan);
            return;
        }
        if all.len() == KEPT {
            all.pop_front();
        }
        all.push_back(Arc::new(plan));
    }
}

impl Plan {
    fn new(job: &Job, items: Vec<Known>, made: Made) -> Self {
        Self {
            id: asking::random(),
            model: job.model.name().to_owned(),
            items,
            made,
            applied: Arc::default(),
        }
    }

    fn shown(
        &self,
        changes: Vec<ProposedChange>,
        rules: Vec<NameRule>,
        kept: Vec<KeptItem>,
    ) -> ChangePlan {
        ChangePlan {
            id: self.id.clone(),
            model: self.model.clone(),
            changes,
            rules,
            kept,
        }
    }

    fn offered(&self, id: u32) -> Option<&Known> {
        self.items.get(id as usize).filter(|known| known.offered)
    }

    /// Items that were not offered keep their names, whatever is wished for.
    fn names(&self, wishes: &[Wish], existing: Existing) -> ChangePlan {
        let rules = match &self.made {
            Made::Names { rules } => rules.as_slice(),
            Made::Places => &[],
        };
        let sources: Vec<Source> = self.items.iter().map(Known::source).collect();
        let wishes = self.items.iter().zip(wishes);
        let wishes: Vec<Wish> = wishes
            .map(|(known, wish)| if known.offered { *wish } else { Wish::Keep })
            .collect();
        let named = names::compose(&sources, &wishes, rules, existing, Date::of);
        let changes = self.items.iter().zip(named).enumerate();
        let changes = changes.filter(|(_, (known, _))| known.offered);
        let changes = changes.map(|(id, (known, named))| ProposedChange {
            renumbered: named.renumbered,
            problem: named.problem.map(ErrorInfo::new),
            ..known.change(
                id,
                ChangeKind::Rename {
                    new_name: named.name,
                },
            )
        });
        self.shown(changes.collect(), rules.to_vec(), vec![])
    }

    /// Checks the user's decision and hands it to `ops` as one step.
    fn start(&self, ctx: &Context, changes: &[ProposedChange]) -> Result<Applied> {
        let closed = Folders::closed(ctx)?;
        let mut folders = vec![];
        let mut chosen = vec![];
        let mut ids = HashSet::new();
        for change in changes {
            if !ids.insert(change.id) {
                return Err(ErrorCode::InvalidRequest.into());
            }
            let known = self.items.get(change.id as usize);
            if known.is_some_and(|known| !known.offered) {
                return Err(ErrorCode::InvalidRequest.into());
            }
            match (&self.made, &change.change, known) {
                (Made::Places, ChangeKind::CreateFolder, None) => {
                    folders.push(path_from_text(&change.path));
                }
                (Made::Places, ChangeKind::Move { target: wanted }, Some(known))
                | (Made::Names { .. }, ChangeKind::Rename { new_name: wanted }, Some(known))
                    if path_text(&known.item.path) == change.path =>
                {
                    chosen.push((change.id, known, wanted.as_str()));
                }
                _ => return Err(ErrorCode::InvalidRequest.into()),
            }
        }

        let mut missing = vec![];
        for (id, known, _) in &chosen {
            let now = closed
                .check(&known.item.path)
                .and_then(|_| Identity::of(&known.item.path));
            match now {
                Ok(now) if now == known.identity => {}
                Ok(_) => missing.push(*id),
                Err(error) if error.code == ErrorCode::NotFound => missing.push(*id),
                Err(error) => return Err(error.at(path_text(&known.item.path))),
            }
        }
        if !missing.is_empty() {
            return Ok(Applied::Missing { changes: missing });
        }

        let chosen: Vec<_> = chosen
            .into_iter()
            .map(|(_, known, wanted)| (&known.item, wanted))
            .collect();
        let operation = match self.made {
            Made::Names { .. } => renaming(&chosen)?,
            Made::Places => moving(&closed, folders, &chosen)?,
        };
        let started = ctx.call::<Start>(StartOperation {
            operation,
            origin: Origin::Ai {
                plan: self.id.clone(),
            },
        })?;
        Ok(Applied::Started { task: started.task })
    }
}

fn renaming(chosen: &[(&Item, &str)]) -> Result<Operation> {
    let mut existing = names_beside(chosen.iter().map(|(item, _)| *item))?;
    let changed: Vec<_> = chosen
        .iter()
        .filter(|(item, name)| item.name != *name)
        .collect();
    for (item, _) in &changed {
        existing.remove(&item.folder(), &item.name);
    }
    let mut used = HashSet::new();
    for (item, name) in &changed {
        let folder = item.folder();
        let taken = existing.get(&folder, name).is_some();
        let result = match names::check(name) {
            Ok(()) if taken || !used.insert((folder, names::key(name))) => {
                Err(ErrorCode::AlreadyExists)
            }
            other => other,
        };
        result.map_err(|code| ErrorInfo::new(code).at(path_text(&item.path)))?;
    }
    if changed.is_empty() {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let changes = changed.iter().map(|(item, name)| RenameChange {
        item: item.reference(),
        new_name: (*name).to_owned(),
    });
    Ok(Operation::Rename {
        changes: changes.collect(),
    })
}

/// `folders` are created, the ones that exist by now excepted.
fn moving(
    closed: &Closed,
    mut folders: Vec<PathBuf>,
    chosen: &[(&Item, &str)],
) -> Result<Operation> {
    folders.sort_by_key(|folder| folder.components().count());
    // Where the new folders will really be, by the way the user's decision writes them.
    let mut created: HashMap<String, PathBuf> = HashMap::new();
    let mut create = vec![];
    for folder in folders {
        let place =
            new_folder(closed, &created, &folder).map_err(|error| error.at(path_text(&folder)))?;
        if created.insert(key_of(&folder), place.path).is_some() {
            return Err(ErrorCode::InvalidRequest.into());
        }
        if !place.exists {
            create.push(path_text(&folder));
        }
    }

    let mut moves = vec![];
    let mut targets = HashSet::new();
    for (item, target) in chosen {
        let folder = path_from_text(target);
        let place = match created.get(&key_of(&folder)) {
            Some(place) => place.clone(),
            None => existing_folder(closed, &folder).map_err(|error| error.at(*target))?,
        };
        if key_of(&place) == key_of(&gf_access::real(&item.folder())?) {
            continue;
        }
        targets.insert(place);
        moves.push(Relocation {
            item: item.reference(),
            path: path_text(folder.join(path_from_text(&item.name))),
        });
    }
    // A folder that leaves can take in nothing, itself least of all.
    for (item, _) in chosen {
        let leaving = gf_access::real(&item.path)?;
        let taken_in = |place: &PathBuf| is_inside(place, &leaving);
        if targets.iter().chain(created.values()).any(taken_in) {
            return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(path_text(&item.path)));
        }
    }
    if moves.is_empty() {
        return Err(ErrorCode::InvalidRequest.into());
    }
    Ok(Operation::Arrange {
        folders: create,
        moves,
        options: TransferOptions::default(),
    })
}

struct Place {
    path: PathBuf,
    exists: bool,
}

fn new_folder(closed: &Closed, created: &HashMap<String, PathBuf>, folder: &Path) -> Result<Place> {
    let (Some(parent), Some(name)) = (folder.parent(), folder.file_name()) else {
        return Err(ErrorCode::InvalidRequest.into());
    };
    if !is_plain(folder) {
        return Err(ErrorCode::InvalidRequest.into());
    }
    match fs::symlink_metadata(folder) {
        Ok(_) => {
            let path = match existing_folder(closed, folder) {
                Err(error) if error.code == ErrorCode::NotAFolder => {
                    return Err(ErrorCode::AlreadyExists.into());
                }
                other => other?,
            };
            return Ok(Place { path, exists: true });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(ErrorInfo::from_io(&error)),
    }
    names::check(&path_text(name))?;
    let parent = match created.get(&key_of(parent)) {
        Some(place) => place.clone(),
        None => existing_folder(closed, parent)?,
    };
    let path = parent.join(name);
    if closed.contain(&path) || closed.contain(folder) {
        return Err(ErrorCode::Excluded.into());
    }
    Ok(Place {
        path,
        exists: false,
    })
}

/// Where the folder really is.
fn existing_folder(closed: &Closed, folder: &Path) -> Result<PathBuf> {
    if !is_plain(folder) {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let real = closed.check(folder)?;
    let info = fs::metadata(&real).map_err(|error| ErrorInfo::from_io(&error))?;
    if !info.is_dir() {
        return Err(ErrorCode::NotAFolder.into());
    }
    Ok(real)
}

/// A complete path without detours.
fn is_plain(path: &Path) -> bool {
    path.is_absolute() && !path.components().any(|part| part == Component::ParentDir)
}

fn key_of(path: &Path) -> String {
    // Leaves out what does not change the meaning, such as a separator at the end.
    names::key(&path_text(path.components().collect::<PathBuf>()))
}

/// Whether `path` is `folder` or something in it.
fn is_inside(path: &Path, folder: &Path) -> bool {
    Path::new(&key_of(path)).starts_with(key_of(folder))
}

/// All names in the folders of these items.
fn names_beside<'a>(items: impl Iterator<Item = &'a Item>) -> Result<Existing> {
    names_in(items.map(Item::folder).collect())
}

fn names_in(folders: HashSet<PathBuf>) -> Result<Existing> {
    let mut existing = Existing::default();
    for folder in folders {
        let failed = |error| ErrorInfo::from_io(&error).at(path_text(&folder));
        let entries = fs::read_dir(&folder).map_err(failed)?;
        let names = entries.map(|entry| entry.map(|entry| path_text(entry.file_name())));
        let names: Vec<String> = names.collect::<std::io::Result<_>>().map_err(failed)?;
        existing.insert(folder, names);
    }
    Ok(existing)
}

/// Where the item itself is and not what it leads to, so that a link and its target are two.
fn place_of(path: &Path, real: PathBuf) -> PathBuf {
    if path.is_symlink()
        && let (Some(folder), Some(name)) = (path.parent(), path.file_name())
        && let Ok(folder) = gf_access::real(folder)
    {
        return folder.join(name);
    }
    real
}

/// Looks the items up, each once, and leaves out those after the first `most`. Ends within
/// moments when the task is cancelled, also when a drive does not answer.
fn look_up(job: &Job, items: &[ItemRef], most: usize) -> Result<(Vec<Known>, bool)> {
    let items = items.to_vec();
    let (closed, cancel) = (job.closed.clone(), job.cancel.clone());
    let look = move |ctx: &Context| {
        let mut paths = HashSet::new();
        let mut known = vec![];
        for item in &items {
            cancel.check()?;
            let path = ctx.path_of(item)?;
            let real = closed.check(&path);
            let real = real.map_err(|error| error.at(path_text(&path)))?;
            if !paths.insert(key_of(&place_of(&path, real))) {
                continue;
            }
            if known.len() == most {
                return Ok((known, true));
            }
            known.push(Known::at(path)?);
        }
        Ok((known, false))
    };
    job.wait(look, || {})
}

impl Known {
    fn at(path: PathBuf) -> Result<Self> {
        Ok(Self {
            identity: Identity::of(&path)?,
            item: Item::at(path)?,
            taken_ms: None,
            label: None,
            offered: false,
        })
    }

    fn source(&self) -> Source {
        Source {
            folder: self.item.folder(),
            name: self.item.name.clone(),
            taken_ms: self.taken_ms,
            modified_ms: self.item.modified_ms,
            label: self.label.clone(),
        }
    }

    fn change(&self, id: usize, change: ChangeKind) -> ProposedChange {
        ProposedChange {
            id: id as u32,
            path: path_text(&self.item.path),
            change,
            kind: self.item.kind,
            size: self.item.size.map(|size| size as f64),
            taken_ms: self.taken_ms,
            modified_ms: self.item.modified_ms,
            label: self.label.clone(),
            reason: None,
            renumbered: None,
            problem: None,
        }
    }

    fn kept(&self, id: usize) -> KeptItem {
        KeptItem {
            id: id as u32,
            path: path_text(&self.item.path),
            kind: self.item.kind,
            size: self.item.size.map(|size| size as f64),
        }
    }
}

impl Item {
    fn folder(&self) -> PathBuf {
        self.path.parent().unwrap_or(&self.path).to_owned()
    }

    fn is_folder(&self) -> bool {
        self.kind == FileKind::Folder
    }
}
