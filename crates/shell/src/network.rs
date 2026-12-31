//! Network drives.

use crate::drives::{Drive, Kind};
use crate::execute;
use crate::removal::{Removals, Source};
use crate::{items, native, sta};
use gf_contracts::shell::{DisconnectNetworkDrive, MapNetworkDrive, Picked, RemovalPhase};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, path_from_text};
use gf_runtime::{Builder, NativeWindow, Result};
use std::sync::Arc;
use windows::Win32::Foundation::{
    ERROR_DEVICE_IN_USE, ERROR_NOT_CONNECTED, ERROR_OPEN_FILES, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::NetworkManagement::WNet::{
    CONNDLG_PERSIST, CONNDLG_USE_MRU, CONNECT_UPDATE_PROFILE, CONNECTDLGSTRUCTW, NETRESOURCEW,
    RESOURCETYPE_DISK, WNetCancelConnection2W, WNetConnectionDialog1W,
};
use windows::Win32::UI::Shell::{SHCNE_DRIVEREMOVED, SHCNF_PATHW, SHChangeNotify};
use windows::core::{HSTRING, PWSTR};

pub fn register(builder: &mut Builder, removals: &Arc<Removals>) {
    builder.command::<MapNetworkDrive>(|context, params| {
        let owner = execute::owner(context);
        sta::run(move || {
            let path = map(owner, params.path.as_deref())?;
            Ok(Picked { path })
        })
    });
    let removals = removals.clone();
    builder.command::<DisconnectNetworkDrive>(move |context, params| {
        let drive = Drive::of(&path_from_text(&params.path)).ok_or(ErrorCode::InvalidRequest)?;
        // Windows calls a drive whose server is away an unknown one. It keeps also those that it
        // could not connect when the person signed in, and then says that there is no drive.
        if !matches!(drive.kind, Kind::Network | Kind::Other | Kind::Missing) {
            return Err(ErrorInfo::new(ErrorCode::Unsupported).at(params.path));
        }
        let tell = |phase| removals.tell(context, &[drive.letter], Source::Command, phase);
        tell(RemovalPhase::Requested);
        let result = disconnect(drive.letter, params.force);
        tell(match result {
            Ok(()) => RemovalPhase::Removed,
            Err(_) => RemovalPhase::Failed,
        });
        result.map_err(|error| error.at(params.path))?;
        Ok(Empty {})
    });
}

/// Root of the new drive. `None` when the person cancelled, or connected without a letter.
fn map(owner: NativeWindow, suggested: Option<&str>) -> Result<Option<String>> {
    let suggested = suggested.map(|path| HSTRING::from(path_from_text(path).as_os_str()));
    let mut resource = NETRESOURCEW {
        dwType: RESOURCETYPE_DISK,
        ..Default::default()
    };
    let mut flags = CONNDLG_PERSIST;
    match &suggested {
        Some(path) => resource.lpRemoteName = PWSTR(path.as_ptr().cast_mut()),
        None => flags |= CONNDLG_USE_MRU,
    }
    let mut dialog = CONNECTDLGSTRUCTW {
        cbStructure: size_of::<CONNECTDLGSTRUCTW>() as u32,
        hwndOwner: execute::handle(owner),
        lpConnRes: &mut resource,
        dwFlags: flags,
        dwDevNum: 0,
    };
    // SAFETY: everything the structure points at lives until the call returns, and Windows only
    // reads the text.
    let result = unsafe { WNetConnectionDialog1W(&mut dialog) };
    match result.0 {
        0 => Ok(drive_of(dialog.dwDevNum).map(native::root)),
        u32::MAX => Ok(None),
        _ => Err(error(result)),
    }
}

/// Windows counts the letters from 1.
fn drive_of(number: u32) -> Option<char> {
    let letters = (1..).zip('A'..='Z');
    letters
        .into_iter()
        .find_map(|(of, letter)| (of == number).then_some(letter))
}

fn disconnect(letter: char, force: bool) -> Result<()> {
    let name = HSTRING::from(format!("{letter}:"));
    // SAFETY: the text lives until the call returns.
    let result = unsafe { WNetCancelConnection2W(&name, CONNECT_UPDATE_PROFILE, force) };
    if result != ERROR_SUCCESS {
        return Err(error(result));
    }
    let root = HSTRING::from(native::root(letter));
    // SAFETY: as above.
    unsafe {
        SHChangeNotify(
            SHCNE_DRIVEREMOVED,
            SHCNF_PATHW,
            Some(root.as_ptr().cast()),
            None,
        )
    };
    Ok(())
}

fn error(result: WIN32_ERROR) -> ErrorInfo {
    match result {
        ERROR_OPEN_FILES | ERROR_DEVICE_IN_USE => ErrorCode::InUse.into(),
        ERROR_NOT_CONNECTED => ErrorCode::NotFound.into(),
        _ => items::error(&result.to_hresult().into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Events, windows_only};
    use gf_contracts::shell::DisconnectDrive;
    use std::path::Path;

    #[test]
    fn letters_are_counted_from_one() {
        assert_eq!(
            [0, 1, 26, 27, u32::MAX].map(drive_of),
            [None, Some('A'), Some('Z'), None, None]
        );
    }

    #[test]
    fn failures_say_what_can_be_done() {
        for (code, expected) in [
            (2401, ErrorCode::InUse),
            (2404, ErrorCode::InUse),
            (2250, ErrorCode::NotFound),
            (5, ErrorCode::AccessDenied),
        ] {
            assert_eq!(error(WIN32_ERROR(code)).code, expected, "{code}");
        }
    }

    #[test]
    fn only_network_drives_are_disconnected() {
        let events = Events::default();
        let runtime = events.runtime(|_| ());
        let system = std::env::var("SystemDrive").unwrap();
        for (path, expected) in [
            (system.as_str(), ErrorCode::Unsupported),
            ("\\\\server\\share", ErrorCode::InvalidRequest),
            ("Z:\\资料", ErrorCode::InvalidRequest),
        ] {
            let params = DisconnectDrive {
                path: path.into(),
                force: false,
            };
            let result = runtime.context().call::<DisconnectNetworkDrive>(params);
            assert_eq!(result.unwrap_err().code, expected, "{path}");
        }
        // No module was told to let go of anything.
        assert!(events.removals().is_empty());
    }

    fn remembered(letter: char) -> bool {
        let mut reg = std::process::Command::new("reg");
        let asked = reg.args(["query", &format!("HKCU\\Network\\{letter}")]);
        asked.output().unwrap().status.success()
    }

    /// Without a drive, and without one that Windows only remembers.
    fn free_letter() -> char {
        let mut letters = ('E'..='Z').rev();
        let free = letters.find(|letter| {
            let root = native::root(*letter);
            !remembered(*letter) && Drive::of(Path::new(&root)).unwrap().kind == Kind::Missing
        });
        free.unwrap()
    }

    fn ask(letter: char) -> Result<Empty> {
        let events = Events::default();
        let runtime = events.runtime(|_| ());
        runtime
            .context()
            .call::<DisconnectNetworkDrive>(DisconnectDrive {
                path: native::root(letter),
                force: false,
            })
    }

    #[test]
    fn a_letter_without_a_drive_is_not_found() {
        // Wine knows no networks.
        if !windows_only("a letter without a drive") {
            return;
        }
        let letter = free_letter();
        let error = ask(letter).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.path, Some(native::root(letter)));
    }

    /// As it stays when the server was away while the person signed in.
    #[test]
    fn a_drive_that_windows_only_remembers_can_be_disconnected() {
        if std::env::var_os("CI").is_none() || !windows_only("a drive that is not connected") {
            return;
        }
        let letter = free_letter();
        let key = format!("HKCU\\Network\\{letter}");
        let reg = |arguments: &[&str]| {
            let done = std::process::Command::new("reg").args(arguments).output();
            let done = done.unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        for (name, kind, value) in [
            ("RemotePath", "REG_SZ", "\\\\goodfiles-missing\\share"),
            ("UserName", "REG_SZ", ""),
            ("ProviderName", "REG_SZ", "Microsoft Windows Network"),
            ("ProviderType", "REG_DWORD", "131072"),
            ("ConnectionType", "REG_DWORD", "1"),
            ("DeferFlags", "REG_DWORD", "4"),
        ] {
            reg(&["add", &key, "/v", name, "/t", kind, "/d", value, "/f"]);
        }
        let result = ask(letter);
        let kept = remembered(letter);
        if kept {
            reg(&["delete", &key, "/f"]);
        }
        assert_eq!(result.map(|_| kept), Ok(false));
    }
}
