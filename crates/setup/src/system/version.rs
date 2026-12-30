use std::io;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;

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
