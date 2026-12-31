use super::win::{known_folder, own, raw};
use std::io;
use std::marker::PhantomData;
use std::os::windows::io::OwnedHandle;
use windows::Win32::Foundation::{E_ACCESSDENIED, WAIT_ABANDONED, WAIT_FAILED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::Shell::FOLDERID_LocalAppData;
use windows::core::HSTRING;

/// Only one program at a time installs or removes the application of a user, wherever it is.
/// What was there before, and what has to be undone, would otherwise change in between. Ends with
/// the process at the latest.
pub struct Turn {
    mutex: OwnedHandle,
    /// Belongs to this thread.
    _thread: PhantomData<*const ()>,
}

impl Turn {
    /// Waits for the others as long as `go_on` wants to, which it is asked ten times a second.
    pub fn wait(mut go_on: impl FnMut() -> bool) -> io::Result<Option<Self>> {
        // For all sessions of this user. The name may not have any backslash of its own.
        let user = known_folder(&FOLDERID_LocalAppData)?;
        let user = user.to_string_lossy().to_lowercase().replace('\\', "/");
        let name = HSTRING::from(format!(r"Global\GoodFiles.Setup:{user}"));
        loop {
            // SAFETY: The name lives until the call returns.
            match unsafe { CreateMutexW(None, false, &name) } {
                Ok(mutex) => {
                    let mutex = own(mutex);
                    // SAFETY: The handle is open.
                    match unsafe { WaitForSingleObject(raw(&mutex), 100) } {
                        // Abandoned: the other one was ended by force.
                        WAIT_OBJECT_0 | WAIT_ABANDONED => {
                            return Ok(Some(Self {
                                mutex,
                                _thread: PhantomData,
                            }));
                        }
                        WAIT_FAILED => return Err(io::Error::last_os_error()),
                        _ => {}
                    }
                }
                // Of one that runs as an administrator.
                Err(error) if error.code() == E_ACCESSDENIED => {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                Err(error) => return Err(error.into()),
            }
            if !go_on() {
                return Ok(None);
            }
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: This thread has it, since the value cannot leave the thread.
        let _ = unsafe { ReleaseMutex(raw(&self.mutex)) };
    }
}
