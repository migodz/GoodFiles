//! Windows keeps the file of a running program, so the uninstaller cannot remove itself. It
//! copies itself to the folder for temporary files, and the copy does the work:
//!
//! 1. `uninstall.exe` starts the copy, waits until it ends, removes it and ends with its exit
//!    code. Whoever has started the uninstaller can wait for it as for any other program.
//! 2. When the installation is empty, the copy moves the running `uninstall.exe` out of it:
//!    Windows allows that within a drive. Everything is gone before the uninstaller ends.
//! 3. When the installation is on another drive than the temporary files, the copy asks
//!    `uninstall.exe` to end and then removes it, which takes a moment longer. Which of two
//!    events it uses for that tells whether data is left, for the exit code.
//!
//! In both cases one file is left among the temporary files, because the last program to run
//! cannot remove itself. [`clear_copies`] removes it the next time, or Windows does. The ways
//! around that are a script, a file that Windows removes when it starts, which takes an
//! administrator, and tricks with alternate data streams, which virus scanners take for malware.

use super::path::{is_link, real, same, same_name};
use super::win::{new_temporary_folder, own, patiently, raw, wait};
use super::{Program, UNINSTALLER};
use crate::EXIT_DATA;
use gf_install::Installation;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_DISPOSITION_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FileDispositionInfo, SetFileInformationByHandle,
};
use windows::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, OpenEventW, PROCESS_SYNCHRONIZE, SetEvent,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::HSTRING;

const FOLDERS: &str = "goodfiles-uninstall-";
/// The `uninstall.exe` of the installation, after it was moved.
const MOVED: &str = "moved.exe";
/// First argument of the copy; the folder of the installation and a process follow.
const COPY: &str = "--copy-of";

const PATIENCE: Duration = Duration::from_secs(5);

/// The copy is done but for the file of the original, which can end now.
#[derive(Debug, Clone, Copy)]
enum Done {
    Everything,
    /// See [`EXIT_DATA`].
    ExceptData,
}

impl Done {
    fn event(self, process: u32) -> HSTRING {
        HSTRING::from(format!(r"Local\{FOLDERS}{process}-{self:?}"))
    }
}

/// The installation that this program removes, going by its name as `uninstall.exe`.
pub fn installation_of(program: &Path) -> Option<Installation> {
    // Whoever starts it may write the name in another way, as `UNINST~1.EXE`.
    let program = real(program);
    let is_uninstaller = same_name(program.file_name()?, UNINSTALLER.as_ref());
    is_uninstaller.then(|| program.parent().map(Installation::at))?
}

/// For `uninstall.exe` in the installation: starts its copy with these arguments, and returns
/// the exit code when everything is done.
pub fn run_copy(
    installation: &Installation,
    args: impl IntoIterator<Item = OsString>,
) -> io::Result<i32> {
    clear_copies();
    // Windows keeps the folder that a program works in, and the copy takes it over.
    std::env::set_current_dir(std::env::temp_dir())?;
    let folder = new_temporary_folder(FOLDERS)?;
    let copy = folder.join(UNINSTALLER);
    let ended = start_and_wait(installation, &copy, args);
    if !matches!(ended, Ok(Ended::Released(_))) {
        let _ = patiently(PATIENCE, || fs::remove_file(&copy));
        // Stays when `uninstall.exe` is in it now.
        let _ = fs::remove_dir(&folder);
    }
    match ended? {
        Ended::Copy(code) => Ok(code),
        Ended::Released(Done::Everything) => Ok(0),
        Ended::Released(Done::ExceptData) => Ok(EXIT_DATA.into()),
    }
}

enum Ended {
    /// With this exit code.
    Copy(i32),
    /// The copy waits for the end of this program.
    Released(Done),
}

fn start_and_wait(
    installation: &Installation,
    copy: &Path,
    args: impl IntoIterator<Item = OsString>,
) -> io::Result<Ended> {
    fs::copy(std::env::current_exe()?, copy)?;
    let id = std::process::id();
    // SAFETY: The name lives until the call returns.
    let event = |done: Done| unsafe { CreateEventW(None, true, false, &done.event(id)) }.map(own);
    let (everything, except_data) = (event(Done::Everything)?, event(Done::ExceptData)?);
    let mut child = Command::new(copy)
        .arg(COPY)
        .arg(installation.root())
        .arg(id.to_string())
        .args(args)
        .spawn()?;
    // The user has started this program, so only this one may hand on the front.
    // SAFETY: Takes a plain number.
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    let events = [
        child.as_handle(),
        everything.as_handle(),
        except_data.as_handle(),
    ];
    match wait(&events, None)? {
        Some(1) => Ok(Ended::Released(Done::Everything)),
        Some(2) => Ok(Ended::Released(Done::ExceptData)),
        _ => Ok(Ended::Copy(child.wait()?.code().unwrap_or(1))),
    }
}

