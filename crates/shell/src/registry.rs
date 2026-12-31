//! What applications and Windows have registered.

use crate::items;
use gf_runtime::Result;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_READ, KEY_WRITE,
    REG_OPEN_CREATE_OPTIONS, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RRF_RT_ANY,
    RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteTreeW, RegDeleteValueW,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{HSTRING, PWSTR, w};

/// Whether a key exists below the classes of file types.
pub fn class_exists(key: &str) -> bool {
    let mut opened = HKEY::default();
    // SAFETY: the text and `opened` live until the call returns; the key is closed once.
    unsafe {
        let key = HSTRING::from(key);
        let result = RegOpenKeyExW(HKEY_CLASSES_ROOT, &key, None, KEY_QUERY_VALUE, &mut opened);
        if result != ERROR_SUCCESS {
            return false;
        }
        let _ = RegCloseKey(opened);
    }
    true
}

pub fn class_text(key: &str, value: &str) -> Option<String> {
    text(HKEY_CLASSES_ROOT, key, value)
}

fn text(root: HKEY, key: &str, value: &str) -> Option<String> {
    let mut found = [0_u16; 512];
    let mut bytes = size_of_val(&found) as u32;
    // SAFETY: the texts live until the call returns, and `bytes` is the size of the buffer.
    let result = unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(key),
            &HSTRING::from(value),
            RRF_RT_REG_SZ,
            None,
            Some(found.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    (result == ERROR_SUCCESS).then(|| crate::items::text(&found))
}

/// An open key.
pub struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: our own key, closed once. Windows does nothing for its fixed ones.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    pub fn classes() -> Self {
        Self(HKEY_CLASSES_ROOT)
    }

    pub fn open(&self, name: &str) -> Option<Self> {
        let mut opened = HKEY::default();
        let name = HSTRING::from(name);
        // SAFETY: the text and `opened` live until the call returns.
        let result = unsafe { RegOpenKeyExW(self.0, &name, None, KEY_READ, &mut opened) };
        (result == ERROR_SUCCESS).then_some(Self(opened))
    }

    /// Names of the keys inside.
    pub fn names(&self) -> impl Iterator<Item = String> {
        (0..).map_while(|index| {
            // Longer names are not possible.
            let mut name = [0; 256];
            let mut length = name.len() as u32;
            // SAFETY: `length` is the size of the buffer.
            let result = unsafe {
                let name = Some(PWSTR(name.as_mut_ptr()));
                RegEnumKeyExW(self.0, index, name, &mut length, None, None, None, None)
            };
            (result == ERROR_SUCCESS).then(|| crate::items::text(&name))
        })
    }

    /// The value without a name when `value` is empty.
    pub fn text(&self, value: &str) -> Option<String> {
        text(self.0, "", value)
    }

    /// Contents of a value of any type, and whether it is a text.
    pub fn bytes(&self, value: &str) -> Option<(Vec<u8>, bool)> {
        /// Nothing larger belongs into the registry.
        const MOST: usize = 1024 * 1024;
        let value = HSTRING::from(value);
        let mut kind = REG_VALUE_TYPE::default();
        let mut bytes = vec![0_u8; 1024];
        loop {
            let mut size = bytes.len() as u32;
            // SAFETY: the texts live until the call returns, and `size` is that of the buffer.
            let result = unsafe {
                let buffer = Some(bytes.as_mut_ptr().cast());
                let (kind, size) = (Some(&raw mut kind), Some(&raw mut size));
                RegGetValueW(self.0, w!(""), &value, RRF_RT_ANY, kind, buffer, size)
            };
            if result == ERROR_MORE_DATA && bytes.len() < MOST {
                bytes.resize(bytes.len() * 4, 0);
                continue;
            }
            bytes.truncate(size as usize);
            return (result == ERROR_SUCCESS).then_some((bytes, kind == REG_SZ));
        }
    }
}

/// Contents of a value exactly as they are stored.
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
}

/// The keys of the person who is signed in. Nothing else in the registry is ever changed.
#[derive(Debug, Clone)]
pub struct UserKeys {
    /// Empty, or a key of a test with a backslash at the end.
    below: String,
    /// Whether new keys stay when Windows ends.
    kept: REG_OPEN_CREATE_OPTIONS,
}

impl UserKeys {
    pub fn real() -> Self {
        Self {
            below: String::new(),
            kept: REG_OPTION_NON_VOLATILE,
        }
    }

    fn path(&self, key: &str) -> HSTRING {
        HSTRING::from(format!("{}{key}", self.below))
    }

    pub fn exists(&self, key: &str) -> bool {
        self.open(key).is_some()
    }

