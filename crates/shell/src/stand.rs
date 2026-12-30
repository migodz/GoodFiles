//! A place for windows that code of other applications draws.

use crate::execute::handle;
use crate::items;
use gf_runtime::{NativeWindow, Result};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetWindowRect, WS_EX_APPWINDOW, WS_OVERLAPPED,
};
use windows::core::w;

/// An invisible window of this thread at the place of `owner`. Windows that code of other
/// applications draws belong to it and not to `owner`: a window shares its input with its
/// owner, so an extension that hangs would stop that one as well.
pub struct Stand(pub HWND);

impl Stand {
    pub fn at(owner: NativeWindow) -> Result<Self> {
        let mut place = RECT::default();
        // SAFETY: plain calls; `place` lives until they return and stays empty without a window.
        unsafe {
            let _ = GetWindowRect(handle(owner), &mut place);
            CreateWindowExW(
                // As File Explorer does it: listed when the person switches between windows.
                WS_EX_APPWINDOW,
                w!("STATIC"),
                None,
                WS_OVERLAPPED,
                i32::midpoint(place.left, place.right),
                i32::midpoint(place.top, place.bottom),
                0,
                0,
                None,
                None,
                None,
                None,
            )
        }
        .map(Self)
        .map_err(|cause| items::error(&cause))
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        // SAFETY: our own window, which nothing uses after this.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible};

    #[test]
    fn a_stand_is_invisible_and_goes_with_its_value() {
        let stand = Stand::at(0).unwrap();
        let window = stand.0;
        // SAFETY: plain calls.
        let of = |window| unsafe {
            (
                IsWindow(Some(window)).as_bool(),
                IsWindowVisible(window).as_bool(),
            )
        };
        assert_eq!(of(window), (true, false));
        drop(stand);
        assert!(!of(window).0);
    }
}
