//! What is in a folder, read in big pieces. Asking every file by itself takes about a hundred
//! times as long.

use crate::native::{Handle, verbatim};
use gf_runtime::{CancelToken, Result};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::ops::ControlFlow;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES,
    ERROR_NOT_SUPPORTED,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FileIdBothDirectoryInfo,
    GetFileInformationByHandleEx,
};

/// An item as its folder knows it. For a file with several names, sizes and times can be those
/// of the last change that was made under this name.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub name: OsString,
    pub attributes: u32,
    pub folder: bool,
    /// Points somewhere else, so that its contents are not here. Files of cloud services, and
    /// compressed or deduplicated ones, have reparse points too, but are where they seem.
    pub link: bool,
    pub size: u64,
    /// `None` when the file system does not say.
    pub allocated: Option<u64>,
    /// The same for all names of a file. `None` when the file system does not say.
    pub number: Option<u64>,
    /// In units of 100 ns since 1601.
    pub times: Times,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Times {
    pub created: u64,
    pub modified: u64,
    pub accessed: u64,
}

impl Entry {
    pub fn new(attributes: u32, tag: u32) -> Self {
        /// Bit of the tags that stand for another place.
        const SURROGATE: u32 = 0x2000_0000;
        let reparse = attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
        Self {
            attributes,
            folder: attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
            link: reparse && tag & SURROGATE != 0,
            ..Self::default()
        }
    }
}

/// Aligned as the entries need it. One read brings hundreds of them.
#[repr(align(8))]
struct Buffer([u8; 64 * 1024]);

/// Ends early when `cancel` is set or `found` breaks off.
pub fn entries(
    folder: &Path,
    cancel: &CancelToken,
    mut found: impl FnMut(Entry) -> ControlFlow<()>,
) -> windows::core::Result<()> {
    let handle = Handle::open(
        &verbatim(folder),
        FILE_LIST_DIRECTORY.0,
        FILE_FLAG_BACKUP_SEMANTICS,
    )?;
    let mut buffer = Box::new(Buffer([0; 64 * 1024]));
    let mut first = true;
    while !cancel.is_cancelled() {
        // SAFETY: the buffer lives until the call returns and has the size that is given.
        let read = unsafe {
            GetFileInformationByHandleEx(
                handle.0,
                FileIdBothDirectoryInfo,
                (&raw mut buffer.0).cast(),
                buffer.0.len() as u32,
            )
        };
        match read {
            Err(end) if end.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
            // An empty root has no entries at all, not even for itself.
            Err(end) if first && end.code() == ERROR_FILE_NOT_FOUND.to_hresult() => break,
            Err(unknown)
                if first
                    && [
                        ERROR_INVALID_PARAMETER,
                        ERROR_NOT_SUPPORTED,
                        ERROR_INVALID_FUNCTION,
                    ]
                    .iter()
                    .any(|code| unknown.code() == code.to_hresult()) =>
            {
                return simple_entries(folder, cancel, found);
            }
            Err(error) => return Err(error),
            Ok(()) => {}
        }
        first = false;
        if each_entry(&buffer.0, &mut found).is_break() {
            break;
        }
    }
    Ok(())
}

