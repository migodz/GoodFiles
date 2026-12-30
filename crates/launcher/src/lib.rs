//! Starts the current version of the application. After an update it stays until the new
//! version reports that it works, and takes it back when it does not.
//!
//! Whatever goes wrong with the update, a version that has worked before must start.

use gf_install::{Attempt, Installation, State};
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::process::{Child, Command};
use std::time::Duration;

/// First argument when the application starts the launcher to install an update: waits until
/// the application has closed.
pub const AFTER_EXIT: &str = "--after-exit";

#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// For a new version to report that it works. The first start of WebView2 after Windows
    /// has started takes up to 20 seconds on slow computers.
    pub first_start: Duration,
    /// For the application to close. Another user session may keep it open; then the update
    /// waits for a later start.
    pub exit: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            first_start: Duration::from_secs(120),
            exit: Duration::from_secs(30),
        }
    }
}

/// Returns as soon as the application runs, or, after an update, as soon as it works.
pub fn start(
    installation: &Installation,
    args: impl IntoIterator<Item = OsString>,
    patience: Patience,
) -> io::Result<()> {
    let mut args: Vec<_> = args.into_iter().collect();
    if args.first().is_some_and(|first| first == AFTER_EXIT) {
        args.remove(0);
        if let Some(version) = installation.running(&[]) {
            wait_until(patience.exit, || !installation.runs(&version));
        }
    }
    let mut launch = Launch {
        installation,
        args,
        given_up: Vec::new(),
    };

    // Nearly every start: read one file, start one program.
    if let Ok(Some(state)) = installation.stored()
        && state.next.is_none()
        && state.trial.is_none()
    {
        match launch.version(&state.current) {
            Err(error) if is_damaged(&error) => {}
            result => return result.map(drop),
        }
    }

    // One at a time from here: a second start during a first start waits for its outcome, then
    // starts the version that has remained.
    let mut turn = None;
    wait_until(patience.first_start * 2, || {
        turn = installation.turn().transpose();
        turn.is_some()
    });
    let Some(Ok(_turn)) = turn else {
        return launch.without_update();
    };
    loop {
        if let Some(started) = launch.next(patience.first_start) {
            return started;
        }
    }
}

struct Launch<'a> {
    installation: &'a Installation,
    args: Vec<OsString>,
    /// Versions that did not start or did not work. Each is tried once.
    given_up: Vec<String>,
}