    pub fn open(&self, key: &str) -> Option<Key> {
        Key(HKEY_CURRENT_USER).open(&self.path(key).to_string())
    }

    pub fn raw(&self, key: &str, value: &str) -> Option<Raw> {
        let key = self.open(key)?;
        let value = HSTRING::from(value);
        let mut kind = REG_VALUE_TYPE::default();
        let mut read = |bytes: &mut [u8]| {
            let mut size = bytes.len() as u32;
            // SAFETY: the text lives until the call returns, and `size` is that of the buffer.
            let result = unsafe {
                let buffer = Some(bytes.as_mut_ptr());
                let (kind, size) = (Some(&raw mut kind), Some(&raw mut size));
                RegQueryValueExW(key.0, &value, None, kind, buffer, size)
            };
            (result, size as usize)
        };
        let mut bytes = Vec::new();
        loop {
            match read(&mut bytes) {
                (ERROR_SUCCESS, size) if size <= bytes.len() => {
                    bytes.truncate(size);
                    break;
                }
                (ERROR_SUCCESS | ERROR_MORE_DATA, size) => bytes.resize(size, 0),
                _ => return None,
            }
        }
        // Windows adds the zero at the end of a text that is stored without it, but only when the
        // buffer has space for it.
        while bytes.ends_with(&[0, 0]) {
            let mut shorter = bytes[..bytes.len() - 2].to_vec();
            if !matches!(read(&mut shorter), (ERROR_SUCCESS, size) if size == shorter.len()) {
                break;
            }
            bytes = shorter;
        }
        Some(Raw { kind, bytes })
    }

    pub fn text(&self, key: &str, value: &str) -> Option<String> {
        self.open(key)?.text(value)
    }

    /// Makes the key when there is none.
    pub fn set(&self, key: &str, value: &str, contents: &Raw) -> Result<()> {
        let mut opened = HKEY::default();
        // SAFETY: everything that is passed lives until the calls return.
        unsafe {
            check(RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &self.path(key),
                None,
                None,
                self.kept,
                KEY_WRITE,
                None,
                &mut opened,
                None,
            ))?;
            let opened = Key(opened);
            let value = HSTRING::from(value);
            let bytes = Some(contents.bytes.as_slice());
            check(RegSetValueExW(opened.0, &value, None, contents.kind, bytes))
        }
    }

    pub fn set_text(&self, key: &str, value: &str, text: &str) -> Result<()> {
        self.set(key, value, &Raw::text(text))
    }

    /// Also succeeds when there is none.
    pub fn delete_value(&self, key: &str, value: &str) -> Result<()> {
        let mut opened = HKEY::default();
        // SAFETY: the texts and `opened` live until the calls return.
        unsafe {
            let path = self.path(key);
            let result = RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_WRITE, &mut opened);
            if result == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            check(result)?;
            let opened = Key(opened);
            present(RegDeleteValueW(opened.0, &HSTRING::from(value)))
        }
    }

    /// Whether the key is gone; it stays when something is in it.
    pub fn delete_empty(&self, key: &str) -> bool {
        let Some(opened) = self.open(key) else {
            return true;
        };
        let (mut keys, mut values) = (0, 0);
        // SAFETY: the counters and the text live until the calls return.
        unsafe {
            let (keys, values) = (&raw mut keys, &raw mut values);
            let asked = RegQueryInfoKeyW(
                opened.0,
                None,
                None,
                None,
                Some(keys),
                None,
                None,
                Some(values),
                None,
                None,
                None,
                None,
            );
            drop(opened);
            asked == ERROR_SUCCESS
                && (*keys, *values) == (0, 0)
                && RegDeleteKeyW(HKEY_CURRENT_USER, &self.path(key)) == ERROR_SUCCESS
        }
    }

    /// Only for keys that belong to this application. Succeeds when there is none.
    pub fn delete_all(&self, key: &str) -> Result<()> {
        // SAFETY: the text lives until the call returns.
        present(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &self.path(key)) })
    }
}

fn check(result: WIN32_ERROR) -> Result<()> {
    result.ok().map_err(|cause| items::error(&cause))
}