/// Reads the entries that Windows has written into the buffer.
fn each_entry(buffer: &[u8], found: &mut impl FnMut(Entry) -> ControlFlow<()>) -> ControlFlow<()> {
    use std::mem::offset_of;
    const NAME: usize = offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
    let mut at = 0;
    while let Some(entry) = buffer.get(at..).filter(|rest| rest.len() >= NAME) {
        let u32_at = |offset: usize| {
            let bytes = entry[offset..offset + 4].try_into().unwrap_or_default();
            u32::from_le_bytes(bytes)
        };
        let i64_at = |offset: usize| {
            let bytes = entry[offset..offset + 8].try_into().unwrap_or_default();
            i64::from_le_bytes(bytes)
        };
        let size_at = |offset: usize| i64_at(offset).max(0).cast_unsigned();
        let length = u32_at(offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength)) as usize;
        let Some(name) = entry.get(NAME..NAME + length) else {
            break;
        };
        let units = name.as_chunks::<2>().0.iter();
        let name: Vec<u16> = units.map(|unit| u16::from_le_bytes(*unit)).collect();
        if name != [46] && name != [46, 46] {
            let number = i64_at(offset_of!(FILE_ID_BOTH_DIR_INFO, FileId)).cast_unsigned();
            found(Entry {
                name: OsString::from_wide(&name),
                size: size_at(offset_of!(FILE_ID_BOTH_DIR_INFO, EndOfFile)),
                allocated: Some(size_at(offset_of!(FILE_ID_BOTH_DIR_INFO, AllocationSize))),
                // The highest one stands for a number that does not fit.
                number: (number != 0 && number != u64::MAX).then_some(number),
                times: Times {
                    created: size_at(offset_of!(FILE_ID_BOTH_DIR_INFO, CreationTime)),
                    modified: size_at(offset_of!(FILE_ID_BOTH_DIR_INFO, LastWriteTime)),
                    accessed: size_at(offset_of!(FILE_ID_BOTH_DIR_INFO, LastAccessTime)),
                },
                ..Entry::new(
                    u32_at(offset_of!(FILE_ID_BOTH_DIR_INFO, FileAttributes)),
                    // Holds the tag when there is a reparse point.
                    u32_at(offset_of!(FILE_ID_BOTH_DIR_INFO, EaSize)),
                )
            })?;
        }
        match u32_at(0) {
            0 => break,
            next => at += next as usize,
        }
    }
    ControlFlow::Continue(())
}

/// Items of one folder from which on the folder is read instead of the items.
const TOGETHER: usize = 16;
/// Reading an item takes as long as reading this many entries of a folder. A few items in a
/// very large folder are therefore asked themselves in the end.
const ENTRIES: usize = 64;

/// Reads folders that hold many of the items, and answers with the items that this does not
/// find: the few of other folders, those that are gone, and those written in another way.
pub fn in_folders<'a>(
    paths: &'a [PathBuf],
    stop: &CancelToken,
    mut found: impl FnMut(&Path, Entry) -> ControlFlow<()>,
) -> Result<ControlFlow<(), Vec<&'a Path>>> {
    let mut folders: HashMap<&Path, HashMap<&OsStr, &Path>> = HashMap::new();
    let mut alone: Vec<&Path> = Vec::new();
    for path in paths {
        stop.check()?;
        match (path.parent(), path.file_name()) {
            (Some(folder), Some(name)) => {
                folders.entry(folder).or_default().insert(name, path);
            }
            _ => alone.push(path),
        }
    }
    for (folder, mut wanted) in folders {
        if wanted.len() >= TOGETHER {
            let mut left = wanted.len() * ENTRIES;
            let mut enough = false;
            // An error shows again when the items are asked themselves.
            let _ = entries(folder, stop, |entry| {
                left -= 1;
                if let Some(path) = wanted.remove(entry.name.as_os_str()) {
                    enough = found(path, entry).is_break();
                }
                if enough || left == 0 || wanted.is_empty() || stop.is_cancelled() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            });
            stop.check()?;
            if enough {
                return Ok(ControlFlow::Break(()));
            }
        }
        alone.extend(wanted.into_values());
    }
    Ok(ControlFlow::Continue(alone))
}

