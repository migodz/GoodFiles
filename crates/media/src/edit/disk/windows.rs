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
use windows::Win32::Foundation::{
    ERROR_CALL_NOT_IMPLEMENTED, ERROR_INVALID_FUNCTION, ERROR_INVALID_LEVEL,
    ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED, ERROR_SHARING_VIOLATION,
    ERROR_UNABLE_TO_MOVE_REPLACEMENT, ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
    ERROR_UNABLE_TO_REMOVE_REPLACED, HANDLE, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, FILE_ATTRIBUTE_SYSTEM, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_ID_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FileIdInfo,
    GetFileInformationByHandleEx, MOVE_FILE_FLAGS, MOVEFILE_REPLACE_EXISTING,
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

pub fn exchange(target: Target, new: &Path, backup: &Path) -> io::Result<()> {
    let (path, new, backup) = (long(&target.path)?, long(new)?, long(backup)?);
    let attributes = FILE_FLAGS_AND_ATTRIBUTES(target.metadata.file_attributes());
    {
        let file = OpenOptions::new()
            .write(true)
            .open(PathBuf::from(new.to_os_string()))?;
        let created = target.metadata.created()?;
        file.set_times(std::fs::FileTimes::new().set_created(created))?;
    }
    set_attributes(&new, attributes)?;
    // SAFETY: The texts live through the call and end with a zero.
    let replaced = unsafe { ReplaceFileW(&path, &new, &backup, REPLACE_FILE_FLAGS(0), None, None) };
    let Err(failed) = replaced else { return Ok(()) };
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
            rename(&new, &path, MOVEFILE_REPLACE_EXISTING)
        }
        _ => Err(to_io(failed)),
    }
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

fn rename(from: &HSTRING, to: &HSTRING, how: MOVE_FILE_FLAGS) -> io::Result<()> {
    // SAFETY: The texts live through the call and end with a zero.
    unsafe { MoveFileExW(from, PCWSTR(to.as_ptr()), how | MOVEFILE_WRITE_THROUGH) }.map_err(to_io)
}

pub fn rename_without_replacing(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (long(from)?, long(to)?);
    rename(&from, &to, MOVE_FILE_FLAGS(0))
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
