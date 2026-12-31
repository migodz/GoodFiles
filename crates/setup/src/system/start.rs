use super::win::{known_folder, own, raw};
use gf_install::Installation;
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::FOLDERID_Windows;

/// Starts the installed application, always with the usual rights of the user: with those of an
/// administrator, every program that it opens would have them as well, and Windows would not let
/// other programs drop files on it.
pub fn start(installation: &Installation) -> io::Result<()> {
    let launcher = installation.launcher();
    if !launcher.is_file() {
        // The Explorer would show its own message.
        return Err(ErrorKind::NotFound.into());
    }
    let mut command = if is_elevated()? {
        // The Explorer that already runs for the user takes this over.
        let mut explorer = Command::new(known_folder(&FOLDERID_Windows)?.join("explorer.exe"));
        // Without quotes, it takes a comma for the end of the path.
        let mut quoted = OsString::from("\"");
        quoted.push(&launcher);
        quoted.push("\"");
        explorer.raw_arg(quoted);
        explorer
    } else {
        Command::new(&launcher)
    };
    // Otherwise it would keep the folder of this program, such as the one for downloads.
    command.current_dir(installation.root()).spawn().map(drop)
}

fn is_elevated() -> io::Result<bool> {
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let size = size_of::<TOKEN_ELEVATION>() as u32;
    // SAFETY: The size is that of the value, and everything lives until the calls return.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = own(token);
        let value = Some((&raw mut elevation).cast());
        GetTokenInformation(raw(&token), TokenElevation, value, size, &mut 0)?;
    }
    Ok(elevation.TokenIsElevated != 0)
}
