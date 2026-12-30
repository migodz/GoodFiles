//! Preview programs that are installed on this computer, such as those of Office.

use std::path::Path;

/// Whether one is registered for files with this extension.
#[cfg(windows)]
pub fn shows(path: &Path) -> bool {
    use windows::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_SHELLEXTENSION, AssocQueryStringW};
    use windows::core::{HSTRING, PWSTR, w};
    /// The class of a preview handler, in braces, with a zero at its end.
    const LENGTH: usize = 64;
    let Some(extension) = path.extension() else {
        return false;
    };
    let mut name = std::ffi::OsString::from(".");
    name.push(extension);
    let name = HSTRING::from(name.as_os_str());
    // The interface of preview handlers.
    let kind = w!("{8895b1c6-b41f-4c1c-a562-0d564250836f}");
    let mut class = [0; LENGTH];
    let mut length = LENGTH as u32;
    let into = PWSTR(class.as_mut_ptr());
    // SAFETY: The names end with a zero. The answer goes to a buffer of the stated length,
    // which is alive during the call.
    let answer = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_SHELLEXTENSION,
            &name,
            kind,
            Some(into),
            &mut length,
        )
    };
    answer.is_ok()
}

/// Other systems only run the tests.
#[cfg(not(windows))]
pub fn shows(_: &Path) -> bool {
    false
}
