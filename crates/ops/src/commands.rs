//! The commands of the module: turns what the interface asks for into operations.

use crate::arrange::{Arrange, Relocation};
use crate::disk::Disk;
use crate::journal::Step;
use crate::look::Look;
use crate::names::key;
use crate::paths::{exact, from_text, shown};
use crate::recycle::Recycled;
use crate::rename;
use crate::reverse::Reverse;
use crate::tasks::Plan;
use crate::work::Work;
use crate::works::{
    Checksum, Compare, Compress, CreateFile, CreateFolder, CreateFromClipboard, CreateShortcut,
    DeletePermanently, EmptyRecycleBin, Extract, Purge, Recycle, Restore, SetAttributes,
    Synchronise, Transfers,
};
use gf_contracts::ops::{
    Operation, OperationKind, OperationSummary, Origin, RecycleScope, RecycledItem, RecycledItems,
    RenameChange,
};
use gf_contracts::{ErrorCode, FileKind, ItemRef, path_text};
use gf_runtime::{Context, Result};
use std::path::{Path, PathBuf};

/// Prepares an operation. `resolve` finds the exact path of an item.
pub fn plan(
    operation: Operation,
    origin: Origin,
    disk: &dyn Disk,
    resolve: &dyn Fn(&ItemRef) -> Result<PathBuf>,
) -> Result<Plan> {
    let request = match &operation {
        Operation::Copy { .. }
        | Operation::Move { .. }
        | Operation::Compress { .. }
        | Operation::Extract { .. } => Some(operation.clone()),
        _ => None,
    };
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
    let mut verified = false;
    // Of an item that does not exist yet.
    let mut sample_kind = None;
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
            verified = options.verify;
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
            verified = options.verify;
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
            verified = options.verify;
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
            sources = some(&items)?;
            Box::new(Recycle::new(sources.clone()))
        }
        Operation::DeletePermanently { items } => {
            kind = OperationKind::DeletePermanently;
            sources = some(&items)?;
            Box::new(DeletePermanently::new(sources.clone())?)
        }
        Operation::CreateFolder {
            parent,
            name,
            items,
            copy,
        } => {
            if copy {
                return Err(ErrorCode::Unsupported.into());
            }
            kind = OperationKind::Create;
            let parent = from_text(&parent)?;
            let items = paths(&items)?;
            heavy = !same_drive(disk, &items, &parent);
            sources = vec![parent.join(&name)];
            sample_kind = Some(FileKind::Folder);
            let work = CreateFolder::new(&parent, &name, items)?;
            target = Some(parent);
            Box::new(work)
        }
        Operation::CreateFile {
            parent,
            name,
            template,
        } => {
            kind = OperationKind::Create;
            let parent = from_text(&parent)?;
            let template = template.as_deref().map(from_text).transpose()?;
            sources = vec![parent.join(&name)];
            sample_kind = Path::new(&name).extension().map(|extension| {
                let extension = extension.to_str();
                extension.map_or(FileKind::Other, FileKind::of_extension)
            });
            let work = CreateFile::new(&parent, &name, template)?;
            target = Some(parent);
            Box::new(work)
        }
        Operation::CreateFromClipboard { parent, name } => {
            kind = OperationKind::Create;
            let parent = from_text(&parent)?;
            let work = CreateFromClipboard::new(&parent, name)?;
            target = Some(parent);
            Box::new(work)
        }
        Operation::CreateShortcut {
            items,
            target: folder,
        } => {
            kind = OperationKind::Create;
            sources = some(&items)?;
            let folder = from_text(&folder)?;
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
            if new_name.is_some() {
                return Err(ErrorCode::Unsupported.into());
            }
            kind = OperationKind::SetAttributes;
            sources = some(&items)?;
            Box::new(SetAttributes::new(
                sources.clone(),
                read_only,
                hidden,
                recursive,
            ))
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
            verified = verify;
            (sources, target) = (vec![left.clone()], Some(right.clone()));
            Box::new(Synchronise::new(left, right, changes, verify)?)
        }
        Operation::RestoreAll { .. } | Operation::RestoreVersion { .. } => {
            return Err(ErrorCode::Unsupported.into());
        }
        Operation::Restore {
            items,
            target: folder,
        } => {
            if folder.is_some() {
                return Err(ErrorCode::Unsupported.into());
            }
            kind = OperationKind::Restore;
            if items.is_empty() {
                return Err(ErrorCode::InvalidRequest.into());
            }
            Box::new(Restore::new(&items)?)
        }
        Operation::Purge { items } => {
            kind = OperationKind::Purge;
            Box::new(Purge::new(&items)?)
        }
        Operation::EmptyRecycleBin { scope } => {
            if scope != RecycleScope::All {
                return Err(ErrorCode::Unsupported.into());
            }
            kind = OperationKind::Purge;
            Box::new(EmptyRecycleBin)
        }
    };
    Ok(Plan {
        summary: OperationSummary {
            kind,
            origin,
            source: common_folder(&sources).as_deref().map(shown),
            target: target.as_deref().map(shown),
            chosen_items: u32::try_from(sources.len()).unwrap_or(u32::MAX),
            sample_kind,
            sample: sources
                .first()
                .map(|path| path.file_name().map_or_else(|| shown(path), path_text)),
        },
        sample: sources.into_iter().next(),
        step: Step::Do,
        work,
        heavy,
        recorded,
        verified,
        rest,
        passes: false,
        request,
    })
}

