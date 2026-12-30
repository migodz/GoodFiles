//! Changes that an application proposes: checked when they arrive, and again when the user has
//! decided.

use crate::clients::is_deceptive;
use crate::reach::{Reach, is_ordinary};
use crate::words::reason;
use gf_access::real;
use gf_contracts::ai::{ChangeKind, ProposedChange};
use gf_contracts::ops::{
    CheckNames, CheckRename, Operation, Relocation, RenameChange, Resolution, TransferOptions,
};
use gf_contracts::path::{path_from_text, path_text};
use gf_contracts::{FileKind, ItemRef, TimestampMs};
use gf_mcp_server::tools::{MoveFiles, RenameFiles};
use gf_runtime::Context;
use std::collections::HashSet;
use std::fs::Metadata;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

type Checked<T> = Result<T, String>;

#[derive(Debug, Clone, Default)]
pub struct Proposal {
    /// As the user sees them. Folders to create come first, each after the one it is in.
    pub changes: Vec<ProposedChange>,
    steps: Vec<Step>,
    renames: bool,
}

/// One change, with what must still be so when it is made.
#[derive(Debug, Clone)]
struct Step {
    id: u32,
    /// `None` for a new folder.
    item: Option<Item>,
    to: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
struct Item {
    /// Where it really is.
    path: PathBuf,
    folder: bool,
    /// Tells another item that took the place.
    created: Option<SystemTime>,
}

impl Item {
    fn at(path: PathBuf) -> Option<(Self, Metadata)> {
        let info = path.symlink_metadata().ok()?;
        let item = Self {
            path,
            folder: info.is_dir(),
            created: info.created().ok(),
        };
        Some((item, info))
    }

    fn reference(&self) -> ItemRef {
        ItemRef::Path {
            path: path_text(&self.path),
        }
    }
}

/// An item that may be moved or renamed.
fn item(reach: &Reach, text: &str) -> Checked<(Item, Metadata)> {
    let path = reach.find(text)?;
    // Without a separator at the end, which would lead through the link.
    let written: PathBuf = path_from_text(text).components().collect();
    if written.is_symlink() {
        return Err(format!(
            "{text:?} is a link. Links can only be changed in GoodFiles."
        ));
    }
    if path.parent().is_none() || reach.is_root(&path) {
        return Err(format!(
            "{text:?} is one of the allowed folders itself. Only what is inside of it can be \
             changed."
        ));
    }
    if reach.closed.begin_in(&path) {
        return Err(format!(
            "{text:?} contains a folder that is closed to other applications."
        ));
    }
    Item::at(path).ok_or_else(|| reach.refusal(text))
}

/// Every item is meant as it is now, which is unclear when one of them contains another.
fn apart(items: &[(Item, Metadata)]) -> Checked<()> {
    let paths: HashSet<&Path> = items.iter().map(|(item, _)| &*item.path).collect();
    if paths.len() < items.len() {
        return Err("Two of the paths lead to the same item.".into());
    }
    let inside = items.iter().find(|(item, _)| {
        let mut parents = item.path.ancestors().skip(1);
        parents.any(|parent| paths.contains(parent))
    });
    match inside {
        Some((item, _)) => Err(format!(
            "{} is inside another item of this request. Send one request after the other.",
            item.path.display()
        )),
        None => Ok(()),
    }
}

/// Whether another item is there. Names that only differ in their case can mean the same item.
fn is_taken(to: &Path, by: Option<&Path>) -> bool {
    to.symlink_metadata().is_ok() && !by.is_some_and(|by| real(to).is_ok_and(|to| to == by))
}

fn name_problem(name: &str) -> Option<&'static str> {
    let forbidden = |c: char| c < ' ' || r#"\/:*?"<>|"#.contains(c);
    if name.is_empty() || name.ends_with(['.', ' ']) || name.contains(forbidden) {
        Some("is not a valid name")
    } else if name.contains(is_deceptive) {
        // The user could take the name for another one.
        Some("contains invisible characters")
    } else {
        None
    }
}

fn change(id: u32, item: &Item, info: &Metadata, change: ChangeKind) -> ProposedChange {
    let extension = item.path.extension().unwrap_or_default();
    let modified = info.modified().ok();
    ProposedChange {
        id,
        path: path_text(&item.path),
        change,
        kind: if item.folder {
            FileKind::Folder
        } else {
            FileKind::of_extension(&extension.to_string_lossy())
        },
        size: (!item.folder).then_some(info.len() as f64),
        taken_ms: None,
        modified_ms: modified.and_then(milliseconds),
        label: None,
        reason: None,
        renumbered: None,
        problem: None,
    }
}

