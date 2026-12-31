//! The helper itself: a program without a window that ends with its operation.

use super::pipe::{NAME, application, beside, open};
use super::process::Peer;
use super::serve::{Busy, Serve};
use super::{CONNECTIONS, folder};
use crate::disk::windows::WindowsDisk;
use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};
use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};

/// The only program that may give orders.
const APPLICATION: &str = "goodfiles.exe";

/// The application says at shorter intervals that it is still there.
const IDLE: Duration = Duration::from_secs(30 * 60);

/// Main function of the program. Its one argument is the name of the pipe.
pub fn run() -> ExitCode {
    // SAFETY: Both concern this process only. Libraries come from Windows from now on, and a
    // drive without a disk is an error, not a question on the screen.
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
        SetErrorMode(SEM_FAILCRITICALERRORS);
    }
    let mut arguments = std::env::args_os().skip(1);
    let served = match (
        arguments.next().and_then(|a| a.into_string().ok()),
        arguments.next(),
    ) {
        (Some(name), None) => beside(APPLICATION).and_then(|expected| serve(&name, &expected)),
        _ => Err(io::ErrorKind::InvalidInput.into()),
    };
    if served.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Ends this process soon after the application, also in the middle of a step that does not come
/// back, such as one on a network drive that does not answer. The application would begin to look
/// what happened when it is started again.
pub fn end_after(peer: Peer) {
    std::thread::spawn(move || {
        peer.wait();
        // Steps usually end by themselves when nobody hears their answers.
        std::thread::sleep(Duration::from_secs(1));
        std::process::exit(0);
    });
}

/// Returns when the application has closed all connections. Obeys nobody but a process that runs
/// the program `expected`, see `trust`.
pub fn serve(name: &str, expected: &Path) -> io::Result<()> {
    let number = name.strip_prefix(NAME).unwrap_or_default();
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let pipes = (0..CONNECTIONS)
        .map(|_| open(name))
        .collect::<io::Result<Vec<_>>>()?;
    // `trust` holds the file until the end.
    let (peer, _file) = application(&pipes, expected)?;
    end_after(peer);
    let busy = Arc::new(Busy::new());
    let watched = busy.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(60));
            let idle = watched.idle_since();
            if idle.is_some_and(|since| since.elapsed() > IDLE) {
                std::process::exit(0);
            }
        }
    });
    let serve = Serve {
        disk: &WindowsDisk,
        read: folder::read,
        user: crate::recycle::user().unwrap_or_default(),
        busy: &busy,
    };
    std::thread::scope(|scope| {
        for pipe in pipes {
            // A connection that fails is closed, and the application notices that.
            scope.spawn(|| serve.serve(pipe));
        }
    });
    Ok(())
}
