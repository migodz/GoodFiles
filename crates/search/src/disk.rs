//! What the index needs from the file system and from Windows. Paths come and go as text, see
//! `gf_contracts::path`.

#[cfg(not(windows))]
mod portable;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
use portable as system;
#[cfg(windows)]
use windows as system;

pub use system::{
    Watch, can_watch, default_folders, identity, idle_in_front, is_remote, on_battery, work,
    work_quietly,
};

use crate::paths;
use crate::store::flags;
use gf_contracts::{TimestampMs, path_from_text, path_text};
use gf_matcher::{Fingerprint, Name};
use std::fs::Metadata;
use std::io::Result;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// An item as it was found in a folder.
#[derive(Debug, Clone)]
pub struct Found {
    pub name: String,
    pub fingerprint: Fingerprint,
    pub folder: bool,
    /// See `store::flags`.
    pub flags: u8,
    pub size: u64,
    pub modified_ms: Option<TimestampMs>,
}

/// What all processors together have done since some moment.
#[derive(Debug, Clone, Copy, Default)]
pub struct Work {
    /// If there had been something to do all the time.
    pub possible: Duration,
    /// For other processes than this one.
    pub others: Duration,
}

/// Paths are relative to the watched folder.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Change {
    /// New, or its contents or properties changed.
    Touched(String),
    Gone(String),
    Renamed {
        from: String,
        to: String,
    },
    /// There were more changes than Windows could keep.
    Lost,
    /// The folder cannot be watched any more, for example because its drive is gone.
    Ended,
}

impl Found {
    /// `scratch` saves memory from being allocated for each item.
    fn new(name: String, metadata: &Metadata, scratch: &mut Name) -> Self {
        scratch.set(&name);
        let modified = metadata.modified().ok().and_then(milliseconds);
        let (folder, own) = system::properties(metadata, &name);
        let link = if metadata.is_symlink() {
            flags::LINK
        } else {
            0
        };
        Self {
            fingerprint: scratch.fingerprint(),
            name,
            folder,
            flags: own | link,
            size: metadata.len(),
            modified_ms: modified,
        }
    }
}

fn milliseconds(time: SystemTime) -> Option<TimestampMs> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

/// Reads a folder. An item that disappears meanwhile is left out. When this fails, some items
/// may have been given to `each` already.
pub fn read_folder(path: &str, scratch: &mut Name, mut each: impl FnMut(Found)) -> Result<()> {
    for item in std::fs::read_dir(exact(path))? {
        let item = item?;
        if let Ok(metadata) = item.metadata() {
            each(Found::new(path_text(item.file_name()), &metadata, scratch));
        }
    }
    Ok(())
}

/// Reads the properties of one item.
pub fn read_item(path: &str, name: &str, scratch: &mut Name) -> Result<Found> {
    let metadata = std::fs::symlink_metadata(exact(path))?;
    Ok(Found::new(name.to_owned(), &metadata, scratch))
}

/// The path in the form that Windows takes literally: of any length, and with names that end
/// with a dot or a space.
pub fn exact(path: &str) -> PathBuf {
    if cfg!(windows) && !path.starts_with(r"\\?\") {
        if let Some(share) = path.strip_prefix(r"\\") {
            return path_from_text(&format!(r"\\?\UNC\{share}"));
        }
        return path_from_text(&format!(r"\\?\{path}"));
    }
    path_from_text(path)
}

/// The path of a folder without links and short names, as `paths::absolute` writes it.
pub fn real(path: &str) -> Option<String> {
    let there = std::fs::canonicalize(exact(path)).ok()?;
    paths::absolute(&path_text(there))
}

/// Turns what Windows writes about changes into [`Change`]s.
#[cfg(any(windows, test))]
#[derive(Default)]
struct Changes {
    /// The old name of an item; the new one follows, possibly at the next call.
    renamed: Option<String>,
}