/// The same operation with another target: a folder, or the path of an archive that is written.
pub fn with_target(mut operation: Operation, new: String) -> Result<Operation> {
    match &mut operation {
        Operation::Copy { target, .. }
        | Operation::Move { target, .. }
        | Operation::Extract { target, .. }
        | Operation::Compress {
            archive: target, ..
        } => *target = new,
        _ => return Err(ErrorCode::InvalidRequest.into()),
    }
    Ok(operation)
}

/// Says for each item whether something else has its name in a folder.
pub fn taken(items: &[PathBuf], folder: &Path, disk: &dyn Disk) -> Vec<bool> {
    let places: Vec<Option<PathBuf>> = items
        .iter()
        .map(|item| Some(folder.join(item.file_name()?)))
        .collect();
    let mut look = Look::new(disk, places.iter().flatten().map(PathBuf::as_path));
    let mut is_taken = |(item, place): (&PathBuf, &Option<PathBuf>)| {
        let Some(place) = place else {
            return false;
        };
        key(item.as_os_str()) != key(place.as_os_str()) && look.is_taken(place) && {
            // The folder may be given by another path, such as that of a link.
            let id = |path: &Path| disk.facts(path).ok()?.id;
            let there = id(place);
            there.is_none() || there != id(item) || !same_folder(disk, item, folder)
        }
    };
    items.iter().zip(&places).map(&mut is_taken).collect()
}

/// Two names of one file, as hard links are, are different items.
fn same_folder(disk: &dyn Disk, item: &Path, folder: &Path) -> bool {
    let id = |path: &Path| disk.facts(path).ok()?.id;
    item.parent()
        .and_then(id)
        .is_some_and(|parent| Some(parent) == id(folder))
}

/// Undoes or repeats a change.
pub fn reversal(step: Step, reversal: crate::journal::Reversal, passes: bool) -> Plan {
    Plan {
        summary: reversal.summary,
        sample: None,
        step,
        work: Box::new(Reverse::new(reversal.effects)),
        heavy: false,
        recorded: true,
        verified: false,
        rest: None,
        passes,
        request: None,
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

/// Largest page of the recycle bin.
const PAGE: usize = 200;

/// `all` begins with the item that was deleted last.
pub fn recycled(all: &[Recycled], limit: usize, after: Option<&str>) -> Result<RecycledItems> {
    // The place follows the time, because items of one moment have the same.
    let start = match after {
        None => 0,
        Some(after) => {
            let (time, place) = after.split_once(' ').ok_or(ErrorCode::InvalidRequest)?;
            let time: i64 = time.parse().map_err(|_| ErrorCode::InvalidRequest)?;
            let place = from_text(place)?;
            all.partition_point(|item| (item.deleted, &item.place) >= (time, &place))
        }
    };
    let page = &all[start..all.len().min(start + limit.min(PAGE))];
    let more = start + page.len() < all.len();
    let next = page
        .last()
        .filter(|_| more)
        .map(|item| format!("{} {}", item.deleted, shown(&item.place)));
    Ok(RecycledItems {
        items: page.iter().map(describe).collect(),
        next,
        total_items: u32::try_from(all.len()).unwrap_or(u32::MAX),
        kinds: vec![],
        total_bytes: all.iter().map(|item| item.size as f64).sum(),
    })
}

fn describe(item: &Recycled) -> RecycledItem {
    let extension = item.original.extension().and_then(|e| e.to_str());
    RecycledItem {
        id: shown(&item.place),
        name: item
            .original
            .file_name()
            .map_or_else(|| shown(&item.original), path_text),
        original_path: shown(&item.original),
        kind: if item.folder {
            FileKind::Folder
        } else {
            extension.map_or(FileKind::Other, FileKind::of_extension)
        },
        size: Some(item.size as f64),
        deleted_ms: crate::disk::since_1970(item.deleted),
        original_folder_exists: false,
        name_taken: false,
    }
}
