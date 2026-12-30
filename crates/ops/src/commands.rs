//! The commands of the module: turns what the interface asks for into operations.

use crate::arrange::{Arrange, Relocation};
use crate::disk::Disk;
use crate::journal::Step;
use crate::paths::{exact, from_text, shown};
use crate::recycle;
use crate::rename;
use crate::reverse::Reverse;
use crate::tasks::Plan;
use crate::work::Work;
use crate::works::{
    Checksum, Compare, Compress, CreateFile, CreateFolder, CreateFromClipboard, CreateShortcut,
    DeletePermanently, EmptyRecycleBin, Extract, Purge, Recycle, Restore, RestoreVersion,
    SetAttributes, Synchronise, Transfers,
};
use gf_contracts::ops::{
    Operation, OperationKind, OperationSummary, Origin, RenameChange, Resolution,
};
use gf_contracts::{ErrorCode, ErrorInfo, ItemRef, path_text};
use gf_runtime::{Context, Result};
use std::path::{Path, PathBuf};

/// Prepares an operation. `resolve` finds the exact path of an item.
pub fn plan(
    operation: Operation,
    origin: Origin,
    disk: &dyn Disk,
    resolve: &dyn Fn(&ItemRef) -> Result<PathBuf>,
) -> Result<Plan> {
    let paths = |items: &[ItemRef]| items.iter().map(resolve).collect::<Result<Vec<_>>>();
    let some = |items: &[ItemRef]| {
        if items.is_empty() {
            return Err(ErrorCode::InvalidRequest.into());
        }
        paths(items)
    };
    let mut rest = None;
    let mut heavy = false;
    let mut recorded = true;
    let kind;
    let (mut sources, mut target) = (vec![], None);
    let work: Box<dyn Work> = match operation {
        Operation::Copy {
            items,
            target: folder,
            options,
        } => {
            kind = OperationKind::Copy;
            sources = some(&items)?;
            let folder = from_text(&folder)?;
            (rest, heavy) = (options.on_conflict, true);
            let work = Transfers::copy(sources.clone(), &folder, options.verify)?;
            target = Some(folder);
            Box::new(work)
        }
        Operation::Move {
            items,
            target: folder,
            options,
        } => {
            kind = OperationKind::Move;
            sources = some(&items)?;
            let folder = from_text(&folder)?;
            rest = options.on_conflict;
            heavy = !same_drive(disk, &sources, &folder);
            let work = Transfers::relocate(sources.clone(), &folder, options.verify)?;
            target = Some(folder);
            Box::new(work)
        }
        Operation::Arrange {
            folders,
            moves,
            options,
        } => {
            kind = OperationKind::Arrange;
            let folders = folders.iter().map(|path| from_text(path));
            let folders = folders.collect::<Result<Vec<_>>>()?;
            let moves = moves.iter().map(|relocation| {
                Ok(Relocation {
                    from: resolve(&relocation.item)?,
                    to: from_text(&relocation.path)?,
                })
            });
            let moves = moves.collect::<Result<Vec<_>>>()?;
            if folders.is_empty() && moves.is_empty() {
                return Err(ErrorCode::InvalidRequest.into());
            }
            sources = moves
                .iter()
                .map(|relocation| relocation.from.clone())
                .collect();
            let targets = moves
                .iter()
                .map(|relocation| &relocation.to)
                .chain(&folders);
            target = common_folder(targets);
            rest = options.on_conflict;
            heavy = target
                .as_ref()
                .is_none_or(|to| !same_drive(disk, &sources, to));
            Box::new(Arrange::new(folders, moves, options.verify))
        }
        Operation::Rename { changes } => {
            kind = OperationKind::Rename;
            if changes.is_empty() {
                return Err(ErrorCode::InvalidRequest.into());
            }
            let changes = renames(changes, resolve)?;
            sources = changes.iter().map(|(path, _)| path.clone()).collect();
            Box::new(rename::rename(changes))
        }
        Operation::Recycle { items } => {
            kind = OperationKind::Recycle;
            sources = outside(some(&items)?)?;
            Box::new(Recycle::new(sources.clone()))
        }
        Operation::DeletePermanently { items } => {
            kind = OperationKind::DeletePermanently;
            sources = outside(some(&items)?)?;
            Box::new(DeletePermanently::new(sources.clone())?)
        }
        Operation::CreateFolder {
            parent,
            name,
            items,
            copy,
        } => {
            kind = OperationKind::Create;
            let parent = place_of(&parent)?;
            let items = outside(paths(&items)?)?;
            heavy = copy || !same_drive(disk, &items, &parent);
            sources = vec![parent.join(&name)];
            let work = CreateFolder::new(&parent, &name, items, copy)?;
            target = Some(parent);
            Box::new(work)
        }
        Operation::CreateFile {
            parent,
            name,
            template,
        } => {
            kind = OperationKind::Create;
            let parent = place_of(&parent)?;
            let template = template.as_deref().map(from_text).transpose()?;
            sources = vec![parent.join(&name)];
            let work = CreateFile::new(&parent, &name, template)?;
            target = Some(parent);
            Box::new(work)
        }
        Operation::CreateFromClipboard { parent, name } => {
            kind = OperationKind::Create;
            let parent = place_of(&parent)?;
            let work = CreateFromClipboard::new(&parent, name)?;
            target = Some(parent);
            Box::new(work)
        }
        Operation::CreateShortcut {
            items,
            target: folder,
        } => {
            kind = OperationKind::Create;
            sources = outside(some(&items)?)?;
            let folder = place_of(&folder)?;
            let work = CreateShortcut::new(sources.clone(), &folder);
            target = Some(folder);
            Box::new(work)
        }
        Operation::Compress {
            items,
            archive,
            level,
            password,
        } => {
            kind = OperationKind::Compress;
            sources = some(&items)?;
            heavy = true;
            let archive = from_text(&archive)?;
            target = Some(archive.clone());
            Box::new(Compress::new(sources.clone(), archive, level, password)?)
        }
        Operation::Extract {
            archives,
            target: folder,
            entries,
            own_folder,
            on_conflict,
            password,
        } => {
            rest = on_conflict;
            kind = OperationKind::Extract;
            sources = some(&archives)?;
            heavy = true;
            let folder = from_text(&folder)?;
            let work = Extract::new(sources.clone(), &folder, entries, own_folder, password);
            target = Some(folder);
            Box::new(work)
        }
        Operation::SetAttributes {
            items,
            new_name,
            read_only,
            hidden,
            recursive,
        } => {
            kind = OperationKind::SetAttributes;
            sources = outside(some(&items)?)?;
            let work = SetAttributes::new(sources.clone(), read_only, hidden, recursive);
            Box::new(work.renaming(new_name)?)
        }
        Operation::Checksum { items, algorithm } => {
            kind = OperationKind::Checksum;
            sources = some(&items)?;
            (heavy, recorded) = (true, false);
            Box::new(Checksum::new(sources.clone(), algorithm))
        }
        Operation::Compare {
            left,
            right,
            contents,
            recursive,
        } => {
            if !recursive {
                return Err(ErrorCode::Unsupported.into());
            }
            kind = OperationKind::Compare;
            let (left, right) = (from_text(&left)?, from_text(&right)?);
            (heavy, recorded) = (contents, false);
            (sources, target) = (vec![left.clone()], Some(right.clone()));
            Box::new(Compare::new(left, right, contents)?)
        }
        Operation::Synchronise {
            left,
            right,
            changes,
            verify,
        } => {
            kind = OperationKind::Synchronise;
            let (left, right) = (from_text(&left)?, from_text(&right)?);
            heavy = true;
            (sources, target) = (vec![left.clone()], Some(right.clone()));
            Box::new(Synchronise::new(left, right, changes, verify)?)
        }
        Operation::Restore {
            items,
            target: folder,
        } => {
            kind = OperationKind::Restore;
            if items.is_empty() {
                return Err(ErrorCode::InvalidRequest.into());
            }
            target = folder.as_deref().map(place_of).transpose()?;
            Box::new(Restore::new(&items, target.clone())?)
        }
        Operation::RestoreAll { scope } => {
            kind = OperationKind::Restore;
            Box::new(Restore::all(recycle::choose(&scope)?))
        }
        Operation::RestoreVersion {
            version,
            target: item,
        } => {
            kind = OperationKind::Restore;
            let (version, item) = (from_text(&version)?, place_of(&item)?);
            (rest, heavy) = (Some(Resolution::Replace), true);
            sources = vec![item.clone()];
            target = item.parent().map(Path::to_owned);
            Box::new(RestoreVersion::new(version, item)?)
        }
        Operation::Purge { items } => {
            kind = OperationKind::Purge;
            Box::new(Purge::new(&items)?)
        }
        Operation::EmptyRecycleBin { scope } => {
            kind = OperationKind::Purge;
            Box::new(EmptyRecycleBin::new(recycle::choose(&scope)?))
        }
    };
    Ok(Plan {
        summary: OperationSummary {
            kind,
            origin,
            source: common_folder(&sources).as_deref().map(shown),
            target: target.as_deref().map(shown),
            chosen_items: u32::try_from(sources.len()).unwrap_or(u32::MAX),
            sample_kind: None,
            sample: sources
                .first()
                .map(|path| path.file_name().map_or_else(|| shown(path), path_text)),
        },
        step: Step::Do,
        work,
        heavy,
        recorded,
        rest,
        passes: false,
    })
}