/// What is not there does not have to be deleted.
fn present(result: WIN32_ERROR) -> Result<()> {
    match result {
        ERROR_FILE_NOT_FOUND => Ok(()),
        other => check(other),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::System::Registry::{
        KEY_ALL_ACCESS, REG_BINARY, REG_EXPAND_SZ, REG_OPTION_VOLATILE,
    };

    /// A key of the test alone, which Windows never writes to the disk.
    pub struct Scratch(HSTRING);

    impl Scratch {
        pub fn new(name: &str) -> Self {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let number = COUNT.fetch_add(1, Ordering::Relaxed);
            let process = std::process::id();
            let name = format!("Software\\GoodFiles-test-{name}-{process}-{number}");
            Self(HSTRING::from(name))
        }

        /// The same as the keys of a person of its own. The key exists from then on, and what
        /// is written goes with it.
        pub fn user(&self) -> UserKeys {
            self.set("", "", Ok("test"));
            UserKeys {
                below: format!("{}\\", self.0),
                kept: REG_OPTION_VOLATILE,
            }
        }

        pub fn key(&self) -> Key {
            Key(HKEY_CURRENT_USER).open(&self.0.to_string()).unwrap()
        }

        /// Sets a value, as text when it is given as one, in a key that is made for it.
        pub fn set(&self, key: &str, value: &str, contents: std::result::Result<&str, &[u8]>) {
            let path = HSTRING::from(format!("{}\\{key}", self.0));
            let mut opened = HKEY::default();
            let (kind, bytes) = match contents {
                Ok(text) => {
                    let units = text.encode_utf16().chain([0]);
                    (REG_SZ, units.flat_map(u16::to_le_bytes).collect())
                }
                Err(bytes) => (REG_BINARY, bytes.to_vec()),
            };
            // SAFETY: everything that is passed lives until the calls return.
            unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    &path,
                    None,
                    None,
                    REG_OPTION_VOLATILE,
                    KEY_ALL_ACCESS,
                    None,
                    &mut opened,
                    None,
                )
                .ok()
                .unwrap();
                let opened = Key(opened);
                RegSetValueExW(opened.0, &HSTRING::from(value), None, kind, Some(&bytes))
                    .ok()
                    .unwrap();
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // SAFETY: the text lives until the call returns. It names a key of the test.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &self.0) };
        }
    }

    #[test]
    fn keys_and_values_of_any_size_are_read() {
        let scratch = Scratch::new("values");
        let long = vec![7; 5000];
        scratch.set(".甲\\ShellNew", "Data", Err(&long));
        scratch.set(".甲", "", Ok("类型"));
        scratch.set(".b", "", Ok(""));
        let key = scratch.key();
        assert_eq!(key.names().collect::<Vec<_>>(), [".b", ".甲"]);
        let class = key.open(".甲").unwrap();
        assert_eq!(class.text("").as_deref(), Some("类型"));
        assert!(class.bytes("").unwrap().1);
        let new = class.open("ShellNew").unwrap();
        assert_eq!(new.bytes("Data"), Some((long, false)));
        assert_eq!(new.bytes("NullFile"), None);
        assert!(key.open(".c").is_none());
    }

    #[test]
    fn values_are_written_and_removed_as_they_are() {
        let scratch = Scratch::new("write");
        let keys = scratch.user();
        let unusual = Raw {
            kind: REG_EXPAND_SZ,
            // Without the zero that belongs at the end.
            bytes: "%x%".encode_utf16().flat_map(u16::to_le_bytes).collect(),
        };
        keys.set("甲\\乙", "", &unusual).unwrap();
        // Whether Windows adds the zero depends on what is in the memory by chance.
        for _ in 0..100 {
            let filled = vec![1_u8; 6];
            drop(filled);
            assert_eq!(keys.raw("甲\\乙", "").as_ref(), Some(&unusual));
        }
        keys.set_text("甲\\乙", "空", "").unwrap();
        assert_eq!(keys.raw("甲\\乙", "空"), Some(Raw::text("")));
        assert_eq!(keys.text("甲\\乙", "空").as_deref(), Some(""));
        assert!(!keys.delete_empty("甲"));
        assert!(!keys.delete_empty("甲\\乙"));
        for value in ["", "空", "没有"] {
            assert_eq!(keys.delete_value("甲\\乙", value), Ok(()));
        }
        assert_eq!(keys.delete_value("没有", "空"), Ok(()));
        assert!(keys.delete_empty("甲\\乙"));
        assert!(keys.delete_empty("甲\\乙"));
        assert!(!keys.exists("甲\\乙"));
        assert!(keys.exists("甲"));
        keys.set_text("甲\\丙\\丁", "", "x").unwrap();
        assert_eq!(keys.delete_all("甲"), Ok(()));
        assert_eq!(keys.delete_all("甲"), Ok(()));
        assert!(!keys.exists("甲"));
    }

    #[test]
    fn classes_are_found() {
        assert!(class_exists("CLSID"));
        assert!(!class_exists("GoodFiles.没有这个类型\\shell\\print"));
        assert_eq!(class_text("CLSID", "没有"), None);
    }
}
