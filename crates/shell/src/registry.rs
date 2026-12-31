//! What applications and Windows have registered.

use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, KEY_QUERY_VALUE, KEY_READ, REG_SZ, REG_VALUE_TYPE, RRF_RT_ANY,
    RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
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

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_BINARY, REG_OPTION_VOLATILE, RegCreateKeyExW,
        RegDeleteTreeW, RegSetValueExW,
    };

    /// A key of the test alone, which Windows never writes to the disk.
    pub struct Scratch(HSTRING);

    impl Scratch {
        pub fn new(name: &str) -> Self {
            let name = format!("Software\\GoodFiles-test-{name}-{}", std::process::id());
            Self(HSTRING::from(name))
        }

        pub fn key(&self) -> Key {
            Key(HKEY_CURRENT_USER).open(&self.0.to_string()).unwrap()
        }

        /// Sets a value, as text when it is given as one, in a key that is made for it.
        pub fn set(&self, key: &str, value: &str, contents: Result<&str, &[u8]>) {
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
            // SAFETY: the text lives until the call returns.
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
    fn classes_are_found() {
        assert!(class_exists("CLSID"));
        assert!(!class_exists("GoodFiles.没有这个类型\\shell\\print"));
        assert_eq!(class_text("CLSID", "没有"), None);
    }
}
