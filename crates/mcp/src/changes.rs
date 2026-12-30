//! Changes that an application proposes: checked when they arrive, and again when the user has
//! decided.

use crate::clients::is_deceptive;
use crate::identity::Identity;
use crate::reach::Reach;
use crate::words::reason;
use gf_access::changed_by_windows;
use gf_contracts::ai::{ChangeKind, ProposedChange};
use gf_contracts::ops::{
    CheckNames, CheckRename, Operation, Relocation, RenameChange, Resolution, TransferOptions,
};
use gf_contracts::path::path_text;
use gf_contracts::{FileKind, ItemRef, TimestampMs};
use gf_mcp_server::tools::{MoveFiles, RenameFiles};
use gf_runtime::Context;
use std::collections::HashSet;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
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

#[derive(Debug, Clone)]
struct Item {
    /// Where it really is.
    path: PathBuf,
    folder: bool,
    identity: Identity,
}

impl Item {
    fn reference(&self) -> ItemRef {
        ItemRef::Path {
            path: path_text(&self.path),
        }
    }
}

/// An item that may be moved or renamed.
fn item(reach: &Reach, text: &str) -> Checked<(Item, Metadata)> {
    let place = reach.locate(text).filter(|place| place.missing.is_empty());
    let place = place.ok_or_else(|| reach.refusal(text))?;
    let path = place.path;
    if place.link {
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
    let (identity, info) = Identity::of(&path).map_err(|_| reach.refusal(text))?;
    let item = Item {
        path,
        folder: info.is_dir(),
        identity,
    };
    Ok((item, info))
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

fn name_problem(name: &str) -> Option<&'static str> {
    let forbidden = |c: char| c < ' ' || r#"\/:*?"<>|"#.contains(c);
    if name.is_empty() || name.contains(forbidden) || changed_by_windows(name) {
        Some("is not a valid name")
    } else if name.contains(is_deceptive) {
        // The user could take the name for another one.
        Some("contains invisible characters")
    } else if has_gap(name) {
        Some("contains spaces that could hide a part of it")
    } else {
        None
    }
}

/// Spaces at the start or the end, or so many that what follows could go unnoticed.
fn has_gap(name: &str) -> bool {
    let mut run = 0;
    let wide = name.chars().any(|c| {
        // The wide ones of Chinese text count twice.
        run = match c {
            ' ' => run + 1,
            c if c.is_whitespace() => run + 2,
            _ => 0,
        };
        run > 2
    });
    wide || name.starts_with(char::is_whitespace) || name.ends_with(char::is_whitespace)
}

/// Whether the item may get the path `to`. What is excluded is refused as if it did not exist.
fn place(reach: &Reach, to: &Path, by: Option<&Path>, text: &str) -> Checked<()> {
    if reach.closed.contain(to) {
        return Err(reach.refusal(&path_text(to)));
    }
    if !reach.is_vacant(to, by) {
        let name = to.file_name().unwrap_or_default().to_string_lossy();
        return Err(taken(&name, text));
    }
    Ok(())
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
            if !names.insert(folded) {
                return Err(taken(name, &wish.path));
            }
            place(reach, &to, Some(&item.path), &wish.path)?;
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
        let (mut to, missing) = destination(reach, &request.destination)?;
        let (mut changes, mut steps) = (vec![], vec![]);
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
            if !names.insert(name.to_string_lossy().to_lowercase()) {
                return Err(taken(&name.to_string_lossy(), text));
            }
            place(reach, &new, None, text)?;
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
            let from = step.item.as_ref().is_none_or(|item| {
                reach.holds(&item.path)
                    && !reach.closed.begin_in(&item.path)
                    && Identity::of(&item.path).is_ok_and(|(now, _)| now == item.identity)
            });
            let item = step.item.as_ref().map(|item| &*item.path);
            from && reach.is_vacant(&step.to, item)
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
    let place = reach.locate(text).ok_or_else(|| reach.refusal(text))?;
    // From here on it is certain that the application may know what is there.
    if !place.path.is_dir() {
        return Err(format!("{text:?} is not a folder."));
    }
    for name in &place.missing {
        if let Some(problem) = name_problem(name) {
            return Err(format!("The folder name {name:?} {problem}."));
        }
    }
    Ok((place.path, place.missing))
}
