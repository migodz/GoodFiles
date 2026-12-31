//! Exchanges files with `ReplaceFileW`, which keeps what belongs to the place and not to the
//! contents: rights, further streams, compression, encryption and the time of creation.

use super::{Identity, Target};
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_INVALID_FUNCTION, ERROR_INVALID_LEVEL,
    ERROR_INVALID_PARAMETER, ERROR_LOCK_VIOLATION, ERROR_NOT_SUPPORTED, ERROR_SHARING_VIOLATION,
    ERROR_UNABLE_TO_MOVE_REPLACEMENT, ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
    ERROR_UNABLE_TO_REMOVE_REPLACED, HANDLE, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, FILE_ATTRIBUTE_SYSTEM, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_ID_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_WRITE_ATTRIBUTES,
    FileIdInfo, GetFileInformationByHandleEx, MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING,
    MOVEFILE_WRITE_THROUGH, MoveFileExW, REPLACE_FILE_FLAGS, ReplaceFileW, SetFileAttributesW,
};
use windows::core::{HSTRING, PCWSTR};

/// Others may read and rename the file, but not write to it.
fn exclusively(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    let shared = FILE_SHARE_READ | FILE_SHARE_DELETE;
    options.read(true).share_mode(shared.0).open(path)
}

/// Asking for the right to write finds out whether the user has it: exchanging needs only
/// rights to the folder.
pub fn open_for_replacing(path: &Path) -> io::Result<File> {
    exclusively(OpenOptions::new().write(true), path)
}

pub fn open_for_reading(path: &Path) -> io::Result<File> {
    exclusively(&mut OpenOptions::new(), path)
}

/// Does not read the contents, so it never fails because of somebody else.
pub fn look(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.access_mode(FILE_READ_ATTRIBUTES.0).open(path)
}

pub fn identity(file: &File) -> Option<Identity> {
    let mut about = FILE_ID_INFO::default();
    let size = size_of::<FILE_ID_INFO>() as u32;
    let into = std::ptr::from_mut(&mut about).cast();
    // SAFETY: The buffer is the structure that belongs to the class, and as long as stated;
    // the file is open through the call.
    unsafe { GetFileInformationByHandleEx(HANDLE(file.as_raw_handle()), FileIdInfo, into, size) }
        .ok()?;
    let number = u128::from_le_bytes(about.FileId.Identifier);
    Some((about.VolumeSerialNumber, number))
}

pub fn create_hidden(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    options.attributes(FILE_ATTRIBUTE_HIDDEN.0);
    options.open(path)
}

