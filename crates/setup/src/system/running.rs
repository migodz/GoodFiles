//! The programs of an installation that run at the moment. Every one of them is identified by
//! its path, never by its name alone.

use super::path::{real, same_name, within};
use super::win::{own, raw, wait};
use gf_install::{Installation, PROGRAM};
use std::io;
use std::os::windows::io::{AsHandle, OwnedHandle};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    E_ACCESSDENIED, ERROR_FAIL_NOACTION_REBOOT, ERROR_FAIL_SHUTDOWN, FILETIME, HWND, LPARAM,
    STILL_ACTIVE,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_UNIQUE_PROCESS, RmEndSession, RmRegisterResources, RmShutdown,
    RmStartSession,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsHungAppWindow,
};
use windows::core::{BOOL, HSTRING, PWSTR};

/// Programs without windows, which the application or an assistant has started. They change no
/// files themselves, so they can be ended at any time.
const HELPERS: [&str; 2] = ["goodfiles-worker.exe", "goodfiles-mcp.exe"];

/// Changes files for the application with the rights of an administrator, and ends when that is
/// done. Nothing here ever ends it.
const ELEVATED: &str = "goodfiles-elevated.exe";

/// A program that runs, or ran a moment ago.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub id: u32,
    /// As [`real`] returns it, like everything that it is compared with.
    pub path: PathBuf,
    /// Windows gives the numbers of processes that have ended to new ones; the time tells
    /// them apart.
    started: (u32, u32),
}

impl Program {
    /// Fails when it has ended, also while its number still exists.
    pub(super) fn open(id: u32, access: PROCESS_ACCESS_RIGHTS) -> io::Result<(Self, OwnedHandle)> {
        let access = access | PROCESS_QUERY_LIMITED_INFORMATION;
        let mut path = vec![0; 32_768];
        let mut length = path.len() as u32;
        let mut started = FILETIME::default();
        let (mut a, mut b, mut c) = Default::default();
        let mut code = 0;
        // SAFETY: The buffers live until each call returns, and `length` is that of `path`.
        let process = unsafe {
            let process = own(OpenProcess(access, false, id)?);
            let path = PWSTR(path.as_mut_ptr());
            QueryFullProcessImageNameW(raw(&process), PROCESS_NAME_WIN32, path, &mut length)?;
            GetProcessTimes(raw(&process), &mut started, &mut a, &mut b, &mut c)?;
            // Unlike waiting, this is also allowed for programs with more rights.
            GetExitCodeProcess(raw(&process), &mut code)?;
            process
        };
        if code != STILL_ACTIVE.0 as u32 {
            return Err(io::ErrorKind::NotFound.into());
        }
        let path = HSTRING::from_wide(&path[..length as usize]).to_os_string();
        let program = Self {
            id,
            // Windows tells the path that it was started with, which may have short names.
            path: real(path.as_ref()),
            started: (started.dwHighDateTime, started.dwLowDateTime),
        };
        Ok((program, process))
    }

    /// The application itself or its launcher, not what works for it.
    pub fn is_application(&self) -> bool {
        self.is(PROGRAM)
    }

    /// Whether ending it, or removing its files, could leave files of the user half done.
    pub(super) fn is_elevated_helper(&self) -> bool {
        self.is(ELEVATED)
    }

    fn is(&self, name: &str) -> bool {
        self.path
            .file_name()
            .is_some_and(|own| same_name(own, name.as_ref()))
    }

    /// Ends it, if it is still the same program and Windows allows that.
    fn end(&self) {
        let access = PROCESS_TERMINATE | PROCESS_SYNCHRONIZE;
        if let Ok((program, process)) = Self::open(self.id, access)
            && program == *self
        {
            // SAFETY: The handle belongs to the program that was just compared.
            let _ = unsafe { TerminateProcess(raw(&process), 1) };
            let _ = wait(&[process.as_handle()], Some(Duration::from_secs(5)));
        }
    }
}

