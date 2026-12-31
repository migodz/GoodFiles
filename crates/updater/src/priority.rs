//! The background mode of Windows: the thread uses the processor, the disk and the memory only
//! when nobody else needs them.
//!
//! Whoever waits for a lock of a thread in this mode may wait long, so it must not be on while
//! the thread holds one that the window or the launcher needs, see [`lifted`].

/// The calling thread is in background mode until this is dropped.
pub struct Background(bool);

impl Background {
    pub fn begin() -> Self {
        Self(switch(true))
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        if self.0 {
            switch(false);
        }
    }
}

/// Leaves the background mode, if it is on, during `work`.
pub fn lifted<R>(work: impl FnOnce() -> R) -> R {
    let was_on = switch(false);
    let result = work();
    if was_on {
        switch(true);
    }
    result
}

/// Whether this changed anything.
#[cfg(windows)]
fn switch(on: bool) -> bool {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        THREAD_MODE_BACKGROUND_END,
    };
    let mode = if on {
        THREAD_MODE_BACKGROUND_BEGIN
    } else {
        THREAD_MODE_BACKGROUND_END
    };
    // SAFETY: The handle always stands for the calling thread. Fails when nothing changes.
    unsafe { SetThreadPriority(GetCurrentThread(), mode) }.is_ok()
}

/// Has no effect, but remembers the mode for the tests.
#[cfg(not(windows))]
fn switch(on: bool) -> bool {
    use std::cell::Cell;
    thread_local!(static IS_ON: Cell<bool> = const { Cell::new(false) });
    IS_ON.replace(on) != on
}

#[cfg(test)]
pub fn is_background() -> bool {
    let is_on = switch(false);
    if is_on {
        switch(true);
    }
    is_on
}

/// Wine has no background mode and says so. Every Windows that the application supports has it.
#[cfg(test)]
pub fn is_supported() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::ERROR_INVALID_PARAMETER;
        let is_on = Background::begin().0;
        is_on || windows::core::Error::from_thread().code() != ERROR_INVALID_PARAMETER.to_hresult()
    }
    #[cfg(not(windows))]
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_ends_and_can_be_lifted() {
        if !is_supported() {
            return;
        }
        assert!(!is_background());
        assert!(!lifted(is_background), "stays off");
        assert!(!is_background());
        let background = Background::begin();
        assert!(is_background());
        assert!(!lifted(is_background));
        assert!(!lifted(|| lifted(is_background)));
        assert!(is_background());
        drop(background);
        assert!(!is_background());
    }
}