/// For servers and file systems that know no other way.
fn simple_entries(
    folder: &Path,
    cancel: &CancelToken,
    mut found: impl FnMut(Entry) -> ControlFlow<()>,
) -> windows::core::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        if cancel.is_cancelled() {
            break;
        }
        let entry = entry?;
        let metadata = entry.metadata()?;
        // Without the tag, a reparse point may lead anywhere.
        let tag = if metadata.is_symlink() { u32::MAX } else { 0 };
        let next = found(Entry {
            name: entry.file_name(),
            size: metadata.file_size(),
            times: Times {
                created: metadata.creation_time(),
                modified: metadata.last_write_time(),
                accessed: metadata.last_access_time(),
            },
            ..Entry::new(metadata.file_attributes(), tag)
        });
        if next.is_break() {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    type Reader = fn(
        &Path,
        &CancelToken,
        &mut dyn FnMut(Entry) -> ControlFlow<()>,
    ) -> windows::core::Result<()>;
    const BOTH: [Reader; 2] = [
        |folder, cancel, found| entries(folder, cancel, found),
        |folder, cancel, found| simple_entries(folder, cancel, found),
    ];

    #[test]
    fn a_folder_knows_what_its_files_say() {
        let folder = Folder::new("folder");
        folder.file("说明.txt", b"12345");
        folder.file("资料\\a.txt", b"");
        // More than one read brings.
        let many = 1500;
        for number in 0..many {
            folder.file(&format!("{number} {}.txt", "很长的名称".repeat(5)), b"");
        }
        for reader in BOTH {
            let mut found = HashMap::new();
            reader(folder.path(), &CancelToken::new(), &mut |entry| {
                assert!(found.insert(entry.name.clone(), entry).is_none());
                ControlFlow::Continue(())
            })
            .unwrap();
            assert_eq!(found.len(), many + 2);
            let file = &found[&OsString::from("说明.txt")];
            assert!((file.size, file.folder, file.link) == (5, false, false));
            let itself = std::fs::metadata(folder.path().join("说明.txt")).unwrap();
            assert_eq!(file.times.modified, itself.last_write_time());
            assert_eq!(file.times.created, itself.creation_time());
            assert_eq!(file.attributes, itself.file_attributes());
            assert!(found[&OsString::from("资料")].folder);
        }
    }

    #[test]
    fn reading_stops_when_it_is_told_to() {
        let folder = Folder::new("folder-stop");
        for name in ["a", "b", "c"] {
            folder.file(name, b"");
        }
        for reader in BOTH {
            let mut seen = 0;
            let mut break_off = |_| {
                seen += 1;
                ControlFlow::Break(())
            };
            reader(folder.path(), &CancelToken::new(), &mut break_off).unwrap();
            let stopped = CancelToken::new();
            stopped.cancel();
            reader(folder.path(), &stopped, &mut break_off).unwrap();
            assert_eq!(seen, 1);
        }
        let gone = entries(&folder.path().join("d"), &CancelToken::new(), |_| {
            ControlFlow::Continue(())
        });
        assert_eq!(gone.unwrap_err().code(), ERROR_FILE_NOT_FOUND.to_hresult());
    }

    #[test]
    fn a_link_is_told_from_other_reparse_points() {
        const JUNCTION: u32 = 0xA000_0003;
        const CLOUD: u32 = 0x9000_001A;
        let attributes = FILE_ATTRIBUTE_DIRECTORY.0 | FILE_ATTRIBUTE_REPARSE_POINT.0;
        assert!(Entry::new(attributes, JUNCTION).link);
        assert!(!Entry::new(attributes, CLOUD).link);
        // Without a reparse point the field is the size of extended attributes.
        assert!(!Entry::new(FILE_ATTRIBUTE_DIRECTORY.0, JUNCTION).link);
    }

    #[test]
    fn a_large_folder_is_not_read_to_its_end_for_a_few_items() {
        let folder = Folder::new("folder-large");
        let paths: Vec<_> = (0..TOGETHER)
            .map(|number| folder.path().join(format!("没有 {number}")))
            .collect();
        for number in 0..TOGETHER * ENTRIES + 100 {
            folder.file(&number.to_string(), b"");
        }
        let others = in_folders(&paths, &CancelToken::new(), |_, _| unreachable!());
        assert!(matches!(others, Ok(ControlFlow::Continue(others)) if others.len() == TOGETHER));
    }
}