/// Refuses items of the recycle bin, see [`recycle::is_inside`].
fn outside(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    match paths.iter().find(|path| recycle::is_inside(path)) {
        Some(path) => Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(path))),
        None => Ok(paths),
    }
}

/// The path of a place for new items, which is not in the recycle bin.
fn place_of(text: &str) -> Result<PathBuf> {
    let mut paths = outside(vec![from_text(text)?])?;
    paths.pop().ok_or_else(|| ErrorCode::Internal.into())
}

/// Undoes or repeats a change.
pub fn reversal(step: Step, reversal: crate::journal::Reversal, passes: bool) -> Plan {
    Plan {
        summary: reversal.summary,
        step,
        work: Box::new(Reverse::new(reversal.effects)),
        heavy: false,
        recorded: true,
        rest: None,
        passes,
    }
}

pub fn renames(
    changes: Vec<RenameChange>,
    resolve: &dyn Fn(&ItemRef) -> Result<PathBuf>,
) -> Result<Vec<(PathBuf, String)>> {
    let resolved = changes
        .into_iter()
        .map(|change| Ok((resolve(&change.item)?, change.new_name)));
    resolved.collect()
}

pub fn resolve(context: &Context) -> impl Fn(&ItemRef) -> Result<PathBuf> + '_ {
    |item| exact(&context.path_of(item)?)
}

/// Whether renaming is enough to move the items. Asks for the first one only: the others are
/// nearly always beside it, and a wrong answer only changes when the operation begins.
fn same_drive(disk: &dyn Disk, items: &[PathBuf], folder: &Path) -> bool {
    let Some(first) = items.first() else {
        return true;
    };
    let volume = |path: &Path| disk.facts(path).ok()?.id.map(|id| id.volume);
    let exists = folder.ancestors().find(|path| disk.facts(path).is_ok());
    let target = exists.and_then(volume);
    target.is_some() && volume(first) == target
}

/// The folder in which all items are. `None` when they are in several.
fn common_folder<'a>(items: impl IntoIterator<Item = &'a PathBuf>) -> Option<PathBuf> {
    let mut folders = items.into_iter().map(|path| path.parent());
    let first = folders.next()??;
    folders
        .all(|folder| folder == Some(first))
        .then(|| first.to_owned())
}
