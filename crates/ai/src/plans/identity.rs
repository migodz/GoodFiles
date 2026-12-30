//! Tells whether a path still leads to the same item.

use gf_contracts::ErrorInfo;
use gf_runtime::Result;
use std::fs::{self, Metadata};
use std::path::Path;
use std::time::SystemTime;

/// Of the item itself, also when it is a link. Stays the same when a file is edited, except by
/// applications that replace it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    folder: bool,
    /// Volume or device, and the number of the item there.
    number: Option<(u64, u128)>,
    created: Option<SystemTime>,
    /// Size and time of a file, for drives without numbers.
    contents: Option<(u64, Option<SystemTime>)>,
}

impl Identity {
    pub fn of(path: &Path) -> Result<Self> {
        let info = fs::symlink_metadata(path).map_err(|error| ErrorInfo::from_io(&error))?;
        let number = number(path, &info);
        let contents = number.is_none() && !info.is_dir();
        Ok(Self {
            folder: info.is_dir(),
            number,
            created: info.created().ok(),
            contents: contents.then(|| (info.len(), info.modified().ok())),
        })
    }
}

#[cfg(unix)]
fn number(_path: &Path, info: &Metadata) -> Option<(u64, u128)> {
    use std::os::unix::fs::MetadataExt;
    Some((info.dev(), info.ino().into()))
}

/// The time of creation is not enough: Windows gives it to the next file with the same name.
#[cfg(windows)]
fn number(path: &Path, _info: &Metadata) -> Option<(u64, u128)> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_ID_INFO, FILE_READ_ATTRIBUTES, FileIdInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx,
    };

    // Attributes alone do not download a file, and do not get in the way of others.
    let file = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .ok()?;
    let handle = HANDLE(file.as_raw_handle());
    let mut id = FILE_ID_INFO::default();
    // SAFETY: The handle is open, and `id` has the size that is given.
    let known = unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileIdInfo,
            (&raw mut id).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if known.is_ok() {
        let number = u128::from_le_bytes(id.FileId.Identifier);
        return Some((id.VolumeSerialNumber, number));
    }
    // Older file systems have shorter numbers.
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: The handle is open, and `info` lives through the call.
    unsafe { GetFileInformationByHandle(handle, &mut info) }.ok()?;
    let number = u128::from(info.nFileIndexHigh) << 32 | u128::from(info.nFileIndexLow);
    Some((info.dwVolumeSerialNumber.into(), number))
}
