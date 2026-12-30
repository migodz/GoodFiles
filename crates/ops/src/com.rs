//! Runs code that uses the Windows shell.
//!
//! Shell objects belong to one thread, which must have been prepared for them. The threads
//! here are used for nothing else. A call that hangs, for example on a network drive that is
//! gone, keeps its own thread and holds up no other call.

use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, mpsc};
use std::time::Duration;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SetThreadErrorMode, THREAD_ERROR_MODE,
};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN};
use windows::core::PCWSTR;

type Job = Box<dyn FnOnce() + Send>;

/// Threads that wait for work, each under a number of its own.
type Idle = Mutex<Vec<(u64, mpsc::Sender<Job>)>>;

static IDLE: Idle = Mutex::new(Vec::new());

/// A run of many small calls keeps its thread; after that nothing stays behind.
const PATIENCE: Duration = Duration::from_secs(2);

/// Runs `job` on a shell thread and waits for its result.
pub fn run<T: Send + 'static>(job: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let (send, result) = mpsc::sync_channel(1);
    let mut job: Job = Box::new(move || {
        let _ = send.send(job());
    });
    loop {
        let idle = lock(&IDLE).pop();
        match idle {
            // A thread that is in the list waits; only one that broke off gives the job back.
            Some((_, thread)) => match thread.send(job) {
                Ok(()) => break,
                Err(mpsc::SendError(back)) => job = back,
            },
            None => {
                std::thread::Builder::new()
                    .name("shell".into())
                    .spawn(move || work(job))
                    .map_err(|e| ErrorInfo::from_io(&e))?;
                break;
            }
        }
    }
    // Nothing arrives when the job panicked.
    result
        .recv()
        .unwrap_or_else(|_| Err(ErrorCode::Internal.into()))
}

fn lock(idle: &Idle) -> MutexGuard<'_, Vec<(u64, mpsc::Sender<Job>)>> {
    idle.lock().unwrap_or_else(|e| e.into_inner())
}

fn work(first: Job) {
    let _quiet = Quiet::new();
    // SAFETY: It concerns this thread only.
    let ready =
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok() };
    if !ready {
        return;
    }
    let _end = End;
    let mut job = first;
    loop {
        job();
        let Some(next) = next(&IDLE, PATIENCE) else {
            return;
        };
        job = next;
    }
}

/// Waits for the next job of this thread.
fn next(idle: &Idle, patience: Duration) -> Option<Job> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let own = NUMBER.fetch_add(1, Relaxed);
    let (send, receive) = mpsc::channel();
    lock(idle).push((own, send));
    if let Ok(job) = receive.recv_timeout(patience) {
        return Some(job);
    }
    let mut idle = lock(idle);
    if let Some(place) = idle.iter().position(|(number, _)| *number == own) {
        idle.remove(place);
        return None;
    }
    // Somebody took this thread out of the list just now, and its job is on the way.
    drop(idle);
    receive.recv().ok()
}

/// While it lives, a drive without a disk is an error for this thread, not a question on the
/// screen.
pub struct Quiet(THREAD_ERROR_MODE);

impl Quiet {
    pub fn new() -> Self {
        let mut before = THREAD_ERROR_MODE::default();
        // SAFETY: It concerns this thread only, and `before` receives the old mode.
        let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&mut before)) };
        Self(before)
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        // SAFETY: As above.
        let _ = unsafe { SetThreadErrorMode(self.0, None) };
    }
}

struct End;

impl Drop for End {
    fn drop(&mut self) {
        // SAFETY: Follows the successful `CoInitializeEx` of this thread.
        unsafe { CoUninitialize() };
    }
}

/// The item at a path in the ordinary form, see [`crate::paths::shown`].
pub fn item(path: &str) -> windows::core::Result<IShellItem> {
    let path = wide(path);
    // SAFETY: `path` ends with a zero and outlives the call.
    unsafe { SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None) }
}

pub fn display_name(item: &IShellItem, form: SIGDN) -> Option<String> {
    // SAFETY: The text belongs to the caller, who frees it.
    unsafe {
        let text = item.GetDisplayName(form).ok()?;
        let name = text.to_string().ok();
        CoTaskMemFree(Some(text.as_ptr().cast()));
        name
    }
}

/// UTF-16 with a zero at the end.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

pub fn failed(error: &windows::core::Error) -> ErrorInfo {
    ErrorInfo::from_io(&std::io::Error::from_raw_os_error(error.code().0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_that_hangs_or_fails_does_not_hold_up_others() {
        let (release, blocked) = mpsc::channel::<()>();
        let hanging = std::thread::spawn(move || {
            run(move || {
                let _ = blocked.recv();
                Ok(())
            })
        });
        for number in 0..20 {
            assert_eq!(run(move || Ok(number)).unwrap(), number);
        }
        assert!(run::<()>(|| panic!("one failing call")).is_err());
        assert_eq!(run(|| Ok(1)).unwrap(), 1);
        drop(release);
        hanging.join().unwrap().unwrap();
    }

    #[test]
    fn no_job_is_lost_when_a_thread_stops_waiting() {
        static IDLE: Idle = Mutex::new(Vec::new());
        let done = std::sync::Arc::new(AtomicU64::new(0));
        let (mut sent, mut alone) = (0, 0);
        for round in 0..400 {
            let patience = Duration::from_millis(1);
            let waiting = std::thread::spawn(move || next(&IDLE, patience).map(|job| job()));
            // Hits the end of the wait more or less exactly.
            std::thread::sleep(Duration::from_micros(800 + round));
            let thread = lock(&IDLE).pop();
            if let Some((_, thread)) = thread {
                let done = done.clone();
                let job = move || {
                    done.fetch_add(1, Relaxed);
                };
                thread.send(Box::new(job)).unwrap();
                sent += 1;
            }
            alone += u64::from(waiting.join().unwrap().is_none());
        }
        // A thread can begin to wait after its turn; then nobody gave it a job.
        assert_eq!((done.load(Relaxed), sent + alone), (sent, 400));
    }
}