/// A path that may be longer than 260 characters. The functions of the standard library do the
/// same by themselves.
fn long(path: &Path) -> io::Result<HSTRING> {
    let path = std::path::absolute(path)?;
    let kind = match path.components().next() {
        Some(Component::Prefix(prefix)) => Some(prefix.kind()),
        _ => None,
    };
    let (start, left_out) = match kind {
        Some(Prefix::Disk(_)) => (r"\\?\", 0),
        Some(Prefix::UNC(..)) => (r"\\?\UNC\", 2),
        _ => ("", 0),
    };
    let rest = path.as_os_str().encode_wide().skip(left_out);
    let whole: Vec<u16> = start.encode_utf16().chain(rest).collect();
    Ok(HSTRING::from(OsString::from_wide(&whole).as_os_str()))
}

/// The number of Windows, which `ErrorInfo::from_io` understands.
fn error(code: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(code.0.cast_signed())
}

fn number_of(error: &windows::core::Error) -> Option<WIN32_ERROR> {
    WIN32_ERROR::from_error(error)
}

fn to_io(failed: windows::core::Error) -> io::Error {
    match number_of(&failed) {
        Some(code) => error(code),
        None => failed.into(),
    }
}

pub fn unhide(path: &Path) -> io::Result<()> {
    set_attributes(&long(path)?, FILE_ATTRIBUTE_ARCHIVE)
}

/// Programs that look for viruses or index files open new ones for a moment. Before each
/// further attempt, `may_repeat` says whether everything is still as it was at the first one.
fn patiently(
    may_repeat: impl Fn() -> bool,
    mut work: impl FnMut() -> windows::core::Result<()>,
) -> windows::core::Result<()> {
    const PAUSE: Duration = Duration::from_millis(20);
    let mut result = work();
    for _ in 0..10 {
        let busy = |error| number_of(error).is_some_and(|code| BUSY.contains(&code));
        if !result.as_ref().is_err_and(busy) {
            break;
        }
        std::thread::sleep(PAUSE);
        if !may_repeat() {
            break;
        }
        result = work();
    }
    result
}

/// After these, both files are where they were.
const BUSY: [WIN32_ERROR; 3] = [
    ERROR_SHARING_VIOLATION,
    ERROR_LOCK_VIOLATION,
    ERROR_UNABLE_TO_REMOVE_REPLACED,
];

pub fn exchange(target: Target, new: &Path, backup: &Path) -> io::Result<()> {
    let (path, new, backup) = (long(&target.path)?, long(new)?, long(backup)?);
    let attributes = FILE_FLAGS_AND_ATTRIBUTES(target.metadata.file_attributes());
    let modified = {
        let file = OpenOptions::new()
            .write(true)
            .open(PathBuf::from(new.to_os_string()))?;
        let created = target.metadata.created()?;
        file.set_times(std::fs::FileTimes::new().set_created(created))?;
        file.metadata()?.modified()?
    };
    set_attributes(&new, attributes)?;
    let replace = || {
        // SAFETY: The texts live through the call and end with a zero.
        unsafe { ReplaceFileW(&path, &new, &backup, REPLACE_FILE_FLAGS(0), None, None) }
    };
    // Somebody may have put another file there while this waited.
    let replaced = patiently(|| target.check_unchanged().is_ok(), replace);
    let Err(failed) = replaced else {
        keep_time(&target.path, modified);
        return Ok(());
    };
    match number_of(&failed) {
        // The old file is where it was, or `put_back` brings it there.
        Some(
            ERROR_UNABLE_TO_REMOVE_REPLACED
            | ERROR_UNABLE_TO_MOVE_REPLACEMENT
            | ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
        ) => Err(error(ERROR_SHARING_VIOLATION)),
        // The location does not know the function, such as some network drives. Those have no
        // streams either, and give new files the rights of the folder. Renaming also has only
        // a before and an after.
        Some(
            ERROR_INVALID_FUNCTION
            | ERROR_NOT_SUPPORTED
            | ERROR_INVALID_PARAMETER
            | ERROR_CALL_NOT_IMPLEMENTED
            | ERROR_INVALID_LEVEL,
        ) => {
            // It does not replace a file that is open.
            drop(target);
            // Only once: nothing would notice another file that was put there meanwhile.
            rename(&new, &path, MOVEFILE_REPLACE_EXISTING).map_err(to_io)
        }
        _ => Err(to_io(failed)),
    }
}

/// Taking over the further streams of the old file counts as a change of the new one. The time
/// is not worth a failure.
fn keep_time(path: &Path, modified: SystemTime) {
    let mut options = OpenOptions::new();
    options.access_mode(FILE_READ_ATTRIBUTES.0 | FILE_WRITE_ATTRIBUTES.0);
    let _ = options.open(path).and_then(|file| {
        if file.metadata()?.modified()? == modified {
            return Ok(());
        }
        file.set_modified(modified)
    });
}

/// Those that say something to the user or to other programs. The rest belongs to how the
/// file is stored.
fn set_attributes(path: &HSTRING, attributes: FILE_FLAGS_AND_ATTRIBUTES) -> io::Result<()> {
    let kept = attributes
        & (FILE_ATTRIBUTE_ARCHIVE
            | FILE_ATTRIBUTE_HIDDEN
            | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED
            | FILE_ATTRIBUTE_SYSTEM);
    let kept = if kept.0 == 0 {
        FILE_ATTRIBUTE_NORMAL
    } else {
        kept
    };
    // SAFETY: The text lives through the call and ends with a zero.
    unsafe { SetFileAttributesW(path, kept) }.map_err(to_io)
}

fn rename(from: &HSTRING, to: &HSTRING, how: MOVE_FILE_FLAGS) -> windows::core::Result<()> {
    // SAFETY: The texts live through the call and end with a zero.
    unsafe { MoveFileExW(from, PCWSTR(to.as_ptr()), how | MOVEFILE_WRITE_THROUGH) }
}

pub fn rename_without_replacing(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (long(from)?, long(to)?);
    // What has the name meanwhile makes this fail.
    patiently(|| true, || rename(&from, &to, MOVE_FILE_FLAGS(0))).map_err(to_io)
}

/// The log of the file system keeps the order in which names change, and the next flush of any
/// file writes it to the disk. Renaming is done with `MOVEFILE_WRITE_THROUGH` besides.
pub fn flush_folder(_: &Path) {}

pub fn fill_with_random(bytes: &mut [u8]) -> io::Result<()> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    // SAFETY: Fills the buffer, whose length the binding passes on.
    unsafe { BCryptGenRandom(None, bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// How often it is tried, and how it ends.
    fn attempts(
        may_repeat: bool,
        ends: impl Fn(u32) -> Result<(), WIN32_ERROR>,
    ) -> (u32, Option<WIN32_ERROR>) {
        let count = Cell::new(0);
        let result = patiently(
            || may_repeat,
            || {
                count.set(count.get() + 1);
                ends(count.get()).map_err(|code| code.to_hresult().into())
            },
        );
        (count.get(), result.err().as_ref().and_then(number_of))
    }

    #[test]
    fn only_a_file_that_is_busy_and_unchanged_is_tried_again() {
        let freed = |number| {
            if number < 3 {
                Err(ERROR_SHARING_VIOLATION)
            } else {
                Ok(())
            }
        };
        assert_eq!(attempts(true, freed), (3, None));
        let busy = Some(ERROR_SHARING_VIOLATION);
        assert_eq!(attempts(false, freed), (1, busy));
        assert_eq!(attempts(true, |_| Err(ERROR_SHARING_VIOLATION)), (11, busy));
        // The old file already has its other name.
        let moved = ERROR_UNABLE_TO_MOVE_REPLACEMENT_2;
        assert_eq!(attempts(true, |_| Err(moved)), (1, Some(moved)));
    }
}
