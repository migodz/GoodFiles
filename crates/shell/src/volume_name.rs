//! Names of drives.

use crate::drives::{Drive, Kind};
use crate::items::{self, Place};
use crate::{execute, native, sta};
use gf_contracts::shell::RenameDriveLabel;
use gf_contracts::{Empty, ErrorCode, ErrorInfo, path_from_text};
use gf_runtime::{Builder, NativeWindow, Result};
use std::path::Path;
use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_LABEL_TOO_LONG};
use windows::Win32::Storage::FileSystem::{GetVolumeInformationW, SetVolumeLabelW};
use windows::Win32::UI::Shell::{
    IShellFolder, SHBindToParent, SHCNE_RENAMEFOLDER, SHCNF_PATHW, SHChangeNotify, SHGDN_NORMAL,
};
use windows::core::{Error, HSTRING};

pub fn register(builder: &mut Builder) {
    builder.command::<RenameDriveLabel>(|context, params| {
        let drive = Drive::of(&path_from_text(&params.path)).ok_or(ErrorCode::InvalidRequest)?;
        let label = params.label.trim().to_owned();
        let owner = execute::owner(context);
        sta::run(move || rename(owner, drive, &label)).map_err(|error| error.at(params.path))?;
        Ok(Empty {})
    });
}

fn rename(owner: NativeWindow, drive: Drive, label: &str) -> Result<()> {
    if label.chars().any(char::is_control) {
        return Err(ErrorCode::InvalidName.into());
    }
    let root = native::root(drive.letter);
    // The name of a network drive is kept by the shell, not on the drive.
    if drive.kind == Kind::Network {
        return through_shell(owner, &root, label);
    }
    let name = HSTRING::from(&root);
    // SAFETY: the texts live until the calls return. Without a new name the old one goes.
    let set = unsafe { SetVolumeLabelW(&name, &HSTRING::from(label)) };
    match set {
        Ok(()) => {
            let place = Some(name.as_ptr().cast());
            // SAFETY: as above.
            unsafe { SHChangeNotify(SHCNE_RENAMEFOLDER, SHCNF_PATHW, place, place) };
            Ok(())
        }
        Err(cause) if cause.code() == E_ACCESSDENIED => {
            through_shell(owner, &root, label)?;
            // The shell says nothing when the person refuses to give the rights.
            // Some file systems only know capital letters.
            if label_of(&name)?.to_uppercase() == label.to_uppercase() {
                Ok(())
            } else {
                Err(ErrorCode::Cancelled.into())
            }
        }
        Err(cause) => Err(error(&cause)),
    }
}

/// As when a drive is renamed in File Explorer, which also asks for administrator rights.
fn through_shell(owner: NativeWindow, root: &str, label: &str) -> Result<()> {
    let place = Place::of(Path::new(root))?;
    let mut last = std::ptr::null_mut();
    // SAFETY: `last` points into `place`, and both live until the calls return, as the text.
    unsafe {
        let folder: IShellFolder =
            SHBindToParent(place.0, Some(&mut last)).map_err(|cause| items::error(&cause))?;
        let owner = Some(execute::handle(owner));
        folder.SetNameOf(owner, last, &HSTRING::from(label), SHGDN_NORMAL, None)
    }
    .map_err(|cause| error(&cause))
}

fn label_of(root: &HSTRING) -> Result<String> {
    let mut label = [0; 261];
    // SAFETY: the text and the buffer live until the call returns.
    unsafe { GetVolumeInformationW(root, Some(&mut label), None, None, None, None) }
        .map_err(|cause| items::error(&cause))?;
    Ok(items::text(&label))
}

fn error(cause: &Error) -> ErrorInfo {
    if cause.code() == ERROR_LABEL_TOO_LONG.to_hresult() {
        return ErrorCode::InvalidName.into();
    }
    items::error(cause)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Events;
    use gf_contracts::shell::RenameDrive;

    /// No test gives a drive another name.
    #[test]
    fn names_that_make_no_sense_are_refused_before_anything_happens() {
        let events = Events::default();
        let runtime = events.runtime(|_| ());
        let system = std::env::var("SystemDrive").unwrap();
        for (path, label, expected) in [
            (system.as_str(), "a\nb", ErrorCode::InvalidName),
            ("C:\\Windows", "a", ErrorCode::InvalidRequest),
        ] {
            let params = RenameDrive {
                path: path.into(),
                label: label.into(),
            };
            let result = runtime.context().call::<RenameDriveLabel>(params);
            assert_eq!(result.unwrap_err().code, expected, "{path}");
        }
    }

    #[test]
    fn the_name_of_the_system_drive_can_be_read() {
        let system = native::root(
            std::env::var("SystemDrive")
                .unwrap()
                .chars()
                .next()
                .unwrap(),
        );
        assert!(label_of(&HSTRING::from(system)).is_ok());
    }
}
