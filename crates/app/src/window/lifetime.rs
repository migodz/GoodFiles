//! Which windows there are: those of the last run and those that the person opens,
//! and what is kept when they close.

use super::opening::Opening;
use super::{Problem, Window, Windows, show_error, windows};
use crate::state::{Saved, SavedWindow};
use std::cmp::Reverse;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Several changes in a row are stored once.
const SAVE_DELAY_MS: u32 = 500;
pub const SAVE_TIMER: usize = 2;

/// Opens one more window. Call on the window thread.
pub fn open_another(folder: Option<PathBuf>) {
    let Some(windows) = windows() else { return };
    let place = windows.last_used().and_then(|window| window.next_place());
    let opened = windows.open(Opening {
        saved: SavedWindow { placement: place },
        folder,
        ..Opening::default()
    });
    if let Err(error) = opened {
        show_error(None, Problem::Window, &error.to_string());
    }
}

impl Windows {
    /// The first window, at the place of the last run. The others follow when it has appeared.
    pub fn open_first(&self, saved: Saved, folder: Option<PathBuf>) -> windows::core::Result<()> {
        let mut saved = saved.windows.into_iter();
        let first = saved.next().unwrap_or_default();
        self.rest.replace(saved.collect());
        let opened = self.open(Opening {
            saved: first,
            folder,
            quiet: false,
        });
        // Without a window an error follows, and the notice must not appear beside it.
        self.first_wait.take();
        opened.map(drop)
    }

    /// Opens the further windows of the last run, once there is one that they are behind.
    pub fn open_rest(&self) {
        for saved in self.rest.take() {
            // One window less is no reason to stop; where it was is only a convenience.
            let _ = self.open(Opening {
                saved,
                quiet: true,
                ..Opening::default()
            });
        }
    }

    pub(super) fn last_used(&self) -> Option<Rc<Window>> {
        let windows = self.all().into_iter();
        windows.max_by_key(|window| window.contents.used.get())
    }

    pub(super) fn used(&self, window: &Window) {
        let now = self.clock.get() + 1;
        self.clock.set(now);
        window.contents.used.set(now);
    }

    /// Closes a window. The last one is kept for the next start.
    pub(super) fn close(&self, window: &Window) {
        if self.all().iter().all(|other| other.id == window.id) {
            self.save();
        } else {
            self.expect_save();
        }
        destroy(window);
    }

    /// Ends the message loop when nothing is open.
    pub fn end_when_empty(&self) {
        if self.open.borrow().is_empty() && !self.ended.get() {
            self.leaving.set(true);
            // SAFETY: posts a message to this thread.
            unsafe { PostQuitMessage(0) };
        }
    }

    /// Something that is kept has changed.
    pub fn expect_save(&self) {
        if !self.save_expected.replace(true) {
            // SAFETY: a timer of a live window of this thread.
            unsafe { SetTimer(Some(self.dispatcher), SAVE_TIMER, SAVE_DELAY_MS, None) };
        }
    }

    pub fn save(&self) {
        // SAFETY: as above. Fails when no timer runs.
        let _ = unsafe { KillTimer(Some(self.dispatcher), SAVE_TIMER) };
        self.save_expected.set(false);
        if self.leaving.get() {
            return;
        }
        let mut open = self.all();
        open.sort_by_key(|window| Reverse(window.contents.used.get()));
        // Without a window, the ones that were there last are still the ones to restore.
        if !open.is_empty() {
            let mut saved: Vec<_> = open.iter().map(|window| window.saved()).collect();
            saved.extend(self.rest.borrow().iter().cloned());
            self.store.save(Saved { windows: saved });
        }
    }

    /// Windows ends the session; the process can be gone right after this.
    pub fn session_ends(&self) {
        self.save();
        self.store.finish(Duration::from_secs(1));
    }
}

fn destroy(window: &Window) {
    // SAFETY: a plain call on a window of this thread.
    let _ = unsafe { DestroyWindow(window.handle) };
}

impl Window {
    pub fn saved(&self) -> SavedWindow {
        SavedWindow {
            placement: self.placement(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Placement;
    use crate::window::tests::TestWindows;
    use windows::Win32::Foundation::WPARAM;

    /// Tells the windows of a test apart.
    fn at(left: i32) -> Placement {
        Placement {
            left,
            top: 40,
            width: 900,
            height: 620,
            dpi: 96,
            maximized: false,
        }
    }

    fn open(test: &TestWindows, left: i32) -> Rc<Window> {
        let window = test.open();
        assert!(window.place(at(left)));
        window
    }

    fn places(windows: impl IntoIterator<Item = SavedWindow>) -> Vec<i32> {
        let places = windows.into_iter().filter_map(|window| window.placement);
        places.map(|place| place.left).collect()
    }

    #[test]
    fn a_window_that_was_closed_before_the_others_does_not_return() {
        let test = TestWindows::new("several");
        let first = open(&test, 10);
        open(&test, 20);
        let third = open(&test, 30);
        test.windows.used(&first);
        test.windows.save();
        // The one used last comes first, because it is in front.
        assert_eq!(places(test.stored()), [10, 30, 20]);

        test.windows.close(&third);
        // Windows may have activated either of them.
        test.windows.used(&first);
        test.windows.save();
        assert_eq!(places(test.stored()), [10, 20]);
        // The process may be gone after this, so all of them are kept, as they are now.
        assert!(first.place(at(40)));
        test.windows.session_ends();
        assert_eq!(places(test.stored()), [40, 20]);
    }

    #[test]
    fn all_windows_of_the_last_run_come_back_behind_the_first() {
        let test = TestWindows::new("rest");
        let windows = [10, 20, 30].map(|left| SavedWindow {
            placement: Some(at(left)),
        });
        let saved = Saved {
            windows: windows.into(),
        };
        test.windows.open_first(saved, None).unwrap();
        let [first] = &test.windows.all()[..] else {
            panic!("the others must wait")
        };
        // Nothing is lost when the application ends before they are there.
        test.windows.save();
        assert_eq!(places(test.stored()), [10, 20, 30]);

        test.ready(first);
        let all = test.windows.all();
        assert_eq!(places(all.iter().map(|w| w.saved())), [10, 20, 30]);
        assert!(!all[1].contents.shown.get());
    }

    #[test]
    fn the_end_of_the_session_stores_what_is_open() {
        let test = TestWindows::new("session");
        let window = open(&test, 10);
        // SAFETY: a plain call on a live window.
        unsafe { SendMessageW(window.handle, WM_ENDSESSION, Some(WPARAM(1)), None) };
        // Already on the disk: the process may be gone now.
        assert_eq!(places(crate::state::load(&test.file).saved.windows), [10]);
    }

    #[test]
    fn changing_the_size_is_stored_when_it_is_over() {
        let test = TestWindows::new("moving");
        let window = test.open();
        test.windows.save();
        // SAFETY: plain calls on a live window.
        unsafe {
            SendMessageW(window.handle, WM_ENTERSIZEMOVE, None, None);
            SetWindowPos(window.handle, None, 10, 10, 800, 600, SWP_NOZORDER).unwrap();
            assert!(!test.windows.save_expected.get());
            SendMessageW(window.handle, WM_EXITSIZEMOVE, None, None);
        }
        assert!(test.windows.save_expected.get());
    }
}
