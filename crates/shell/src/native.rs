//! Small helpers around the text and the handles of Windows.

use std::ffi::OsString;
use std::fs::File;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_ID_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdInfo,
    GetFileInformationByHandle, GetFileInformationByHandleEx, OPEN_EXISTING,
};
use windows::core::{HSTRING, PWSTR};

/// A handle that closes itself.
pub struct Handle(pub HANDLE);

// SAFETY: handles belong to the process, not to a thread.
unsafe impl Send for Handle {}
// SAFETY: as above; the functions of Windows that take it may be called side by side.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: our own handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Handle {
    /// Opens a file, folder or device without keeping anybody else from using it.
    pub fn open(
        path: &HSTRING,
        access: u32,
        flags: FILE_FLAGS_AND_ATTRIBUTES,
    ) -> windows::core::Result<Self> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        // SAFETY: the text lives until the call returns.
        unsafe { CreateFileW(path, access, share, None, OPEN_EXISTING, flags, None) }.map(Self)
    }
}

/// Tells a file or folder from all others, whatever its name is. It stays while the file is
/// renamed on its volume; drives with FAT give a new one by that.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Identity {
    pub volume: u64,
    /// 0 where the file system does not say.
    pub file: u128,
}

impl Identity {
    pub fn of(file: &File) -> Self {
        let handle = HANDLE(file.as_raw_handle());
        let mut info = FILE_ID_INFO::default();
        // SAFETY: `info` lives until the call returns, and its size is passed.
        let asked = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileIdInfo,
                (&raw mut info).cast(),
                size_of::<FILE_ID_INFO>() as u32,
            )
        };
        if asked.is_ok() {
            return Self {
                volume: info.VolumeSerialNumber,
                file: u128::from_le_bytes(info.FileId.Identifier),
            };
        }
        // FAT and most servers know only the short form.
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: `info` lives until the call returns.
        if unsafe { GetFileInformationByHandle(handle, &mut info) }.is_err() {
            return Self::default();
        }
        Self {
            volume: info.dwVolumeSerialNumber.into(),
            file: u128::from(info.nFileIndexHigh) << 32 | u128::from(info.nFileIndexLow),
        }
    }

    pub fn is_known(&self) -> bool {
        self.file != 0
    }

    pub fn write(&self) -> String {
        format!("{:x} {:x}", self.volume, self.file)
    }

    pub fn read(text: &str) -> Option<Self> {
        let (volume, file) = text.split_once(' ')?;
        Some(Self {
            volume: u64::from_str_radix(volume, 16).ok()?,
            file: u128::from_str_radix(file, 16).ok()?,
        })
    }
}

/// The form of an absolute path for which Windows has no length limit and changes no names,
/// such as those that end with a dot.
pub fn verbatim(path: &Path) -> HSTRING {
    let mut components = path.components();
    let start = match components.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) => OsString::from(r"\\?\"),
            Prefix::UNC(..) => {
                let mut start = OsString::from(r"\\?\UNC\");
                let text: Vec<u16> = path.as_os_str().encode_wide().skip(2).collect();
                start.push(OsString::from_wide(&slashes(text)));
                return HSTRING::from(start.as_os_str());
            }
            _ => return HSTRING::from(path.as_os_str()),
        },
        _ => return HSTRING::from(path.as_os_str()),
    };
    let mut text = start;
    text.push(OsString::from_wide(&slashes(
        path.as_os_str().encode_wide().collect(),
    )));
    HSTRING::from(text.as_os_str())
}

/// The usual form of a verbatim path, which the shell expects.
pub fn plain(path: &Path) -> PathBuf {
    let text: Vec<u16> = path.as_os_str().encode_wide().collect();
    let has = |start: &str| text.starts_with(&start.encode_utf16().collect::<Vec<_>>());
    if has(r"\\?\UNC\") {
        let mut plain = OsString::from(r"\\");
        plain.push(OsString::from_wide(&text[8..]));
        plain.into()
    } else if has(r"\\?\") && text.get(5) == Some(&u16::from(b':')) {
        OsString::from_wide(&text[4..]).into()
    } else {
        path.to_owned()
    }
}

/// Slashes mean nothing in the verbatim form.
fn slashes(mut text: Vec<u16>) -> Vec<u16> {
    for unit in &mut text {
        if *unit == u16::from(b'/') {
            *unit = u16::from(b'\\');
        }
    }
    text
}

/// Letter of the drive a path is on, in upper case.
pub fn drive_letter(path: &Path) -> Option<char> {
    match path.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                Some(char::from(letter).to_ascii_uppercase())
            }
            _ => None,
        },
        _ => None,
    }
}

/// Root of a drive, such as `E:\`.
pub fn root(letter: char) -> String {
    format!("{letter}:\\")
}

/// `E:\`, `E:` and `e:/` name a whole drive; `E:\资料` does not.
pub fn whole_drive(path: &Path) -> Option<char> {
    let rest = path.components().skip(1);
    let inside = rest.filter(|part| !matches!(part, Component::RootDir));
    drive_letter(path).filter(|_| inside.count() == 0)
}

/// A path in a buffer of Windows, up to its end mark.
pub fn path(buffer: &[u16]) -> PathBuf {
    let end = buffer.iter().position(|&unit| unit == 0);
    OsString::from_wide(&buffer[..end.unwrap_or(buffer.len())]).into()
}

/// Takes a text that Windows allocated for the caller with `CoTaskMemAlloc`.
///
/// # Safety
/// `text` must be such a text, not used after this.
pub unsafe fn owned(text: PWSTR) -> OsString {
    if text.is_null() {
        return OsString::new();
    }
    // SAFETY: as the caller promises.
    unsafe {
        let copy = OsString::from_wide(text.as_wide());
        windows::Win32::System::Com::CoTaskMemFree(Some(text.0.cast_const().cast()));
        copy
    }
}

/// Reading such a file would download it first.
pub fn only_online(attributes: u32) -> bool {
    let online = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
        | FILE_ATTRIBUTE_RECALL_ON_OPEN;
    attributes & online.0 != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_paths_keep_every_name() {
        for (path, expected) in [
            (r"D:\工作\a.", r"\\?\D:\工作\a."),
            ("D:/工作", r"\\?\D:\工作"),
            (r"\\server\share\a", r"\\?\UNC\server\share\a"),
            (r"\\?\D:\a", r"\\?\D:\a"),
            (r"a\b", r"a\b"),
        ] {
            assert_eq!(verbatim(Path::new(path)).to_string(), expected);
        }
    }

    #[test]
    fn verbatim_paths_become_plain_ones() {
        for (path, expected) in [
            (r"\\?\D:\工作\a", r"D:\工作\a"),
            (r"\\?\UNC\server\share\a", r"\\server\share\a"),
            (r"D:\a", r"D:\a"),
            (
                r"\\?\Volume{12345678-0000-0000-0000-100000000000}\a",
                r"\\?\Volume{12345678-0000-0000-0000-100000000000}\a",
            ),
        ] {
            assert_eq!(plain(Path::new(path)), Path::new(expected));
        }
    }

    #[test]
    fn whole_drives_are_told_from_folders() {
        for path in ["E:\\", "e:", "e:/", r"\\?\E:\"] {
            assert_eq!(whole_drive(Path::new(path)), Some('E'), "{path}");
        }
        for path in ["E:\\资料", r"\\server\share", "E"] {
            assert_eq!(whole_drive(Path::new(path)), None, "{path}");
        }
        assert_eq!(drive_letter(Path::new("e:\\资料")), Some('E'));
    }
}
