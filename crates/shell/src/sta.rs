//! Threads for the parts of Windows that need a single-threaded apartment.

use crate::items;
use gf_contracts::ErrorCode;
use gf_runtime::Result;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::Shell::{SHCreateThreadRef, SHSetThreadRef};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, TranslateMessage,
};

/// The apartment of this thread, for as long as the value lives. Release COM objects first.
pub struct Apartment(std::marker::PhantomData<*const ()>);

impl Apartment {
    pub fn enter() -> Result<Self> {
        // SAFETY: a plain call; `drop` takes it back on the same thread, because the value
        // stays in the thread that made it.
        unsafe { OleInitialize(None) }.map_err(|error| items::error(&error))?;
        Ok(Self(std::marker::PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: belongs to the call in `enter`.
        unsafe { OleUninitialize() };
    }
}

/// Runs `task` on a new thread in an apartment of its own, and waits for its answer. The thread
/// then stays until nothing refers to it any more: some functions open windows on threads of
/// the shell, or leave an application to fetch objects of this thread later.
///
/// Code of another application that Windows loads there and that hangs holds only this request.
/// Code that crashes takes the whole process with it, and so does code that hangs while it is
/// loaded: menus with extensions of other applications belong into the isolated process.
pub fn run<T: Send + 'static>(task: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    run_and_keep(|| (task(), ()))
}

/// The same with something that the thread keeps to its end.
pub fn run_and_keep<T: Send + 'static, K>(
    task: impl FnOnce() -> (Result<T>, K) + Send + 'static,
) -> Result<T> {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let _apartment = match Apartment::enter() {
            Ok(apartment) => apartment,
            Err(error) => {
                let _ = done.send(Err(error));
                return;
            }
        };
        // Threads of the shell hold a reference while they run.
        let users = AtomicI32::new(0);
        let mut reference = None;
        // SAFETY: `users` outlives all references, because the loop below waits for them.
        let counted = unsafe {
            SHCreateThreadRef(users.as_ptr(), &mut reference)
                .and_then(|()| SHSetThreadRef(reference.as_ref()))
        };
        if let Err(cause) = counted {
            let _ = done.send(Err(items::error(&cause)));
            return;
        }
        let (answer, _kept) = task();
        let _ = done.send(answer);
        // SAFETY: a plain call.
        let _ = unsafe { SHSetThreadRef(None) };
        drop(reference);
        while users.load(Ordering::Acquire) > 0 {
            handle_messages();
        }
    });
    result
        .recv()
        .unwrap_or_else(|_| Err(ErrorCode::Internal.into()))
}

/// Waits for messages of this thread, but not for ever: the last reference may go without one.
fn handle_messages() {
    let mut message = MSG::default();
    // SAFETY: the usual loop; `message` outlives every call.
    unsafe {
        MsgWaitForMultipleObjectsEx(None, 1000, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use windows::Win32::UI::Shell::SHGetThreadRef;

    /// The thread is seen to end by a value that belongs to it.
    #[test]
    fn the_thread_stays_while_a_window_uses_it() {
        thread_local! {
            static OF_THREAD: std::cell::OnceCell<mpsc::Sender<()>> = const { std::cell::OnceCell::new() };
        }
        let (alive, ended) = mpsc::channel::<()>();
        let (close, closed) = mpsc::channel::<()>();
        run(move || {
            OF_THREAD.with(|cell| cell.set(alive).unwrap());
            // SAFETY: a plain call. The reference counts atomically, so any thread may drop it.
            let used = Sent(unsafe { SHGetThreadRef() }.unwrap());
            std::thread::spawn(move || {
                let used = used;
                let _ = closed.recv();
                drop(used);
            });
            Ok(())
        })
        .unwrap();
        let limit = Duration::from_millis(1500);
        assert_eq!(
            ended.recv_timeout(limit),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        close.send(()).unwrap();
        let limit = Duration::from_secs(5);
        let end = ended.recv_timeout(limit);
        assert_eq!(end, Err(mpsc::RecvTimeoutError::Disconnected));
    }

    struct Sent(#[allow(dead_code)] windows::core::IUnknown);
    // SAFETY: see its only use.
    unsafe impl Send for Sent {}
}