fn milliseconds(time: SystemTime) -> Option<TimestampMs> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    TimestampMs::try_from(since.as_millis()).ok()
}

impl Proposal {
    pub fn rename(ctx: &Context, reach: &Reach, request: &RenameFiles) -> Checked<Self> {
        let items = request
            .changes
            .iter()
            .map(|change| item(reach, &change.path))
            .collect::<Checked<Vec<_>>>()?;
        apart(&items)?;
        let mut names = HashSet::new();
        let (mut changes, mut steps, mut check) = (vec![], vec![], vec![]);
        for ((item, info), wish) in items.iter().zip(&request.changes) {
            let name = &wish.new_name;
            if let Some(problem) = name_problem(name) {
                return Err(format!("The new name {name:?} {problem}."));
            }
            let to = item.path.with_file_name(name);
            if to == item.path {
                return Err(format!("{:?} already has this name.", wish.path));
            }
            let folded = to.to_string_lossy().to_lowercase();
            if !names.insert(folded) || is_taken(&to, Some(&item.path)) {
                return Err(taken(name, &wish.path));
            }
            let id = changes.len() as u32 + 1;
            let new_name = name.clone();
            check.push(RenameChange {
                item: item.reference(),
                new_name: new_name.clone(),
            });
            changes.push(change(id, item, info, ChangeKind::Rename { new_name }));
            steps.push(Step {
                id,
                item: Some(item.clone()),
                to,
            });
        }
        let problems = ctx
            .call::<CheckNames>(CheckRename { changes: check })
            .map_err(|error| format!("The names could not be checked: {}.", reason(error.code)))?;
        for (problem, wish) in problems.problems.iter().zip(&request.changes) {
            if let Some(problem) = problem {
                return Err(format!(
                    "{:?} cannot be renamed to {:?}: {}.",
                    wish.path,
                    wish.new_name,
                    reason(problem.code)
                ));
            }
        }
        Ok(Self {
            changes,
            steps,
            renames: true,
        })
    }

    pub fn move_to(reach: &Reach, request: &MoveFiles) -> Checked<Self> {
        let items = request
            .paths
            .iter()
            .map(|path| item(reach, path))
            .collect::<Checked<Vec<_>>>()?;
        apart(&items)?;
        let (destination, missing) = destination(reach, &request.destination)?;
        let (mut changes, mut steps) = (vec![], vec![]);
        let mut to = destination.clone();
        for name in missing {
            to.push(name);
            let id = changes.len() as u32 + 1;
            changes.push(ProposedChange {
                id,
                path: path_text(&to),
                change: ChangeKind::CreateFolder,
                kind: FileKind::Folder,
                size: None,
                taken_ms: None,
                modified_ms: None,
                label: None,
                reason: None,
                renumbered: None,
                problem: None,
            });
            steps.push(Step {
                id,
                item: None,
                to: to.clone(),
            });
        }
        let target = path_text(&to);
        let mut names = HashSet::new();
        for ((item, info), text) in items.iter().zip(&request.paths) {
            if to.starts_with(&item.path) {
                return Err(format!("{text:?} cannot be moved into itself."));
            }
            if item.path.parent() == Some(&to) {
                return Err(format!("{text:?} already is in this folder."));
            }
            let name = item.path.file_name().unwrap_or_default();
            let new = to.join(name);
            if !names.insert(name.to_string_lossy().to_lowercase()) || is_taken(&new, None) {
                return Err(taken(&name.to_string_lossy(), text));
            }
            let id = changes.len() as u32 + 1;
            let target = target.clone();
            changes.push(change(id, item, info, ChangeKind::Move { target }));
            steps.push(Step {
                id,
                item: Some(item.clone()),
                to: new,
            });
        }
        Ok(Self {
            changes,
            steps,
            renames: false,
        })
    }

    fn chosen<'a>(&'a self, ids: &'a [u32]) -> impl Iterator<Item = &'a Step> {
        self.steps.iter().filter(|step| ids.contains(&step.id))
    }

