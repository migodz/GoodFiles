//! The recycle bin.
//!
//! Windows keeps a deleted item in a folder of its drive, `$Recycle.Bin\<user>`: the item
//! itself as `$R…`, and a small file `$I…` with the same ending that says where it came from.
//! An item is put there by the shell, because only the shell knows the settings and limits of
//! the bin. The `$R…` path identifies it from then on.

use gf_contracts::ops::RecycleScope;
use gf_runtime::Result;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recycled {
    /// Exact path of the item in the recycle bin.
    pub place: PathBuf,
    pub original: PathBuf,
    pub folder: bool,
    /// Of everything inside, for a folder.
    pub size: u64,
    /// Units of 100 ns since 1601.
    pub deleted: i64,
}

/// Settings of the recycle bin of one drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Otherwise Windows deletes at once.
    pub enabled: bool,
    /// Size of the largest item that fits. `None` when nobody knows.
    pub capacity: Option<u64>,
}

mod bins;
mod order;
mod records;
mod watch;

#[cfg(windows)]
mod drives;
#[cfg(not(windows))]
mod elsewhere;
#[cfg(windows)]
mod windows_only;

pub use bins::Bins;
#[cfg(not(windows))]
pub use elsewhere::{System, forget, limit, original, place, refresh, user};
pub use records::{Record, delete, listed, read_listed};
#[cfg(windows)]
pub use {
    drives::System,
    windows_only::{forget, latest, limit, original, place, recycle, refresh, unrecycle, user},
};

/// Name of the folder in which each drive keeps its recycle bin.
const BIN: &str = "$Recycle.Bin";

/// The drives whose bins are meant. Fails with `notFound` when the one that was named has none.
pub fn choose(scope: &RecycleScope) -> Result<Vec<PathBuf>> {
    bins::choose(&bins::Drives::roots(&System), scope)
}

/// Whether a path leads into the recycle bin of a drive, or to that folder itself. What is
/// there can only be restored or deleted for good: every other operation would separate an item
/// from its record.
pub fn is_inside(path: &Path) -> bool {
    path.iter().any(|name| name.eq_ignore_ascii_case(BIN))
}

/// Contents of an `$I…` file: size, time of deletion and original path. `None` when it is
/// damaged or of an unknown version.
fn origin(bytes: &[u8]) -> Option<(u64, i64, Vec<u16>)> {
    let number = |at: usize| Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?));
    let name = match number(0)? {
        // Up to Windows 8.1: a field of fixed length.
        1 => bytes.get(24..24 + 520)?,
        // Since Windows 10: the length, with the zero at the end, and the text.
        2 => {
            let length = u32::from_le_bytes(bytes.get(24..28)?.try_into().ok()?);
            let end = usize::try_from(length)
                .ok()?
                .checked_mul(2)?
                .checked_add(28)?;
            bytes.get(28..end)?
        }
        _ => return None,
    };
    let (units, _) = name.as_chunks::<2>();
    let mut units: Vec<u16> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
    units.truncate(units.iter().position(|unit| *unit == 0)?);
    let deleted = i64::try_from(number(16)?).ok()?;
    (!units.is_empty()).then_some((number(8)?, deleted, units))
}

/// Root of the drive when the exact path names an item that lies directly in the recycle bin
/// of this user. Drives without users, such as memory sticks, have no folder for each.
fn root_of_place<'a>(path: &'a str, user: &str) -> Option<&'a str> {
    let is = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let (folder, name) = path.rsplit_once('\\')?;
    if name.len() < 3 || !name.get(..2).is_some_and(|start| is(start, "$R")) || name.contains(':') {
        return None;
    }
    let (above, last) = folder.rsplit_once('\\')?;
    let (root, bin) = if is(last, user) {
        above.rsplit_once('\\')?
    } else {
        (above, last)
    };
    is(bin, BIN).then_some(root)
}

/// `$I…` that belongs to `$R…`.
fn record_of(place: &Path) -> Option<PathBuf> {
    // The rest is made of random letters and the original extension.
    let name = place.file_name()?.to_str()?;
    Some(place.with_file_name(format!("$I{}", name.get(2..)?)))
}

/// The contents of the record that belongs to an item in the bin.
pub fn record(place: &Path) -> Option<Vec<u8>> {
    std::fs::read(record_of(place)?).ok()
}

/// Writes a record again if it is gone, for an item that is back in the bin.
pub fn remember(place: &Path, record: Option<&[u8]>) {
    if let Some((path, record)) = record_of(place).zip(record)
        && let Ok(mut file) = std::fs::File::create_new(path)
    {
        let _ = std::io::Write::write_all(&mut file, record);
    }
}

/// When an item in the bin was deleted, in units of 100 ns since 1601.
pub fn deleted(place: &Path) -> Option<i64> {
    Some(origin(&record(place)?)?.1)
}

#[cfg(test)]
pub mod bins_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn record(version: u64, length: Option<u32>, name: &str, field: usize) -> Vec<u8> {
        let mut bytes = version.to_le_bytes().to_vec();
        bytes.extend(12345u64.to_le_bytes());
        bytes.extend(133_800_000_000_000_000u64.to_le_bytes());
        bytes.extend(length.into_iter().flat_map(u32::to_le_bytes));
        bytes.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        bytes.resize(bytes.len() + field, 0);
        bytes
    }

    #[test]
    fn records_of_all_windows_versions_are_read() {
        let name = r"C:\工作\报告.docx";
        let units: Vec<u16> = name.encode_utf16().collect();
        let wanted = Some((12345, 133_800_000_000_000_000, units.clone()));
        let old = record(1, None, name, 520 - units.len() * 2);
        assert_eq!(old.len(), 544);
        assert_eq!(origin(&old), wanted);
        let length = units.len() as u32 + 1;
        assert_eq!(origin(&record(2, Some(length), name, 2)), wanted);
    }

    #[test]
    fn damaged_records_are_passed_over() {
        let good = record(2, Some(5), r"C:\a", 2);
        assert!(origin(&good).is_some());
        for end in 0..good.len() {
            assert_eq!(origin(&good[..end]), None, "{end}");
        }
        assert_eq!(origin(&record(3, Some(5), r"C:\a", 2)), None);
        assert_eq!(origin(&record(2, Some(u32::MAX), r"C:\a", 2)), None);
        assert_eq!(origin(&record(2, Some(1), "", 2)), None);
        // Without the zero at the end.
        assert_eq!(origin(&record(2, Some(4), r"C:\a", 0)), None);
    }

    #[test]
    fn only_items_directly_in_the_own_bin_are_recognised() {
        let user = "S-1-5-21-1-2-3-1001";
        for (path, root) in [
            (
                r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001\$RABC.txt",
                r"\\?\C:",
            ),
            (r"\\?\e:\$RECYCLE.BIN\$R1", r"\\?\e:"),
        ] {
            assert_eq!(root_of_place(path, user), Some(root), "{path}");
        }
        for path in [
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001",
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1002\$RABC.txt",
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001\$IABC.txt",
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001\$R",
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001\$RABC\inside.txt",
            r"\\?\C:\$Recycle.Bin\S-1-5-21-1-2-3-1001\$RABC:stream",
            r"\\?\C:\Users\$RABC.txt",
            r"\\?\C:\$RABC.txt",
            "",
        ] {
            assert_eq!(root_of_place(path, user), None, "{path}");
        }
    }

    #[test]
    fn an_item_and_its_record_have_the_same_ending() {
        let place = Path::new("/bin/$RAB12.txt");
        assert_eq!(record_of(place).unwrap(), Path::new("/bin/$IAB12.txt"));
    }
}
