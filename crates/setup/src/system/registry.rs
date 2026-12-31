//! Keys and values of the current user in the registry.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE,
    REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RRF_NOEXPAND, RRF_RT_ANY, RRF_RT_REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW,
};
use windows::core::{HSTRING, PWSTR};

/// An open key, closed when dropped.
pub struct Key(HKEY);

impl Key {
    /// Also when it is there already.
    pub fn create(path: &str) -> io::Result<Self> {
        let mut key = HKEY::default();
        // SAFETY: The text and the handle live until the call returns.
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            )
        })?;
        Ok(Self(key))
    }

    /// To write into it.
    pub fn open(path: &str) -> io::Result<Self> {
        Self::with(path, KEY_SET_VALUE)
            .map_err(|error| windows::core::Error::from(error.to_hresult()).into())
    }

    fn with(path: &str, access: REG_SAM_FLAGS) -> Result<Self, WIN32_ERROR> {
        let mut key = HKEY::default();
        // SAFETY: The text and the handle live until the call returns.
        let result = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                None,
                access,
                &mut key,
            )
        };
        match result {
            ERROR_SUCCESS => Ok(Self(key)),
            error => Err(error),
        }
    }

    pub fn set_text(&self, name: &str, text: impl AsRef<OsStr>) -> io::Result<()> {
        let text: Vec<u8> = text
            .as_ref()
            .encode_wide()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        self.set(name, REG_SZ, &text)
    }

    pub fn set_number(&self, name: &str, number: u32) -> io::Result<()> {
        self.set(name, REG_DWORD, &number.to_le_bytes())
    }

    pub fn set(&self, name: &str, kind: REG_VALUE_TYPE, value: &[u8]) -> io::Result<()> {
        // SAFETY: The key is open, and the texts live until the call returns.
        check(unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, kind, Some(value)) })
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: The key is open and not used again.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// `None` when the value is missing or not a text.
pub fn read_text(root: HKEY, key: &str, name: &str) -> Option<OsString> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut size = 0;
    // SAFETY: The texts live until the calls return, and `size` is that of the buffer in bytes.
    unsafe {
        let ask = |buffer: Option<*mut _>, size: &mut u32| {
            RegGetValueW(root, &key, &name, RRF_RT_REG_SZ, None, buffer, Some(size))
        };
        check(ask(None, &mut size)).ok()?;
        let mut text = vec![0_u16; (size as usize).div_ceil(2)];
        check(ask(Some(text.as_mut_ptr().cast()), &mut size)).ok()?;
        let end = text.iter().position(|unit| *unit == 0)?;
        Some(OsString::from_wide(&text[..end]))
    }
}

fn check(result: WIN32_ERROR) -> io::Result<()> {
    Ok(result.ok()?)
}

/// A value of any type, exactly as it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raw {
    pub kind: REG_VALUE_TYPE,
    pub bytes: Vec<u8>,
}

impl Raw {
    pub fn text(text: &str) -> Self {
        let units = text.encode_utf16().chain([0]);
        Self {
            kind: REG_SZ,
            bytes: units.flat_map(u16::to_le_bytes).collect(),
        }
    }

    pub fn read(key: &str, name: &str) -> Option<Self> {
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0;
        // SAFETY: The texts live until the calls return, and `size` is that of the buffer.
        unsafe {
            let ask = |kind: &mut _, buffer: Option<*mut _>, size: &mut u32| {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    &key,
                    &name,
                    RRF_RT_ANY | RRF_NOEXPAND,
                    Some(kind),
                    buffer,
                    Some(size),
                )
            };
            check(ask(&mut kind, None, &mut size)).ok()?;
            // Windows adds the end of a text that has none.
            let mut bytes = vec![0_u8; size as usize + 2];
            size = bytes.len() as u32;
            check(ask(&mut kind, Some(bytes.as_mut_ptr().cast()), &mut size)).ok()?;
            bytes.truncate(size as usize);
            Some(Self { kind, bytes })
        }
    }
}

/// The names of the keys in this one, sorted.
pub fn keys_in(key: &str) -> Vec<String> {
    let Ok(key) = Key::with(key, KEY_READ) else {
        return Vec::new();
    };
    let mut names: Vec<_> = (0..)
        .map_while(|index| {
            // Longer names are not possible.
            let mut name = [0; 256];
            let mut length = name.len() as u32;
            // SAFETY: The key is open, and `length` is that of the buffer.
            let found = unsafe {
                let name = Some(PWSTR(name.as_mut_ptr()));
                RegEnumKeyExW(key.0, index, name, &mut length, None, None, None, None)
            };
            (found == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&name[..length as usize]))
        })
        .collect();
    names.sort();
    names
}

/// This and the following succeed when there is nothing to delete.
pub fn delete_value(key: &str, name: &str) -> io::Result<()> {
    gone(match Key::with(key, KEY_SET_VALUE) {
        // SAFETY: The key is open, and the text lives until the call returns.
        Ok(key) => unsafe { RegDeleteValueW(key.0, &HSTRING::from(name)) },
        Err(error) => error,
    })
}

/// Fails when there are other keys in it.
pub fn delete_key(key: &str) -> io::Result<()> {
    // SAFETY: The text lives until the call returns.
    gone(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(key)) })
}

/// With everything in it, so only for keys of the application.
pub fn delete_tree(key: &str) -> io::Result<()> {
    // SAFETY: The text lives until the call returns.
    gone(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) })
}

/// Whether the key is gone. It stays when something is in it.
pub fn delete_empty(key: &str) -> bool {
    let opened = match Key::with(key, KEY_READ) {
        Ok(opened) => opened,
        Err(error) => return gone(error).is_ok(),
    };
    let (mut keys, mut values) = (0, 0);
    // SAFETY: The key is open, and the numbers live until the call returns.
    let asked = unsafe {
        RegQueryInfoKeyW(
            opened.0,
            None,
            None,
            None,
            Some(&mut keys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        )
    };
    drop(opened);
    asked == ERROR_SUCCESS && (keys, values) == (0, 0) && delete_key(key).is_ok()
}

fn gone(result: WIN32_ERROR) -> io::Result<()> {
    match result {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
        result => check(result),
    }
}