/// The `uninstall.exe` that has started this copy and waits for it.
#[derive(Debug)]
pub struct Original {
    installation: Installation,
    /// `None` when it has ended in the meantime.
    process: Option<OwnedHandle>,
    id: u32,
}

impl Original {
    /// For the start of the program: whether it runs as the copy. Takes what [`run_copy`] has
    /// put before the arguments.
    pub fn take(args: &mut Vec<OsString>) -> Option<Self> {
        if args.first()? != COPY {
            return None;
        }
        let id = args.get(2)?.to_str()?.parse().ok()?;
        let installation = Installation::at(args.get(1)?);
        args.drain(..3);
        let file = installation.root().join(UNINSTALLER);
        let process = Program::open(id, PROCESS_SYNCHRONIZE)
            .ok()
            .filter(|(program, _)| same(&program.path, &file))
            .map(|(_, process)| process);
        Some(Self {
            process,
            installation,
            id,
        })
    }

    pub fn installation(&self) -> &Installation {
        &self.installation
    }

    /// Moves the file of the running `uninstall.exe` out of the installation. Where Windows does
    /// not allow that, returns the file for [`Original::remove`]; it can be removed then.
    pub(super) fn take_out(&self) -> io::Result<Option<File>> {
        let file = self.installation.root().join(UNINSTALLER);
        let own = std::env::current_exe()?;
        if self.process.is_some()
            && let Some(folder) = own.parent()
            && fs::rename(&file, folder.join(MOVED)).is_ok()
        {
            return Ok(None);
        }
        // Opened before the other program ends, so that this removes only that file, even if
        // someone installs the application again at the same moment.
        let file = patiently(PATIENCE, || {
            OpenOptions::new()
                .access_mode(DELETE.0)
                .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
                .open(&file)
        })?;
        Ok(Some(file))
    }

    /// Lets `uninstall.exe` end, and then removes its file.
    pub(super) fn remove(&self, file: &File, is_data_left: bool) -> io::Result<()> {
        self.release(match is_data_left {
            true => Done::ExceptData,
            false => Done::Everything,
        })?;
        patiently(PATIENCE, || {
            let gone = FILE_DISPOSITION_INFO { DeleteFile: true };
            // SAFETY: The handle is open, and the size is that of the value.
            unsafe {
                SetFileInformationByHandle(
                    HANDLE(file.as_raw_handle()),
                    FileDispositionInfo,
                    (&raw const gone).cast(),
                    size_of::<FILE_DISPOSITION_INFO>() as u32,
                )
            }?;
            Ok(())
        })
    }

    /// Lets `uninstall.exe` end, and waits for that.
    fn release(&self, done: Done) -> io::Result<()> {
        let Some(process) = &self.process else {
            return Ok(());
        };
        // SAFETY: The name lives until the call returns, and the event is open for the other.
        unsafe {
            let event = own(OpenEventW(EVENT_MODIFY_STATE, false, &done.event(self.id))?);
            SetEvent(raw(&event))?;
        }
        match wait(&[process.as_handle()], Some(PATIENCE))? {
            Some(_) => Ok(()),
            None => Err(ErrorKind::TimedOut.into()),
        }
    }
}

/// Removes what earlier runs of the uninstaller have left among the temporary files. Call it
/// when the installer or the uninstaller starts.
pub fn clear_copies() {
    let entries = fs::read_dir(std::env::temp_dir());
    for entry in entries.into_iter().flatten().flatten() {
        let name = entry.file_name();
        let is_ours = name.to_str().is_some_and(|name| name.starts_with(FOLDERS))
            && entry
                .metadata()
                .is_ok_and(|found| found.is_dir() && !is_link(&found));
        if is_ours {
            // Fails for those that still run, and they stay.
            for file in [MOVED, UNINSTALLER] {
                let _ = fs::remove_file(entry.path().join(file));
            }
            let _ = fs::remove_dir(entry.path());
        }
    }
}