    /// Whether `ids` can be made: each once, and nothing goes to a folder that is not created.
    pub fn accepts(&self, ids: &[u32]) -> bool {
        let unique: HashSet<_> = ids.iter().collect();
        let all_known = self.chosen(ids).count() == ids.len();
        let moves = self.chosen(ids).any(|step| step.item.is_some());
        let folders = || self.steps.iter().filter(|step| step.item.is_none());
        let chosen = |step: &&Step| ids.contains(&step.id);
        let created = folders().filter(chosen).count();
        // Each needs the one above it.
        let in_order = folders().take_while(chosen).count() == created;
        !ids.is_empty()
            && unique.len() == ids.len()
            && all_known
            && in_order
            && (created == folders().count() || !moves)
    }

    /// Whether everything is as it was when the user was asked.
    pub fn still_fits(&self, reach: &Reach, ids: &[u32]) -> bool {
        self.chosen(ids).all(|step| {
            let from = match &step.item {
                Some(item) => {
                    real(&item.path).is_ok_and(|path| path == item.path)
                        && reach.holds(&item.path)
                        && !reach.closed.begin_in(&item.path)
                        && Item::at(item.path.clone()).is_some_and(|(now, _)| now == *item)
                }
                None => true,
            };
            // The folders above may have been replaced by links to other places.
            let above = step
                .to
                .ancestors()
                .skip(1)
                .find(|path| path.symlink_metadata().is_ok());
            let to = above.is_some_and(|above| {
                real(above).is_ok_and(|path| path == above) && reach.holds(above)
            });
            let item = step.item.as_ref().map(|item| &*item.path);
            from && to && !reach.closed.contain(&step.to) && !is_taken(&step.to, item)
        })
    }

    pub fn operation(&self, ids: &[u32]) -> Operation {
        if self.renames {
            let rename = |step: &Step| {
                Some(RenameChange {
                    item: step.item.as_ref()?.reference(),
                    new_name: path_text(step.to.file_name()?),
                })
            };
            return Operation::Rename {
                changes: self.chosen(ids).filter_map(rename).collect(),
            };
        }
        let relocation = |step: &Step| {
            Some(Relocation {
                item: step.item.as_ref()?.reference(),
                path: path_text(&step.to),
            })
        };
        Operation::Arrange {
            folders: self
                .chosen(ids)
                .filter(|step| step.item.is_none())
                .map(|step| path_text(&step.to))
                .collect(),
            moves: self.chosen(ids).filter_map(relocation).collect(),
            // Nobody may be there to decide, and nothing may be replaced: a file that appeared
            // since the last check keeps its place, and so does the one that was to be moved.
            options: TransferOptions {
                on_conflict: Some(Resolution::Skip),
                ..TransferOptions::default()
            },
        }
    }

    /// The paths before and after a change, for those that were chosen.
    pub fn paths(&self, ids: &[u32]) -> Vec<(Option<String>, String)> {
        let before = |step: &Step| step.item.as_ref().map(|item| path_text(&item.path));
        self.chosen(ids)
            .map(|step| (before(step), path_text(&step.to)))
            .collect()
    }
}

fn taken(name: &str, path: &str) -> String {
    format!("{path:?} cannot get the name {name:?} there, because another item has it.")
}

/// The part of the destination that exists, as it really is, and the folders to create in it.
fn destination(reach: &Reach, text: &str) -> Checked<(PathBuf, Vec<String>)> {
    let path = path_from_text(text);
    let plain = |part: Component| !matches!(part, Component::ParentDir);
    if !is_ordinary(text) || !path.components().all(plain) {
        return Err(reach.refusal(text));
    }
    let mut missing = vec![];
    let mut existing = &*path;
    loop {
        // The message names what the application asked for, not the folder above.
        if let Ok(found) = reach.find(&path_text(existing)) {
            if !found.is_dir() {
                return Err(format!("{text:?} is not a folder."));
            }
            missing.reverse();
            return Ok((found, missing));
        }
        if existing.symlink_metadata().is_ok() {
            return Err(reach.refusal(text));
        }
        let (Some(name), Some(parent)) = (existing.file_name(), existing.parent()) else {
            return Err(reach.refusal(text));
        };
        let name = path_text(name);
        if let Some(problem) = name_problem(&name) {
            return Err(format!("The folder name {name:?} {problem}."));
        }
        missing.push(name);
        existing = parent;
    }
}
