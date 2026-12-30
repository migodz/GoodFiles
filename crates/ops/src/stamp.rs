//! Recognises an item by names, sizes and dates, see [`Stamp`].

use crate::disk::{Disk, Facts, ItemKind};
use crate::effects::Stamp;
use crate::names::{SLASH, key, wide};
use crate::paths::failed;
use gf_runtime::Result;
use std::collections::HashSet;
use std::path::Path;

impl Stamp {
    /// Share of one item; `below` is its path inside the item that the stamp is for, empty for
    /// that item itself.
    pub fn of(below: &Path, facts: &Facts) -> Self {
        let mut hash = Fnv::default();
        for part in below {
            for unit in wide(part) {
                hash.add(&unit.to_le_bytes());
            }
            // Cannot be part of a name.
            hash.add(&u16::from(b'\\').to_le_bytes());
        }
        let (kind, size, modified) = match facts.kind {
            ItemKind::Folder => (0, 0, 0),
            ItemKind::File => (1, facts.size, facts.modified),
            ItemKind::Link { .. } => (2, facts.size, facts.modified),
        };
        hash.add(&[kind]);
        hash.add(&size.to_le_bytes());
        hash.add(&modified.to_le_bytes());
        Self {
            items: 1,
            bytes: size,
            digest: hash.0,
        }
    }

    /// Of a folder in which nothing is.
    pub fn empty_folder() -> Self {
        let folder = Facts {
            kind: ItemKind::Folder,
            size: 0,
            modified: 0,
            created: 0,
            attributes: 0,
            id: None,
        };
        Self::of(Path::new(""), &folder)
    }

    pub fn add(&mut self, other: Self) {
        self.items += other.items;
        self.bytes += other.bytes;
        self.digest = self.digest.wrapping_add(other.digest);
    }
}

/// Items between two calls of `check`.
const PIECE: usize = 4096;

/// Stamp of what is on the disk now, folders with everything inside. `check` runs between two
/// folders and after some thousand items; an error from it ends the reading.
pub fn stamp_of(
    disk: &dyn Disk,
    path: &Path,
    check: &mut dyn FnMut() -> Result<()>,
) -> Result<Stamp> {
    stamp_without(disk, path, &HashSet::new(), check)
}

/// Like [`stamp_of`], without the items inside whose paths have one of the keys in `others`,
/// and without everything below those. An operation records what it brought into a folder
/// on its own, so the folder does not count it.
pub fn stamp_without(
    disk: &dyn Disk,
    path: &Path,
    others: &HashSet<Vec<u16>>,
    check: &mut dyn FnMut() -> Result<()>,
) -> Result<Stamp> {
    let own = key(path.as_os_str());
    let below = |other: &Vec<u16>| {
        let rest = other.strip_prefix(own.as_slice());
        rest.is_some_and(|rest| rest.first() == Some(&SLASH))
    };
    // Mostly there are none, and then the paths need not be compared.
    let compare = others.iter().any(below);
    let facts = disk.facts(path).map_err(|e| failed(&e, path))?;
    let mut stamp = Stamp::of(Path::new(""), &facts);
    let mut folders = vec![];
    if facts.is_folder() {
        folders.push(path.to_owned());
    }
    while let Some(folder) = folders.pop() {
        check()?;
        let items = disk.list(&folder).map_err(|e| failed(&e, &folder))?;
        for (number, (name, facts)) in items.into_iter().enumerate() {
            if number % PIECE == PIECE - 1 {
                check()?;
            }
            let item = folder.join(name);
            if compare && others.contains(&key(item.as_os_str())) {
                continue;
            }
            stamp.add(Stamp::of(item.strip_prefix(path).unwrap_or(&item), &facts));
            if facts.is_folder() {
                folders.push(item);
            }
        }
    }
    Ok(stamp)
}

/// FNV-1a with 128 bits: short, and the same in every version of the application.
struct Fnv(u128);

impl Default for Fnv {
    fn default() -> Self {
        Self(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d)
    }
}

impl Fnv {
    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u128::from(*byte)).wrapping_mul(0x0100_0000_0000_0000_0000_013b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_the_published_one() {
        let hash = |text: &str| {
            let mut hash = Fnv::default();
            hash.add(text.as_bytes());
            hash.0
        };
        assert_eq!(hash(""), 0x6c62272e07bb014262b821756295c58d);
        assert_eq!(hash("a"), 0xd228cb696f1a8caf78912b704e4a8964);
    }

    #[test]
    fn reading_a_large_folder_can_be_cancelled() {
        let folder = std::env::temp_dir().join(format!("gf-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        for number in 0..PIECE + 1 {
            std::fs::write(folder.join(number.to_string()), "").unwrap();
        }
        let mut calls = 0;
        let mut check = || {
            calls += 1;
            if calls == 2 {
                return Err(gf_contracts::ErrorCode::Cancelled.into());
            }
            Ok(())
        };
        let result = stamp_of(&*crate::disk::system(), &folder, &mut check);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(result.unwrap_err().code, gf_contracts::ErrorCode::Cancelled);
    }

    #[test]
    fn every_change_that_matters_changes_the_stamp() {
        let file = Facts {
            kind: ItemKind::File,
            size: 5,
            modified: 7,
            created: 1,
            attributes: 0,
            id: None,
        };
        let stamp = |below: &str, facts| Stamp::of(Path::new(below), &facts);
        let first = stamp("a/b", file);
        assert_eq!(first, stamp("a/b", Facts { created: 2, ..file }));
        assert_ne!(first, stamp("ab", file));
        assert_ne!(first, stamp("a/b", Facts { size: 6, ..file }));
        let later = Facts {
            modified: 8,
            ..file
        };
        assert_ne!(first, stamp("a/b", later));
        let folder = Facts {
            kind: ItemKind::Folder,
            ..file
        };
        assert_ne!(first.digest, stamp("a/b", folder).digest);
    }
}
