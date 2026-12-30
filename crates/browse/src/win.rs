//! Small helpers for calls into Windows.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows::Win32::UI::Shell::{KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath};
use windows::core::{GUID, PCWSTR, PWSTR};

/// COM on this thread for as long as it lives. Functions of the shell need it.
pub struct Com {
    started: bool,
    /// Has to end on the thread on which it began.
    _here: std::marker::PhantomData<*const ()>,
}

impl Com {
    pub fn start() -> Self {
        // SAFETY: paired with `CoUninitialize` below whenever it succeeded.
        let result =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        Self {
            // It fails when the thread already uses COM in another way, which serves as well.
            started: result.is_ok(),
            _here: std::marker::PhantomData,
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.started {
            // SAFETY: this thread initialised COM, see `start`.
            unsafe { CoUninitialize() };
        }
    }
}

/// Has this thread get an error where Windows would otherwise ask the user to insert a disk.
pub fn never_ask_for_a_disk() {
    // SAFETY: concerns this thread only.
    let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, None) };
}

/// Where a folder of Windows or of the user is, without looking whether it is there.
pub fn known_folder(id: &GUID) -> Option<String> {
    // SAFETY: the result is released by `take`.
    let path = unsafe { take(SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?) };
    Some(gf_contracts::path_text(path))
}

/// Copies text that a function of the shell has allocated, and releases it.
///
/// # Safety
/// `text` ends with a zero, comes from the COM allocator and is not used again.
pub unsafe fn take(text: PWSTR) -> OsString {
    // SAFETY: as the caller promises.
    unsafe {
        let copy = OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

/// Text in a buffer, up to the first zero.
pub fn text_in(buffer: &[u16]) -> OsString {
    let end = buffer.iter().position(|&unit| unit == 0);
    OsString::from_wide(&buffer[..end.unwrap_or(buffer.len())])
}

/// Reading the registry.
pub mod registry {
    use super::*;
    use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, HANDLE};
    use windows::Win32::System::Registry::{
        HKEY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW,
        RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
    };
    use windows::core::HSTRING;

    pub struct Key(HKEY);

    impl Key {
        pub fn open(parent: HKEY, path: &str) -> Option<Self> {
            let mut key = HKEY::default();
            // SAFETY: `key` receives a handle that `Drop` closes.
            let result =
                unsafe { RegOpenKeyExW(parent, &HSTRING::from(path), None, KEY_READ, &mut key) };
            (result == ERROR_SUCCESS).then_some(Self(key))
        }

        pub fn child(&self, name: &str) -> Option<Self> {
            Self::open(self.0, name)
        }

        /// Names of the keys below this one.
        pub fn children(&self) -> Vec<String> {
            let mut names = vec![];
            // The longest name of a key has 255 characters.
            let mut buffer = [0; 256];
            loop {
                let mut len = buffer.len() as u32;
                // SAFETY: `len` is the size of the buffer, which outlives the call.
                let result = unsafe {
                    RegEnumKeyExW(
                        self.0,
                        names.len() as u32,
                        Some(PWSTR(buffer.as_mut_ptr())),
                        &mut len,
                        None,
                        None,
                        None,
                        None,
                    )
                };
                if result != ERROR_SUCCESS {
                    return names;
                }
                names.push(text_in(&buffer).to_string_lossy().into_owned());
            }
        }

        /// Signals `event` once, when a value of this key changes.
        pub fn signal(&self, event: HANDLE) -> bool {
            // SAFETY: both handles are open. Closing the key ends it.
            let result = unsafe {
                let filter = REG_NOTIFY_CHANGE_LAST_SET;
                RegNotifyChangeKeyValue(self.0, false, filter, Some(event), true)
            };
            result == ERROR_SUCCESS
        }

        /// A value that is text, with its variables filled in.
        pub fn text(&self, name: &str) -> Option<OsString> {
            let name = HSTRING::from(name);
            let mut buffer = vec![0_u16; 512];
            loop {
                let mut bytes = (buffer.len() * 2) as u32;
                // SAFETY: `bytes` is the size of the buffer, which outlives the call.
                let result = unsafe {
                    RegGetValueW(
                        self.0,
                        PCWSTR::null(),
                        &name,
                        // Includes text with variables, which are filled in.
                        RRF_RT_REG_SZ,
                        None,
                        Some(buffer.as_mut_ptr().cast()),
                        Some(&mut bytes),
                    )
                };
                match result {
                    ERROR_SUCCESS => return Some(text_in(&buffer)),
                    ERROR_MORE_DATA => buffer.resize(buffer.len() * 2, 0),
                    _ => return None,
                }
            }
        }
    }

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: opened by `open` and not used any more.
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }

    /// A key of a test, which deletes it at the end.
    #[cfg(test)]
    pub struct Scratch(String);

    #[cfg(test)]
    impl Scratch {
        pub fn new(name: &str) -> Self {
            Self(format!(
                r"Software\GoodFiles.Test-{name}-{}",
                std::process::id()
            ))
        }

        /// Path of a key below, seen from the root of the user.
        pub fn path(&self, key: &str) -> String {
            format!("{}\\{key}", self.0)
        }

        /// Creates the key too.
        pub fn set(&self, key: &str, name: &str, value: &str) {
            use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
            let (key, name) = (HSTRING::from(self.path(key)), HSTRING::from(name));
            let value: Vec<u16> = value.encode_utf16().chain([0]).collect();
            let len = size_of_val(&value[..]) as u32;
            // SAFETY: `len` is the size of the value, which outlives the call.
            let result = unsafe {
                let value = Some(value.as_ptr().cast());
                RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, value, len)
            };
            assert_eq!(result, ERROR_SUCCESS);
        }
    }

    #[cfg(test)]
    impl Drop for Scratch {
        fn drop(&mut self) {
            use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
            // SAFETY: the path outlives the call.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0)) };
        }
    }
}

