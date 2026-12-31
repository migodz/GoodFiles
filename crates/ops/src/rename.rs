//! Gives items new names, any number of them at once.

use crate::arrange::{Arrange, Relocation};
use crate::disk::Disk;
use crate::look::Look;
use crate::names::{self, key};
use crate::paths::{item, shown};
use gf_contracts::{ErrorCode, ErrorInfo};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// `changes` are exact paths and the new names. Names can be exchanged, and a folder can get
/// a new name together with items inside.
pub fn rename(changes: Vec<(PathBuf, String)>) -> Arrange {
    let mut names: HashMap<Vec<u16>, String> = HashMap::with_capacity(changes.len());
    let mut refused = vec![];
    let mut paths = Vec::with_capacity(changes.len());
    for (path, name) in changes {
        let checked = if path.file_name().is_none() {
            // A drive.
            Err(ErrorInfo::new(ErrorCode::InvalidRequest))
        } else if path.file_name().is_some_and(|old| old == &*name) {
            continue;
        } else {
            names::check(&name)
        };
        if let Err(error) = checked {
            refused.push(error.at(shown(&path)));
        } else {
            // A second name for the same item is refused later.
            names.entry(key(path.as_os_str())).or_insert(name);
            paths.push(path);
        }
    }
    // Mostly all items are in the same few folders.
    let mut folders: HashMap<PathBuf, PathBuf> = HashMap::new();
    let mut moves = Vec::with_capacity(paths.len());
    for from in paths {
        let folder = from.parent().unwrap_or(&from);
        if !folders.contains_key(folder) {
            folders.insert(folder.to_owned(), finally(folder, &names));
        }
        let to = folders[folder].join(&names[&key(from.as_os_str())]);
        moves.push(Relocation { from, to });
    }
    let mut arrange = Arrange::new(vec![], moves, false);
    refused.into_iter().for_each(|error| arrange.refuse(error));
    arrange
}

/// The path of a folder after all changes.
fn finally(folder: &Path, names: &HashMap<Vec<u16>, String>) -> PathBuf {
    let (Some(above), Some(name)) = (folder.parent(), folder.file_name()) else {
        return folder.to_owned();
    };
    let above = finally(above, names);
    match names.get(&key(folder.as_os_str())) {
        Some(name) => above.join(name),
        None => above.join(name),
    }
}

/// Says for each change whether the new name is possible, without changing anything: valid,
/// different from the other new ones, and not that of an item that keeps its name.
pub fn check(changes: &[(PathBuf, String)], disk: &dyn Disk) -> Vec<Option<ErrorInfo>> {
    let new: Vec<PathBuf> = changes
        .iter()
        .map(|(path, name)| item(path.parent().unwrap_or(path), name))
        .collect();
    let old_key = |index: usize| key(changes[index].0.as_os_str());
    let keys: Vec<Vec<u16>> = new.iter().map(|path| key(path.as_os_str())).collect();
    let mut wanted: HashMap<&[u16], u32> = HashMap::with_capacity(changes.len());
    for key in &keys {
        *wanted.entry(key).or_default() += 1;
    }
    let leaves = (0..changes.len()).filter(|index| old_key(*index) != keys[*index]);
    let leaving: HashSet<Vec<u16>> = leaves.map(old_key).collect();
    let mut look = Look::new(disk, new.iter().map(PathBuf::as_path));
    let mut problem = |index: usize| {
        let (old, name) = &changes[index];
        if old.file_name().is_none() {
            return Some(ErrorCode::InvalidRequest);
        }
        if old.file_name().is_some_and(|old| old == &**name) {
            return None;
        }
        if let Err(error) = names::check(name) {
            return Some(error.code);
        }
        let key = &keys[index];
        let taken = wanted[key.as_slice()] > 1
            || (*key != old_key(index) && !leaving.contains(key) && look.is_taken(&new[index]));
        taken.then_some(ErrorCode::AlreadyExists)
    };
    (0..changes.len())
        .map(|index| Some(ErrorInfo::new(problem(index)?).at(shown(&new[index]))))
        .collect()
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::disk::portable::Portable;
    use std::fs;
    use std::time::{Duration, Instant};

    #[test]
    fn problems_are_found_before_anything_is_changed() {
        let folder = std::env::temp_dir().join(format!("gf-check-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for name in ["a", "b", "c", "taken"] {
            fs::write(folder.join(name), "").unwrap();
        }
        let problems = |changes: &[(&str, &str)]| -> Vec<Option<ErrorCode>> {
            let changes: Vec<_> = changes
                .iter()
                .map(|(old, new)| (folder.join(old), (*new).to_owned()))
                .collect();
            let found = check(&changes, &Portable::new(None));
            found.into_iter().map(|e| Some(e?.code)).collect()
        };
        use ErrorCode::{AlreadyExists, InvalidName};
        assert_eq!(problems(&[("a", "b"), ("b", "a"), ("c", "C")]), [None; 3]);
        assert_eq!(problems(&[("a", "taken")]), [Some(AlreadyExists)]);
        assert_eq!(
            problems(&[("a", "b"), ("b", "B")]),
            [Some(AlreadyExists); 2]
        );
        assert_eq!(
            problems(&[("a", "x"), ("b", "X"), ("c", "c?"), ("taken", "taken")]),
            [
                Some(AlreadyExists),
                Some(AlreadyExists),
                Some(InvalidName),
                None
            ]
        );
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn many_names_are_checked_quickly() {
        let folder = std::env::temp_dir().join(format!("gf-names-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let changes: Vec<_> = (0..100_000)
            .map(|i| (folder.join(format!("img{i}")), format!("img{}", i + 1)))
            .collect();
        let start = Instant::now();
        assert!(
            check(&changes, &Portable::new(None))
                .iter()
                .all(Option::is_none)
        );
        // Generous, because tests run without optimisation and beside each other.
        assert!(start.elapsed() < Duration::from_secs(60));
        fs::remove_dir_all(&folder).unwrap();
    }
}
