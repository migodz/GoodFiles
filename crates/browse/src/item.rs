//! What a directory entry is, without opening it.

use std::fs::DirEntry;

pub struct Facts {
    /// Links and junctions to folders are folders too.
    pub folder: bool,
    pub hidden: bool,
}

/// Nothing when the item has disappeared.
#[cfg(windows)]
pub fn facts(entry: &DirEntry) -> Option<Facts> {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN};
    let attributes = entry.metadata().ok()?.file_attributes();
    Some(Facts {
        folder: attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
        hidden: attributes & FILE_ATTRIBUTE_HIDDEN.0 != 0,
    })
}

#[cfg(not(windows))]
pub fn facts(entry: &DirEntry) -> Option<Facts> {
    let kind = entry.file_type().ok()?;
    let to_folder = || std::fs::metadata(entry.path()).is_ok_and(|target| target.is_dir());
    Some(Facts {
        folder: kind.is_dir() || kind.is_symlink() && to_folder(),
        hidden: entry.file_name().as_encoded_bytes().starts_with(b"."),
    })
}