/// What tests do to files. None of it needs rights that an ordinary user lacks.
#[cfg(test)]
pub mod files {
    use std::ffi::c_void;
    use std::fs::{File, OpenOptions};
    use std::io::Result;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        COMPRESSION_FORMAT_DEFAULT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW,
    };
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::{
        FSCTL_SET_COMPRESSION, FSCTL_SET_REPARSE_POINT, FSCTL_SET_SPARSE,
    };
    use windows::core::HSTRING;

    pub fn set_attributes(path: &Path, attributes: FILE_FLAGS_AND_ATTRIBUTES) -> Result<()> {
        // SAFETY: the path outlives the call.
        unsafe { SetFileAttributesW(&HSTRING::from(path), attributes)? };
        Ok(())
    }

    /// Has compressed the contents when it returns. The file system has to be NTFS.
    pub fn compress(file: &Path) -> Result<()> {
        let file = OpenOptions::new().read(true).write(true).open(file)?;
        control(
            &file,
            FSCTL_SET_COMPRESSION,
            &[COMPRESSION_FORMAT_DEFAULT.0],
        )
    }

    /// Creates a file of this size that has no contents.
    pub fn sparse(path: &Path, size: u64) -> Result<()> {
        let file = File::create(path)?;
        control(&file, FSCTL_SET_SPARSE, &[])?;
        file.set_len(size)
    }

    /// Creates the folder `link`, which leads to `target`, an absolute path.
    pub fn junction(link: &Path, target: &Path) -> Result<()> {
        std::fs::create_dir(link)?;
        let link = OpenOptions::new()
            .write(true)
            .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
            .open(link)?;
        control(&link, FSCTL_SET_REPARSE_POINT, &mount_point(target))
    }

    /// A `REPARSE_DATA_BUFFER` with the tag `IO_REPARSE_TAG_MOUNT_POINT`. Lengths are in bytes
    /// and leave out the zero behind each name.
    fn mount_point(target: &Path) -> Vec<u16> {
        let shown: Vec<u16> = target.as_os_str().encode_wide().collect();
        let actual: Vec<u16> = "\\??\\".encode_utf16().chain(shown.clone()).collect();
        let bytes = |units: usize| u16::try_from(units * 2).unwrap();
        let names = [&actual[..], &[0], &shown[..], &[0]].concat();
        let places = [
            0,
            bytes(actual.len()),
            bytes(actual.len() + 1),
            bytes(shown.len()),
        ];
        let head = [0x0003, 0xA000, bytes(places.len() + names.len()), 0];
        [&head[..], &places, &names].concat()
    }

    fn control(file: &File, code: u32, input: &[u16]) -> Result<()> {
        let mut returned = 0;
        // SAFETY: the input has the size that is given; it, the handle and `returned` outlive
        // the call, which is synchronous.
        unsafe {
            DeviceIoControl(
                HANDLE(file.as_raw_handle()),
                code,
                Some(input.as_ptr().cast::<c_void>()),
                size_of_val(input) as u32,
                None,
                0,
                Some(&mut returned),
                None,
            )?;
        }
        Ok(())
    }
}
