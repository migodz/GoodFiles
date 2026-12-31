//! Compares paths the way Windows does. Every decision about what belongs to an installation
//! ends here, and compares what [`real`] returns: the same folder may be written with short
//! names, such as `C:\Users\NAME~1`, which is how Windows often names the temporary files.

use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};
use windows::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};

/// The path without links, replaced drive letters and short names, as far as it exists.
pub fn real(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    for ancestor in path.ancestors() {
        if let Ok(found) = ancestor.canonicalize()
            && let Ok(rest) = path.strip_prefix(ancestor)
        {
            return plain(&found).join(rest);
        }
    }
    plain(&path)
}

/// `C:\folder` instead of `\\?\C:\folder`.
pub fn plain(path: &Path) -> PathBuf {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return path.to_owned();
    };
    let mut plain = match prefix.kind() {
        Prefix::VerbatimDisk(letter) => PathBuf::from(format!("{}:\\", char::from(letter))),
        Prefix::VerbatimUNC(server, share) => {
            let mut root = std::ffi::OsString::from(r"\\");
            root.push(server);
            root.push(r"\");
            root.push(share);
            root.push(r"\");
            root.into()
        }
        _ => return path.to_owned(),
    };
    plain.extend(parts.filter(|part| !matches!(part, Component::RootDir)));
    plain
}

/// Whether `path` is `folder` or lies in it. Compares the texts only; see [`real`].
pub fn within(path: &Path, folder: &Path) -> bool {
    let mut parts = path.components();
    folder.components().all(|expected| {
        parts
            .next()
            .is_some_and(|part| same_name(part.as_os_str(), expected.as_os_str()))
    })
}

/// Whether both lead to the same place.
pub fn same(one: &Path, other: &Path) -> bool {
    let (one, other) = (real(one), real(other));
    within(&one, &other) && within(&other, &one)
}

pub fn same_name(one: &OsStr, other: &OsStr) -> bool {
    let one: Vec<_> = one.encode_wide().collect();
    let other: Vec<_> = other.encode_wide().collect();
    // SAFETY: Both texts live until the call returns.
    unsafe { CompareStringOrdinal(&one, &other, true) == CSTR_EQUAL }
}

/// Whether this is a folder itself and not a link to one somewhere else.
pub fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.is_dir() && !is_link(&found))
}

/// The same for a file.
pub fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.is_file())
}

/// Junctions and symbolic links: what leads out of a folder. Folders in cloud storage are none,
/// although Windows marks them in a similar way.
pub fn is_link(found: &fs::Metadata) -> bool {
    found.is_symlink()
}
