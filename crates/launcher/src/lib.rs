//! Starts the current version of the application. After an update it stays until the new
//! version reports that it works, and takes it back when it does not.

use gf_install::{Attempt, Installation};
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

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

const PAUSE: Duration = Duration::from_millis(100);

/// Returns as soon as the application runs, or, after an update, as soon as it works.
pub fn start(
    installation: &Installation,
    args: impl IntoIterator<Item = OsString>,
    patience: Patience,
) -> io::Result<()> {
    let mut args: Vec<_> = args.into_iter().collect();
    if args.first().is_some_and(|first| first == AFTER_EXIT) {
        args.remove(0);
        wait_for_exit(installation, patience.exit)?;
    }
    loop {
        let (version, child) = match begin(installation, &args) {
            Ok(Started::Known) => return Ok(()),
            Ok(Started::New { version, child }) => (version, child),
            // The version is gone or damaged. Another one is better than none.
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let newest = installation.newest()?;
                if installation.state()?.current == newest.current {
                    return Err(error);
                }
                installation.change(|state| *state = newest)?;
                continue;
            }
            Err(error) => return Err(error),
        };
        let outcome = match child {
            Ok(child) => watch(installation, child, patience.first_start),
            Err(_) => Outcome::Fails,
        };
        let taken_back = installation.change(|state| {
            // It may have reported in the last moment.
            if state.current != version || state.trial.is_none() {
                return false;
            }
            match outcome {
                Outcome::Works => {}
                Outcome::Closed => state.undecided(),
                Outcome::Fails => state.take_back(),
            }
            outcome == Outcome::Fails
        })?;
        if !taken_back {
            return Ok(());
        }
    }
}

enum Started {
    /// A version that has worked before, or the running application, which gets the arguments.
    Known,
    /// The first start after an update.
    New {
        version: String,
        child: io::Result<Child>,
    },
}

fn begin(installation: &Installation, args: &[OsString]) -> io::Result<Started> {
    let start = |version: &str| {
        let child = Command::new(installation.program(version))
            .args(args)
            .spawn()?;
        come_to_front(&child);
        Ok(child)
    };
    let state = installation.state()?;
    if state.next.is_none() && state.trial.is_none() {
        // Nearly every start: read one file, start one program.
        start(&state.current)?;
        return Ok(Started::Known);
    }
    // Held until the program runs, so that a second start at the same moment sees it.
    let lock = installation.lock()?;
    let before = installation.state()?;
    let mut state = before.clone();
    let attempt = if installation.runs(&state.current) {
        // The new process hands its arguments to the running one, which must understand them.
        Attempt::Plain
    } else {
        state.begin(|name| installation.has(name))
    };
    // Stored first: a version that takes the computer down with it counts as well.
    if state != before {
        lock.store(&state)?;
    }
    let child = start(&state.current);
    match attempt {
        Attempt::Plain => child.map(|_| Started::Known),
        Attempt::Watched => Ok(Started::New {
            version: state.current,
            child,
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Works,
    /// Closed without a failure before it could report.
    Closed,
    Fails,
}

fn watch(installation: &Installation, mut child: Child, patience: Duration) -> Outcome {
    let since = Instant::now();
    loop {
        let exit = child.try_wait();
        if installation
            .state()
            .is_ok_and(|state| state.trial.is_none())
        {
            return Outcome::Works;
        }
        match exit {
            Ok(Some(status)) if status.success() => return Outcome::Closed,
            Ok(Some(_)) => return Outcome::Fails,
            _ if since.elapsed() >= patience => {
                let _ = child.kill();
                let _ = child.wait();
                return Outcome::Fails;
            }
            _ => std::thread::sleep(PAUSE),
        }
    }
}

fn wait_for_exit(installation: &Installation, patience: Duration) -> io::Result<()> {
    let version = installation.state()?.current;
    let since = Instant::now();
    while installation.runs(&version) && since.elapsed() < patience {
        std::thread::sleep(PAUSE);
    }
    Ok(())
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