/// The programs in the folder of the installation that run now, except this one. Programs of
/// other users cannot be seen, except the one that has the rights of an administrator.
pub fn running(installation: &Installation) -> io::Result<Vec<Program>> {
    let root = real(installation.root());
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut programs = Vec::new();
    // SAFETY: The snapshot stays open, and `entry` has its size set, for all calls.
    unsafe {
        let snapshot = own(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut more = Process32FirstW(raw(&snapshot), &mut entry);
        while more.is_ok() {
            let id = entry.th32ProcessID;
            if id != 0 && id != std::process::id() {
                match Program::open(id, PROCESS_ACCESS_RIGHTS(0)) {
                    Ok((program, _)) if within(&program.path, &root) => programs.push(program),
                    // Another account may have given it its rights, and then Windows tells only
                    // the name. Rather wait for that of another installation.
                    Err(error) if error.raw_os_error() == Some(E_ACCESSDENIED.0) => {
                        let name = PathBuf::from(from_fixed(&entry.szExeFile));
                        let program = Program {
                            id,
                            path: name,
                            started: (0, 0),
                        };
                        if program.is_elevated_helper() {
                            programs.push(program);
                        }
                    }
                    _ => {}
                }
            }
            more = Process32NextW(raw(&snapshot), &mut entry);
        }
    }
    Ok(programs)
}

fn from_fixed(text: &[u16]) -> std::ffi::OsString {
    let end = text.iter().position(|unit| *unit == 0);
    HSTRING::from_wide(&text[..end.unwrap_or(text.len())]).to_os_string()
}

/// Waits until none of these programs runs, and returns those that still do.
pub(super) fn wait_until_gone(
    installation: &Installation,
    patience: Duration,
    concerned: impl Fn(&Program) -> bool,
) -> io::Result<Vec<Program>> {
    let since = Instant::now();
    loop {
        let mut programs = running(installation)?;
        programs.retain(&concerned);
        if programs.is_empty() || since.elapsed() >= patience {
            return Ok(programs);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[derive(Debug)]
pub enum CloseError {
    /// The application answers but does not want to close, which it does only while it changes
    /// files. The user has to wait, or cancel that.
    Refused(Vec<Program>),
    /// The application does not answer, or runs with more rights.
    NotResponding(Vec<Program>),
    Failed(io::Error),
}

/// Asks the application to close, like Windows does before it shuts down, and waits up to
/// about half a minute. Never ends it by force. Returns at once if it does not run.
pub fn close_application(installation: &Installation) -> Result<(), CloseError> {
    let versions = real(&installation.versions());
    // The launcher, which may still watch the first start of a version, ends with it.
    let is_open = |program: &Program| program.is_application() && within(&program.path, &versions);
    let mut open = running(installation).map_err(CloseError::Failed)?;
    open.retain(is_open);
    if open.is_empty() {
        return Ok(());
    }
    let shut_down = request_shutdown(&open).map_err(CloseError::Failed)?;
    // Windows reports what it was told; whether the programs run is what counts.
    let patience = if shut_down {
        Duration::from_secs(10)
    } else {
        Duration::ZERO
    };
    let left = wait_until_gone(installation, patience, is_open).map_err(CloseError::Failed)?;
    if left.is_empty() {
        Ok(())
    } else if !shut_down && left.iter().all(|program| answers(program.id)) {
        Err(CloseError::Refused(left))
    } else {
        Err(CloseError::NotResponding(left))
    }
}

/// Whether all of them agreed. The Restart Manager is given the processes, not the files they
/// use, so it never asks another program that has one of the files open.
fn request_shutdown(programs: &[Program]) -> io::Result<bool> {
    struct Session(u32);
    impl Drop for Session {
        fn drop(&mut self) {
            // SAFETY: The session was started and is not used again.
            let _ = unsafe { RmEndSession(self.0) };
        }
    }

    let processes: Vec<_> = programs
        .iter()
        .map(|program| RM_UNIQUE_PROCESS {
            dwProcessId: program.id,
            ProcessStartTime: FILETIME {
                dwHighDateTime: program.started.0,
                dwLowDateTime: program.started.1,
            },
        })
        .collect();
    let mut session = 0;
    let mut key = [0; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: The buffer has the documented size, and all data lives until each call returns.
    unsafe {
        RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())).ok()?;
        let session = Session(session);
        RmRegisterResources(session.0, None, Some(&processes), None).ok()?;
        match RmShutdown(session.0, 0, None) {
            ERROR_FAIL_SHUTDOWN | ERROR_FAIL_NOACTION_REBOOT => Ok(false),
            result => Ok(result.ok().map(|()| true)?),
        }
    }
}

/// Whether the program has windows and handles their messages.
fn answers(id: u32) -> bool {
    struct Search {
        id: u32,
        windows: u32,
        hung: bool,
    }
    unsafe extern "system" fn visit(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` hands on the pointer from below, which nothing else uses.
        let search = unsafe { &mut *(search.0 as *mut Search) };
        let mut id = 0;
        // SAFETY: Windows checks the handle, and the number lives until the call returns.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut id));
            if id == search.id {
                search.windows += 1;
                search.hung |= IsHungAppWindow(window).as_bool();
            }
        }
        true.into()
    }
    let mut search = Search {
        id,
        windows: 0,
        hung: false,
    };
    // SAFETY: `search` outlives the call, and `visit` knows its type.
    let searched = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut search as isize)) };
    searched.is_ok() && search.windows > 0 && !search.hung
}

/// Ends what works for the application and has not stopped with it, such as the program that an
/// assistant has started. For the uninstaller only: updates leave the old version in place.
/// Returns those that still run.
pub fn end_helpers(installation: &Installation, patience: Duration) -> io::Result<Vec<Program>> {
    let is_helper = |program: &Program| HELPERS.iter().any(|name| program.is(name));
    for program in wait_until_gone(installation, patience, is_helper)? {
        program.end();
    }
    wait_until_gone(installation, Duration::ZERO, is_helper)
}
