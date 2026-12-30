//! What applications and Windows have registered.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::HSTRING;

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
        assert!(class_text(".txt", "").is_some());
        assert_eq!(class_text("CLSID", "没有"), None);
    }
}