#[cfg(any(windows, test))]
impl Changes {
    /// `bytes` holds `FILE_NOTIFY_INFORMATION` entries.
    fn read(&mut self, mut bytes: &[u8], each: &mut impl FnMut(Change)) {
        loop {
            let number = |at: usize| {
                let bytes = bytes.get(at..at + 4)?.try_into().ok()?;
                Some(u32::from_le_bytes(bytes))
            };
            let (Some(next), Some(action), Some(length)) = (number(0), number(4), number(8)) else {
                return;
            };
            let Some(name) = bytes.get(12..12 + length as usize) else {
                return;
            };
            let units = name.as_chunks().0.iter();
            let units: Vec<u16> = units.map(|&unit| u16::from_le_bytes(unit)).collect();
            self.add(action, system::text(&units), each);
            if next == 0 {
                return;
            }
            bytes = bytes.get(next as usize..).unwrap_or_default();
        }
    }

    fn add(&mut self, action: u32, name: String, each: &mut impl FnMut(Change)) {
        const REMOVED: u32 = 2;
        const OLD_NAME: u32 = 4;
        const NEW_NAME: u32 = 5;
        let from = self.renamed.take();
        match (action, from) {
            (NEW_NAME, Some(from)) => each(Change::Renamed { from, to: name }),
            (action, from) => {
                if let Some(from) = from {
                    each(Change::Gone(from));
                }
                match action {
                    REMOVED => each(Change::Gone(name)),
                    OLD_NAME => self.renamed = Some(name),
                    _ => each(Change::Touched(name)),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(list: &[(u32, &str)]) -> Vec<u8> {
        let mut bytes = vec![];
        for (at, (action, name)) in list.iter().enumerate() {
            let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let size = (12 + name.len()).next_multiple_of(4);
            let next = if at + 1 == list.len() { 0 } else { size };
            let start = bytes.len();
            for number in [next as u32, *action, name.len() as u32] {
                bytes.extend(number.to_le_bytes());
            }
            bytes.extend(name);
            bytes.resize(start + size, 0);
        }
        bytes
    }

    #[test]
    fn a_rename_is_one_change_also_when_its_halves_arrive_apart() {
        let mut changes = Changes::default();
        let mut seen = vec![];
        for list in [
            &[(1, "新建"), (4, "a.txt"), (5, "b.txt"), (3, "b.txt")][..],
            &[(2, "旧"), (4, "c")],
            &[(5, "d"), (4, "e")],
            &[(1, "f")],
        ] {
            changes.read(&entries(list), &mut |change| seen.push(change));
        }
        let touched = |name: &str| Change::Touched(name.into());
        let gone = |name: &str| Change::Gone(name.into());
        let renamed = |from: &str, to: &str| Change::Renamed {
            from: from.into(),
            to: to.into(),
        };
        assert_eq!(
            seen,
            [
                touched("新建"),
                renamed("a.txt", "b.txt"),
                touched("b.txt"),
                gone("旧"),
                renamed("c", "d"),
                gone("e"),
                touched("f"),
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn own_work_is_not_that_of_others() {
        let before = work().unwrap();
        let until = std::time::Instant::now() + Duration::from_millis(500);
        while std::time::Instant::now() < until {}
        let after = work().unwrap();
        let possible = after.possible - before.possible;
        assert!(possible > Duration::from_millis(300), "{possible:?}");
        // At least most of one processor was busy here.
        let others = after.others.saturating_sub(before.others);
        assert!(
            others + Duration::from_millis(300) < possible,
            "{others:?} {possible:?}"
        );
    }

    #[test]
    fn what_is_cut_off_is_not_read() {
        let bytes = entries(&[(1, "a.txt"), (1, "b.txt")]);
        // The last two bytes are padding.
        for length in 0..bytes.len() - 2 {
            let mut seen = 0;
            Changes::default().read(&bytes[..length], &mut |_| seen += 1);
            assert!(seen < 2, "{length}");
        }
    }
}
