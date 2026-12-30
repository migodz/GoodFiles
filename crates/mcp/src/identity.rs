//! Tells whether a path still leads to the same item.

use std::fs::Metadata;
use std::io;
use std::path::Path;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Volume or device, and the number of the file there.
    number: Option<(u64, u128)>,
    created: Option<SystemTime>,
    /// Size and time of a file. The user decided about what it held then. The contents of a
    /// folder may change.
    contents: Option<(u64, Option<SystemTime>)>,
}

impl Identity {
    /// `path` is not a link.
    pub fn of(path: &Path) -> io::Result<(Self, Metadata)> {
        let info = path.symlink_metadata()?;
        let identity = Self {
            number: number(path, &info),
            created: info.created().ok(),
            contents: (!info.is_dir()).then(|| (info.len(), info.modified().ok())),
        };
        Ok((identity, info))
    }
}

#[cfg(unix)]
fn number(_path: &Path, info: &Metadata) -> Option<(u64, u128)> {
    use std::os::unix::fs::MetadataExt;
    Some((info.dev(), info.ino().into()))
}

/// The time of creation is not enough: Windows gives it to the next file with the same name.
/// `None` on drives without such numbers.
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
    let file = std::fs::OpenOptions::new()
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File, FileTimes};

    /// Everything that a replaced file can copy from the old one.
    #[test]
    fn another_file_with_the_same_size_and_times_is_another_item() {
        let root = std::env::temp_dir().join(format!("gf-mcp-identity-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let time = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let identity = |name: &str| {
            let path = root.join(name);
            fs::write(&path, "same").unwrap();
            let times = FileTimes::new().set_modified(time);
            #[cfg(windows)]
            let times = std::os::windows::fs::FileTimesExt::set_created(times, time);
            let file = File::options().write(true).open(&path).unwrap();
            file.set_times(times).unwrap();
            drop(file);
            let mut identity = Identity::of(&path).unwrap().0;
            if cfg!(windows) {
                assert_eq!(identity.created, Some(time));
            }
            // Other systems do not let anybody set it.
            identity.created = Some(time);
            identity
        };
        let first = identity("a");
        assert_eq!(first, identity("a"));
        assert_ne!(first, identity("b"));
        fs::remove_dir_all(&root).unwrap();
    }
}
