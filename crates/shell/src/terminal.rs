//! Opens a terminal in a folder: Windows Terminal, or PowerShell where it is not installed.

use crate::execute::{Start, fits, system_folder};
use crate::items::taken;
use crate::system::System;
use gf_contracts::{ErrorCode, ErrorInfo, path_text};
use gf_runtime::{NativeWindow, Result};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

pub fn open(
    system: &impl System,
    owner: NativeWindow,
    folder: &Path,
    administrator: bool,
) -> Result<()> {
    if !fits(folder) {
        return Err(ErrorInfo::new(ErrorCode::PathTooLong).at(path_text(folder)));
    }
    let folder = folder.as_os_str();
    let (program, arguments) = match windows_terminal() {
        Some(program) => (program, terminal_arguments(folder)),
        None => (powershell(), powershell_arguments(folder)),
    };
    let start = Start::new(owner, &program, if administrator { "runas" } else { "" });
    system.start(&Start { arguments, ..start })
}

/// Its entry for the command line. Looking behind it is not possible, and not needed.
fn windows_terminal() -> Option<PathBuf> {
    // SAFETY: a plain call. The text is allocated for the caller.
    let apps = unsafe {
        let apps = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None);
        taken(apps.ok()?)
    };
    let program = Path::new(&apps).join("Microsoft\\WindowsApps\\wt.exe");
    std::fs::symlink_metadata(&program).ok()?;
    Some(program)
}

/// With its whole path, so that no other file with this name is started.
fn powershell() -> PathBuf {
    system_folder().join("WindowsPowerShell\\v1.0\\powershell.exe")
}

/// In Windows Terminal a semicolon begins the next command, unless it has a backslash.
fn terminal_arguments(folder: &OsStr) -> OsString {
    let folder = before_each(folder, |sign| (sign == ';').then_some('\\'));
    let mut arguments = OsString::from("-d ");
    arguments.push(quoted(&folder));
    arguments
}

/// The folder goes into the command, because a start as administrator ignores the working
/// folder. PowerShell takes all of these signs for the end of a text; two of them stand for one.
fn powershell_arguments(folder: &OsStr) -> OsString {
    let ends = |sign| matches!(sign, '\'' | '\u{2018}'..='\u{201B}').then_some(sign);
    let mut command = OsString::from("Set-Location -LiteralPath '");
    command.push(before_each(folder, ends));
    command.push("'");
    let mut arguments = OsString::from("-NoExit -Command ");
    arguments.push(quoted(&command));
    arguments
}

/// Puts another sign before some. Names of Windows need not be valid text, so this works on
/// their units.
fn before_each(text: &OsStr, before: impl Fn(char) -> Option<char>) -> OsString {
    let mut found = Vec::new();
    for unit in text.encode_wide() {
        let sign = char::from_u32(unit.into()).and_then(&before);
        found.extend(sign.map(|sign| sign as u16));
        found.push(unit);
    }
    OsString::from_wide(&found)
}

/// One argument of a command line. A path has no quotation marks, but backslashes at its end
/// would take away the meaning of the last one.
fn quoted(argument: &OsStr) -> OsString {
    let units: Vec<_> = argument.encode_wide().collect();
    let end = units
        .iter()
        .rev()
        .take_while(|&&unit| unit == u16::from(b'\\'));
    let mut quoted = OsString::from("\"");
    quoted.push(argument);
    quoted.push("\\".repeat(end.count()));
    quoted.push("\"");
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::tests::{Call, Notes};

    fn terminal(folder: &str) -> String {
        terminal_arguments(folder.as_ref()).into_string().unwrap()
    }

    #[test]
    fn folders_reach_windows_terminal_as_they_are() {
        assert_eq!(terminal("D:\\工作 1"), "-d \"D:\\工作 1\"");
        assert_eq!(terminal("E:\\"), "-d \"E:\\\\\"");
        assert_eq!(terminal("D:\\a;calc"), "-d \"D:\\a\\;calc\"");
    }

    #[test]
    fn a_name_cannot_add_a_command() {
        let of = |folder: &str| powershell_arguments(folder.as_ref()).into_string().unwrap();
        assert_eq!(
            of("D:\\a';calc;'"),
            "-NoExit -Command \"Set-Location -LiteralPath 'D:\\a'';calc;'''\""
        );
        assert_eq!(
            of("D:\\it\u{2019}s"),
            "-NoExit -Command \"Set-Location -LiteralPath 'D:\\it\u{2019}\u{2019}s'\""
        );
    }

    #[test]
    fn a_name_that_is_no_text_stays_the_same() {
        let name = OsString::from_wide(&[0x61, 0xD800, 0x3B]);
        let expected: Vec<_> = "-d \"a".encode_utf16().chain([0xD800]).collect();
        let expected = [expected, "\\;\"".encode_utf16().collect()].concat();
        assert_eq!(terminal_arguments(&name), OsString::from_wide(&expected));
    }

    #[test]
    fn administrator_rights_are_asked_for_only_when_they_are_wanted() {
        for (administrator, verb) in [(false, ""), (true, "runas")] {
            let notes = Notes::default();
            assert_eq!(
                open(&notes, 0, Path::new("D:\\工作"), administrator),
                Ok(())
            );
            let calls = notes.calls.take();
            assert!(matches!(&*calls, [Call::Start(start)] if start.verb == verb));
        }
        let long = "长".repeat(300);
        let error = open(&Notes::default(), 0, Path::new(&long), false).unwrap_err();
        assert_eq!(error.code, ErrorCode::PathTooLong);
    }
}
