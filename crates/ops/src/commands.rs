//! The commands of the module: turns what the interface asks for into operations.

use crate::arrange::{Arrange, Relocation};
use crate::disk::Disk;
use crate::journal::Step;
use crate::look::Look;
use crate::names::key;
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
use gf_contracts::{ErrorCode, ErrorInfo, FileKind, ItemRef, path_text};
use gf_runtime::{Context, Result};
use std::collections::HashSet;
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
    let paths = |items: &[ItemRef]| {
        let resolved = items.iter().map(resolve);
        outside(resolved.collect::<Result<Vec<_>>>()?)
    };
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
    // A new folder gets items.
    let mut filled = false;
    // Of an item that does not exist yet.
    let mut sample_kind = None;
    // Items of the recycle bin, whose paths there say nothing to the user.
    let mut recycled = vec![];
    let places = |ids: &[String]| {
        ids.iter()
            .map(|id| recycle::place(id))
            .collect::<Result<_>>()
    };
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
            let folder = place_of(&folder)?;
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
            let folder = place_of(&folder)?;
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
            let folders = folders.iter().map(|path| place_of(path));
            let folders = folders.collect::<Result<Vec<_>>>()?;
            let moves = moves.iter().map(|relocation| {
                Ok(Relocation {
                    from: only(resolve(&relocation.item)?)?,
                    to: place_of(&relocation.path)?,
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
            sources = outside(changes.iter().map(|(path, _)| path.clone()).collect())?;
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
            kind = OperationKind::Create;
            let parent = place_of(&parent)?;
            let items = paths(&items)?;
            heavy = copy || !same_drive(disk, &items, &parent);
            filled = !items.is_empty();
            sources = vec![parent.join(&name)];
            sample_kind = Some(FileKind::Folder);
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
            sources = some(&items)?;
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
            let archive = place_of(&archive)?;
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
            let folder = place_of(&folder)?;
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
            sources = some(&items)?;
            // Also of the same item twice, which would be one in the end.
            if new_name.is_some() && sources.len() != 1 {
                return Err(ErrorCode::InvalidRequest.into());
            }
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
            kind = OperationKind::Compare;
            let (left, right) = (place_of(&left)?, place_of(&right)?);
            (heavy, recorded) = (contents, false);
            (sources, target) = (vec![left.clone()], Some(right.clone()));
            Box::new(Compare::new(left, right, contents, recursive)?)
        }
        Operation::Synchronise {
            left,
            right,
            changes,
            verify,
        } => {
            kind = OperationKind::Synchronise;
            let (left, right) = (place_of(&left)?, place_of(&right)?);
            heavy = true;
            verified = verify;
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
            recycled = places(&items)?;
            Box::new(Restore::new(&items, target.clone())?)
        }
        Operation::RestoreAll { scope } => {
            kind = OperationKind::Restore;
            Box::new(Restore::all(&recycle::choose(&scope)?)?)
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
            recycled = places(&items)?;
            Box::new(Purge::new(&items)?)
        }
        Operation::EmptyRecycleBin { scope } => {
            kind = OperationKind::Purge;
            Box::new(EmptyRecycleBin::new(&recycle::choose(&scope)?)?)
        }
    };
    // What is made for the items of `CreateFolder` is the only source of that kind.
    let chosen = match &kind {
        OperationKind::Copy | OperationKind::Move | OperationKind::Extract => target.as_ref(),
        OperationKind::Create if filled => sources.first(),
        _ => None,
    };
    let destination = chosen
        .filter(|_| origin == Origin::User)
        .map(|folder| shown(folder));
    let source = common_folder(&sources);
    let chosen_items = sources.len() + recycled.len();
    let sample = recycled.into_iter().chain(sources).next();
    // The place in the recycle bin says nothing to the user.
    let known = |path: &PathBuf| {
        let original = recycle::is_inside(path).then(|| recycle::original(path));
        original
            .and_then(Result::ok)
            .map_or_else(|| path.clone(), |(path, _)| path)
    };
    Ok(Plan {
        summary: OperationSummary {
            kind,
            origin,
            source: source.as_deref().map(shown),
            target: target.as_deref().map(shown),
            chosen_items: u32::try_from(chosen_items).unwrap_or(u32::MAX),
            sample_kind,
            sample: sample
                .as_ref()
                .map(known)
                .map(|path| path.file_name().map_or_else(|| shown(&path), path_text)),
        },
        sample,
        step: Step::Do,
        work,
        heavy,
        recorded,
        verified,
        rest,
        passes: false,
        request,
        destination,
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

/// Says for each item whether something else has its name in a folder, or an item before it will.
pub fn taken(items: &[PathBuf], folder: &Path, disk: &dyn Disk) -> Vec<bool> {
    let places: Vec<Option<PathBuf>> = items
        .iter()
        .map(|item| Some(folder.join(item.file_name()?)))
        .collect();
    let mut look = Look::new(disk, places.iter().flatten().map(PathBuf::as_path));
    let mut names = HashSet::new();
    let mut is_taken = |(item, place): (&PathBuf, &Option<PathBuf>)| {
        let Some(place) = place else {
            return false;
        };
        let is_first = names.insert(key(place.as_os_str()));
        if key(item.as_os_str()) == key(place.as_os_str()) {
            return false;
        }
        let is_there = look.is_taken(place) && {
            // The folder may be given by another path, such as that of a link.
            let id = |path: &Path| disk.facts(path).ok()?.id;
            let there = id(place);
            if there.is_some() && there == id(item) && same_folder(disk, item, folder) {
                return false;
            }
            true
        };
        is_there || !is_first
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

/// Refuses items of the recycle bin, see [`recycle::is_inside`].
fn outside(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    paths.into_iter().map(only).collect()
}

fn only(path: PathBuf) -> Result<PathBuf> {
    if recycle::is_inside(&path) {
        return Err(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(&path)));
    }
    Ok(path)
}

/// The path of a place for new items, which is not in the recycle bin.
fn place_of(text: &str) -> Result<PathBuf> {
    only(from_text(text)?)
}

/// Undoes or repeats a change.
pub fn reversal(step: Step, reversal: crate::journal::Reversal, passes: bool) -> Plan {
    Plan {
        summary: reversal.summary,
        sample: None,
        step,
        work: Box::new(Reverse::new(reversal.effects).redoing(matches!(step, Step::Redo(_)))),
        heavy: false,
        recorded: true,
        verified: false,
        rest: None,
        passes,
        request: None,
        destination: None,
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
