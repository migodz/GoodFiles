//! Runs code that uses the Windows shell.
//!
//! Shell objects belong to one thread, which must have been prepared for them. The threads
//! here are used for nothing else. A call that hangs, for example on a network drive that is
//! gone, keeps its own thread and holds up no other call.

use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::{Mutex, mpsc};
use std::time::Duration;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN};
use windows::core::PCWSTR;

type Job = Box<dyn FnOnce() + Send>;

/// Threads that wait for work.
static IDLE: Mutex<Vec<mpsc::Sender<Job>>> = Mutex::new(Vec::new());

/// A run of many small calls keeps its thread; after that nothing stays behind.
const PATIENCE: Duration = Duration::from_secs(2);

/// Runs `job` on a shell thread and waits for its result.
pub fn run<T: Send + 'static>(job: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let (send, result) = mpsc::sync_channel(1);
    let mut job: Job = Box::new(move || {
        let _ = send.send(job());
    });
    loop {
        let idle = IDLE.lock().unwrap_or_else(|e| e.into_inner()).pop();
        match idle {
            // The thread may have ended just now, then the job comes back.
            Some(thread) => match thread.send(job) {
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

fn work(first: Job) {
    // A drive without a disk is an error, not a question on the screen.
    // SAFETY: Both calls concern this thread only.
    let ready = unsafe {
        let _ = SetThreadErrorMode(SEM_FAILCRITICALERRORS, None);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok()
    };
    if !ready {
        return;
    }
    let _end = End;
    let mut job = first;
    loop {
        job();
        let (send, receive) = mpsc::channel();
        IDLE.lock().unwrap_or_else(|e| e.into_inner()).push(send);
        match receive.recv_timeout(PATIENCE) {
            Ok(next) => job = next,
            Err(_) => return,
        }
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
}
