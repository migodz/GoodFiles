//! What applications and Windows have registered.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, KEY_QUERY_VALUE, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW,
    RegOpenKeyExW,
};
use windows::core::HSTRING;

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
    let mut found = [0_u16; 512];
    let mut bytes = size_of_val(&found) as u32;
    // SAFETY: the texts live until the call returns, and `bytes` is the size of the buffer.
    let result = unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_are_found() {
        assert!(class_exists("CLSID"));
        assert!(!class_exists("GoodFiles.没有这个类型\\shell\\print"));
        assert_eq!(class_text("CLSID", "没有"), None);
    }
}
