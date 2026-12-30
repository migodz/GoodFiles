//! The WebView2 Runtime, which Windows 11 has and Windows 10 may not have.
//! <https://learn.microsoft.com/microsoft-edge/webview2/concepts/distribution>

use super::download::{DownloadError, download};
use super::registration::read_text;
use super::trust::is_signed_by;
use super::win::{new_temporary_folder, patiently};
use std::fs::{self, OpenOptions};
use std::io;
use std::ops::ControlFlow;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

/// Always the current "Evergreen Bootstrapper", about 2 MB, which downloads the rest itself.
pub const BOOTSTRAPPER: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

/// The version that all users have, or this one. `None` when it has to be installed.
pub fn runtime_version() -> Option<String> {
    const CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node"),
        (HKEY_CURRENT_USER, "Software"),
    ]
    .into_iter()
    .filter_map(|(root, software)| read_text(root, &format!(r"{software}\{CLIENT}"), "pv"))
    .filter_map(|version| version.into_string().ok())
    // What remains after the runtime was removed.
    .find(|version| !version.is_empty() && version != "0.0.0.0")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The sizes are in bytes and only those of the small first part.
    Downloading { received: u64, total: Option<u64> },
    /// Takes up to several minutes and reports no progress.
    Installing,
}

#[derive(Debug)]
pub enum RuntimeError {
    Cancelled,
    Download(DownloadError),
    /// The downloaded program is not signed by Microsoft and was not started.
    Untrusted,
    /// The program of Microsoft ended with this code, and there is no runtime.
    Installer(Option<i32>),
    Failed(io::Error),
}

/// Downloads the runtime from Microsoft and installs it for the current user. `report` is
/// called several times a second and can stop it. Once [`Step::Installing`] has begun, that
/// only ends the waiting: the program of Microsoft finishes on its own.
pub fn install_runtime(
    report: &mut dyn FnMut(Step) -> ControlFlow<()>,
) -> Result<(), RuntimeError> {
    let folder = new_temporary_folder("goodfiles-webview2-").map_err(RuntimeError::Failed)?;
    let program = folder.join("MicrosoftEdgeWebview2Setup.exe");
    let result = download_and_run(&program, report);
    // While the program still runs, this fails, and Windows cleans up some day.
    if patiently(Duration::from_secs(2), || fs::remove_file(&program)).is_ok() {
        let _ = fs::remove_dir(&folder);
    }
    result
}

fn download_and_run(
    program: &Path,
    report: &mut dyn FnMut(Step) -> ControlFlow<()>,
) -> Result<(), RuntimeError> {
    download(BOOTSTRAPPER, program, &mut |received, total| {
        report(Step::Downloading { received, total })
    })
    .map_err(|error| match error {
        DownloadError::Cancelled => RuntimeError::Cancelled,
        error => RuntimeError::Download(error),
    })?;
    let mut child = {
        // Nobody can replace the file between the check and the start.
        let _unchanged = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(program)
            .map_err(RuntimeError::Failed)?;
        if !is_signed_by(program, "Microsoft Corporation") {
            return Err(RuntimeError::Untrusted);
        }
        Command::new(program)
            .args(["/silent", "/install"])
            .spawn()
            .map_err(RuntimeError::Failed)?
    };
    let status = loop {
        if report(Step::Installing).is_break() {
            return Err(RuntimeError::Cancelled);
        }
        match child.try_wait().map_err(RuntimeError::Failed)? {
            Some(status) => break status,
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    // Also fails when another program has installed the runtime in the meantime.
    match runtime_version() {
        Some(_) => Ok(()),
        None => Err(RuntimeError::Installer(status.code())),
    }
}
