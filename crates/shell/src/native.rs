//! Small helpers around the text and the handles of Windows.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, Prefix};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::core::HSTRING;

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

/// `E:\`, `E:` and `e:/` name a whole drive; `E:\资料` does not.
pub fn whole_drive(path: &Path) -> Option<char> {
    let rest = path.components().skip(1);
    let inside = rest.filter(|part| !matches!(part, Component::RootDir));
    drive_letter(path).filter(|_| inside.count() == 0)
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
