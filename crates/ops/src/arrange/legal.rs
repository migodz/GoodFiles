//! Finds plans that cannot be carried out, before anything is changed.

use super::{List, Relocation};
use crate::disk::{Disk, ItemKind};
use crate::names::{self, folders, key};
use crate::paths::shown;
use gf_contracts::{ErrorCode, ErrorInfo};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Everything that is wrong with a plan of the user, with the paths of the items at fault. That
/// an item is missing or a name taken shows only when its turn comes.
pub(super) fn problems(disk: &dyn Disk, list: &List) -> Vec<ErrorInfo> {
    let mut errors = vec![];
    for (path, _) in &list.folders {
        // One that is there already may have any name.
        if let Some(error) = invalid(path)
            && disk.facts(path).is_err()
        {
            errors.push(error.at(shown(path)));
        }
    }
    for Relocation { from, to } in &list.moves {
        if from.file_name().is_none() {
            // A drive.
            errors.push(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(from)));
        } else if from.file_name() != to.file_name()
            && let Some(error) = invalid(to)
        {
            errors.push(error.at(shown(from)));
        }
    }
    errors.extend(below_files(disk, list));
    let folders: Vec<&Path> = list.folders.iter().map(|(path, _)| &**path).collect();
    errors.extend(contradictions(&folders, &list.moves));
    errors
}

/// New places in something that will be a file. An item in the place itself may be a folder, but
/// not the one that takes its name.
fn below_files(disk: &dyn Disk, list: &List) -> Vec<ErrorInfo> {
    let path_key = |path: &Path| key(path.as_os_str());
    let arriving = list.moves.iter().map(|m| (path_key(&m.to), &*m.from));
    let arriving: HashMap<Vec<u16>, &Path> = arriving.collect();
    // By folder, whether that is or is in a file.
    let mut known: HashMap<Vec<u16>, bool> = HashMap::new();
    let mut in_file = |place: &Path| {
        let place = path_key(place);
        let mut above = folders(&place).peekable();
        let Some(folder) = above.peek().map(|folder| folder.to_vec()) else {
            return false;
        };
        *known.entry(folder).or_insert_with(|| {
            // The innermost one that is new decides.
            let from = above.find_map(|folder| arriving.get(folder));
            let facts = from.and_then(|from| disk.facts(from).ok());
            facts.is_some_and(|facts| facts.kind == ItemKind::File)
        })
    };
    let refuse = |path: &Path| ErrorInfo::new(ErrorCode::NotAFolder).at(shown(path));
    let mut errors = vec![];
    for Relocation { from, to } in &list.moves {
        errors.extend(in_file(to).then(|| refuse(from)));
    }
    for (path, _) in &list.folders {
        errors.extend(in_file(path).then(|| refuse(path)));
    }
    errors
}

fn invalid(path: &Path) -> Option<ErrorInfo> {
    let Some(name) = path.file_name() else {
        return Some(ErrorCode::InvalidRequest.into());
    };
    // Names that are not valid Unicode can only come from items that have them already.
    names::check(&name.to_string_lossy()).err()
}

/// Moves that exclude each other when all take effect together: one item or one name twice, a
/// folder that would contain itself, and a new place in a folder that has left.
pub fn contradictions(creates: &[&Path], moves: &[Relocation]) -> Vec<ErrorInfo> {
    let path_key = |path: &Path| key(path.as_os_str());
    let from: Vec<Vec<u16>> = moves.iter().map(|m| path_key(&m.from)).collect();
    let to: Vec<Vec<u16>> = moves.iter().map(|m| path_key(&m.to)).collect();
    let new: Vec<Vec<u16>> = creates.iter().map(|path| path_key(path)).collect();
    let mut errors = vec![];
    let mut world = World {
        from: &from,
        to: &to,
        leaving: HashMap::with_capacity(moves.len()),
        arriving: HashMap::with_capacity(moves.len() + new.len()),
        known: HashMap::new(),
    };
    let refuse = |code, path: &Path| ErrorInfo::new(code).at(shown(path));
    for (index, key) in from.iter().enumerate() {
        if *world.leaving.entry(key).or_insert(index) != index {
            errors.push(refuse(ErrorCode::InvalidRequest, &moves[index].from));
        }
    }
    world
        .arriving
        .extend(new.iter().map(|key| (key.as_slice(), Arrival::New)));
    for (index, key) in to.iter().enumerate() {
        let error = refuse(ErrorCode::AlreadyExists, &moves[index].from);
        match world.arriving.get_mut(key.as_slice()) {
            None => {
                world
                    .arriving
                    .insert(key, Arrival::Move { index, only: true });
            }
            Some(Arrival::New) => errors.push(error),
            Some(Arrival::Move { index: first, only }) => {
                if std::mem::take(only) {
                    errors.push(refuse(ErrorCode::AlreadyExists, &moves[*first].from));
                }
                errors.push(error);
            }
        }
    }
    for (index, relocation) in moves.iter().enumerate() {
        if let Some(left) = world.left_above(&to[index]) {
            errors.push(if world.returns_to(index, left) {
                refuse(ErrorCode::Unsupported, &relocation.from)
            } else {
                missing_folder(&relocation.to)
            });
        }
    }
    for (path, key) in creates.iter().zip(&new) {
        if world.left_above(key).is_some() {
            errors.push(missing_folder(path));
        }
    }
    errors
}

fn missing_folder(path: &Path) -> ErrorInfo {
    let folder = path.parent().map_or_else(PathBuf::new, Path::to_owned);
    ErrorInfo::new(ErrorCode::NotFound).at(shown(&folder))
}

#[derive(Clone, Copy)]
enum Arrival {
    New,
    /// `only` as long as no other one wants the name.
    Move {
        index: usize,
        only: bool,
    },
}

/// All paths as keys.
struct World<'a> {
    from: &'a [Vec<u16>],
    to: &'a [Vec<u16>],
    leaving: HashMap<&'a [u16], usize>,
    arriving: HashMap<&'a [u16], Arrival>,
    /// By folder; many items have the same.
    known: HashMap<&'a [u16], Option<usize>>,
}

impl<'a> World<'a> {
    /// The move because of which the folder of a new path will not be there.
    fn left_above(&mut self, path: &'a [u16]) -> Option<usize> {
        let folder = folders(path).next()?;
        if let Some(known) = self.known.get(folder) {
            return *known;
        }
        let left = self.left(folder);
        self.known.insert(folder, left);
        left
    }

    fn left(&self, folder: &[u16]) -> Option<usize> {
        fn line(path: &[u16]) -> impl Iterator<Item = &[u16]> {
            std::iter::once(path).chain(folders(path))
        }
        for above in line(folder) {
            match self.arriving.get(above) {
                None => {}
                Some(Arrival::New) => return None,
                Some(Arrival::Move { index, .. }) => {
                    // The rest of the path came along, unless it left before.
                    let from = &self.from[*index];
                    let before = [from, &folder[above.len()..]].concat();
                    let mut inside = line(&before).take_while(|path| path.len() > from.len());
                    return inside.find_map(|path| self.leaving.get(path)).copied();
                }
            }
        }
        line(folder)
            .find_map(|path| self.leaving.get(path))
            .copied()
    }

    /// Whether an item would be inside the one that left, and that one inside the first.
    fn returns_to(&mut self, index: usize, mut left: usize) -> bool {
        let to = self.to;
        for _ in 0..self.from.len().min(1000) {
            if left == index {
                return true;
            }
            match self.left_above(&to[left]) {
                Some(next) => left = next,
                None => return false,
            }
        }
        false
    }
}
