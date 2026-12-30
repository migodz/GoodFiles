//! Paths as people type them, and as the interface shows them.
//!
//! A path in this module and in contracts is written plainly, such as `C:\a` or `\\server\a`.
//! [`on_disk`] gives the form that reaches exactly this file, whatever its name and length.

use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

/// How a path is written for the file system. Without this form, Windows cuts spaces and full
/// stops from the end of names, takes names such as `CON` for devices and limits the length.
pub fn on_disk(path: &Path) -> PathBuf {
    let text = path.as_os_str().as_encoded_bytes();
    let (prefix, skip) = match text {
        // Already in this form, or a server without a share, which is no folder.
        [b'\\', b'\\', b'?', ..] => return path.to_owned(),
        [b'\\', b'\\', server @ ..] if server.contains(&b'\\') => ("\\\\?\\UNC\\", 2),
        [_, b':', b'\\', ..] => ("\\\\?\\", 0),
        _ => return path.to_owned(),
    };
    let wide: Vec<u16> = prefix
        .encode_utf16()
        .chain(std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).skip(skip))
        .collect();
    std::ffi::OsString::from_wide(&wide).into()
}
