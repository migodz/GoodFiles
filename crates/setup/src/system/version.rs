use super::NAME;
use std::fs::File;
use std::io;
use std::path::Path;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::core::{HSTRING, w};

/// The last version of Windows 10. Every Windows 11 has a higher number.
pub const MINIMUM_BUILD: u32 = 19045;
pub const MINIMUM_NAME: &str = "Windows 10 22H2";

/// The build of the running Windows, also when the program has no manifest that names it.
pub fn build() -> io::Result<u32> {
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: The size is set, and the value lives until the call returns.
    unsafe { RtlGetVersion(&mut version) }.ok()?;
    Ok(version.dwBuildNumber)
}

/// The processor needs no check: the installer is an x64 program like the application, so it
/// runs only where the application does.
pub fn is_supported() -> io::Result<bool> {
    Ok(build()? >= MINIMUM_BUILD)
}

/// Whether this is a program of GoodFiles, which its version information tells, as in the
/// properties of the file. An error when it cannot be read.
pub(super) fn is_own_program(file: &Path) -> io::Result<bool> {
    // What follows does not say why it fails.
    File::open(file)?;
    let file = HSTRING::from(file);
    // SAFETY: Everything lives until the calls return, the length is that of the buffer, and the
    // result lies in it.
    unsafe {
        let mut info = vec![0_u8; GetFileVersionInfoSizeW(&file, None) as usize];
        let length = info.len() as u32;
        if info.is_empty()
            || GetFileVersionInfoW(&file, None, length, info.as_mut_ptr().cast()).is_err()
        {
            return Ok(false);
        }
        // The same in every language. Windows finds only that of the user.
        let names = [
            w!(r"\StringFileInfo\040904B0\ProductName"),
            w!(r"\StringFileInfo\080404B0\ProductName"),
        ];
        Ok(names.into_iter().any(|name| {
            let (mut value, mut length) = (std::ptr::null_mut(), 0);
            VerQueryValueW(info.as_ptr().cast(), name, &mut value, &mut length).as_bool()
                && length > 0
                && std::slice::from_raw_parts(value.cast::<u16>(), length as usize - 1)
                    .iter()
                    .copied()
                    .eq(NAME.encode_utf16())
        }))
    }
}