impl Launch<'_> {
    /// `None` when the choice has changed and has to be made again.
    fn next(&mut self, patience: Duration) -> Option<io::Result<()>> {
        if self.installation.running(&self.given_up).is_some() {
            return Some(self.without_update());
        }
        // Stored before the start: a version that takes the computer down counts as well.
        let begun = self.installation.change(|state| {
            let attempt = state.begin(|name| self.installation.has(name));
            (state.current.clone(), attempt)
        });
        let Ok((version, attempt)) = begun else {
            return Some(self.without_update());
        };
        match (attempt, self.version(&version)) {
            (Attempt::Plain, Ok(_)) => Some(Ok(())),
            (Attempt::Plain, Err(error)) if is_damaged(&error) => {
                self.given_up.push(version);
                match self.other() {
                    Ok(other) if self.installation.set(&other).is_ok() => None,
                    Ok(_) => Some(self.without_update()),
                    Err(_) => Some(Err(error)),
                }
            }
            (Attempt::Plain, Err(error)) => Some(Err(error)),
            (Attempt::Watched, Ok(child)) => self.watch(&version, child, patience),
            (Attempt::Watched, Err(error)) => self.take_back(&version, None, &error.to_string()),
        }
    }

    /// Waits for the answer of a new version.
    fn watch(
        &mut self,
        version: &str,
        mut child: Child,
        patience: Duration,
    ) -> Option<io::Result<()>> {
        let mut exit = None;
        wait_until(patience, || {
            exit = child.try_wait().ok().flatten();
            exit.is_some() || !self.is_on_trial(version)
        });
        if !self.is_on_trial(version) {
            return Some(Ok(()));
        }
        match exit {
            // Closed before it could answer, which says nothing about it.
            Some(status) if status.success() => {
                let _ = self.installation.change(|state| state.undecided());
                Some(Ok(()))
            }
            Some(status) => self.take_back(version, None, &status.to_string()),
            None => self.take_back(version, Some(child), "no answer"),
        }
    }

    fn take_back(
        &mut self,
        version: &str,
        child: Option<Child>,
        reason: &str,
    ) -> Option<io::Result<()>> {
        let taken = self.installation.change(|state| {
            // It may have answered in the last moment.
            let on_trial = state.current == version && state.trial.is_some();
            if on_trial {
                state.take_back(reason);
            }
            on_trial
        });
        match (&taken, child) {
            (Ok(false), _) => return Some(Ok(())),
            // Nothing can be stored, so its answer could not be either. Perhaps it works, and
            // ending it could interrupt the user.
            (Err(_), Some(_)) => return Some(Ok(())),
            (_, None) => {}
            (Ok(true), Some(mut child)) => {
                let _ = child.kill();
                // It does nothing any more, even if Windows cannot remove it yet.
                wait_until(END, || child.try_wait().is_ok_and(|exit| exit.is_some()));
            }
        }
        self.given_up.push(version.into());
        match taken {
            Ok(_) => None,
            Err(_) => Some(self.without_update()),
        }
    }

    /// Changes nothing. Two versions must not use the same data, so the one that runs gets the
    /// arguments. Without one, starts what has worked before and leaves the update for a later
    /// start.
    fn without_update(&mut self) -> io::Result<()> {
        if let Some(running) = self.installation.running(&self.given_up) {
            return self.version(&running).map(drop);
        }
        let mut state = match self.installation.state() {
            Ok(state) => state,
            Err(_) => self.other()?,
        };
        loop {
            let known = match state.trial {
                Some(trial) => trial.previous,
                None => state.current,
            };
            match self.version(&known) {
                Err(error) if is_damaged(&error) => {
                    self.given_up.push(known);
                    state = self.other().map_err(|_| error)?;
                }
                result => return result.map(drop),
            }
        }
    }

    /// What to start instead of the versions that did not work.
    fn other(&self) -> io::Result<State> {
        let failed = self
            .installation
            .state()
            .ok()
            .and_then(|state| state.failed);
        let mut except: Vec<_> = self.given_up.iter().map(String::as_str).collect();
        except.extend(failed.iter().map(|failed| failed.version.as_str()));
        let other = self.installation.other(&except)?;
        Ok(State { failed, ..other })
    }

    fn is_on_trial(&self, version: &str) -> bool {
        // An error passes or is noticed when the outcome is stored.
        self.installation.state().map_or(true, |state| {
            state.current == version && state.trial.is_some()
        })
    }

    fn version(&self, version: &str) -> io::Result<Child> {
        let program = self.installation.program(version);
        let mut attempts = 0;
        loop {
            match Command::new(&program).args(&self.args).spawn() {
                Ok(child) => {
                    come_to_front(&child);
                    return Ok(child);
                }
                Err(error) if is_damaged(&error) => return Err(error),
                // A virus scanner may still look at the new files.
                Err(_) if attempts < 10 => {
                    attempts += 1;
                    std::thread::sleep(PAUSE);
                }
                Err(error) => return Err(error),
            }
        }
    }
}

/// Whether the files are to blame, and not the computer.
pub fn is_damaged(error: &io::Error) -> bool {
    /// "Not a valid application", and the same for another kind of processor.
    const NO_PROGRAM: [i32; 2] = if cfg!(windows) { [193, 216] } else { [8, 8] };
    error.kind() == ErrorKind::NotFound
        || error
            .raw_os_error()
            .is_some_and(|code| NO_PROGRAM.contains(&code))
}

const PAUSE: Duration = Duration::from_millis(100);

/// For a program that was ended by force.
const END: Duration = Duration::from_secs(5);

/// Counts pauses instead of reading a clock: the time while the computer sleeps is not the
/// fault of the application.
fn wait_until(patience: Duration, mut done: impl FnMut() -> bool) {
    for _ in 0..patience.as_millis() / PAUSE.as_millis() {
        if done() {
            return;
        }
        std::thread::sleep(PAUSE);
    }
}

/// Windows lets only the program that the user has just started show its window in front, and
/// that is the launcher.
#[cfg(windows)]
fn come_to_front(child: &Child) {
    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    // SAFETY: Takes a plain number. It fails when the launcher has no such right itself.
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
}

#[cfg(not(windows))]
fn come_to_front(_: &Child) {}
