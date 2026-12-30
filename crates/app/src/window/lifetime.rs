//! Which windows there are: those of the last run and those that the person opens,
//! and what is kept when they close.

use super::opening::Opening;
use super::{Problem, Window, Windows, show_error, windows};
use crate::args::{Location, Request};
use crate::prefs::Prefs;
use crate::state::{Saved, SavedWindow};
use std::cmp::Reverse;
use std::rc::Rc;
use std::time::Duration;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Several changes in a row are stored once.
const SAVE_DELAY_MS: u32 = 500;
pub const SAVE_TIMER: usize = 2;

/// Opens one more window. Call on the window thread.
pub fn open_another(path: Option<String>) {
    if let Some(windows) = windows() {
        let location = path.map(|path| Location {
            path: Some(path),
            select: Vec::new(),
        });
        windows.open_windows(location.into_iter().collect());
    }
}

/// Applies the settings. Call on the window thread.
pub fn set_prefs(prefs: Prefs) {
    if let Some(windows) = windows() {
        windows.set_prefs(prefs);
    }
}

impl Windows {
    /// The first window, at the place of the last run and, unless the person prefers the home
    /// page, with its tabs. The others follow when it has appeared and the settings are known.
    pub fn open_first(&self, saved: Saved, request: Request) -> windows::core::Result<()> {
        let mut saved = saved.windows.into_iter();
        let first = saved.next().unwrap_or_default();
        self.rest.replace(saved.collect());
        let opened = self.open(Opening {
            saved: first,
            previous_run: true,
            locations: request.locations,
            quiet: false,
        });
        // Without a window an error follows, and the notice must not appear beside it.
        self.first_wait.take();
        opened.map(drop)
    }

    fn set_prefs(&self, prefs: Prefs) {
        self.prefs.set(Some(prefs));
        self.open_rest();
    }

    /// Opens the further windows of the last run, once the settings are known and there is a
    /// window that they are behind.
    pub fn open_rest(&self) {
        let shown = self.all().iter().any(|window| window.contents.shown.get());
        let Some(prefs) = self.prefs.get().filter(|_| shown) else {
            return;
        };
        for saved in self.rest.take() {
            if prefs.start_home {
                break;
            }
            // One window less is no reason to stop; what it showed is only a convenience.
            let _ = self.open(Opening {
                saved,
                previous_run: true,
                quiet: true,
                ..Opening::default()
            });
        }
    }

    /// Opens a window for each location, or an empty one.
    fn open_windows(&self, locations: Vec<Location>) {
        let mut place = self.last_used().and_then(|window| window.next_place());
        let mut each: Vec<_> = locations.into_iter().map(|it| vec![it]).collect();
        if each.is_empty() {
            each.push(Vec::new());
        }
        for locations in each {
            let opened = self.open(Opening {
                saved: SavedWindow {
                    placement: place,
                    session: None,
                },
                locations,
                ..Opening::default()
            });
            match opened {
                Ok(window) => place = window.next_place(),
                Err(error) => {
                    show_error(None, Problem::Window, &error.to_string());
                    return;
                }
            }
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
            session: self.contents.session.borrow().clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::tests::TestWindows;
    use serde_json::{Value, json};
    use windows::Win32::Foundation::WPARAM;

    fn sessions(test: &TestWindows) -> Vec<Option<Value>> {
        test.stored().into_iter().map(|w| w.session).collect()
    }

    fn numbers(numbers: &[i32]) -> Vec<Option<Value>> {
        numbers.iter().map(|&number| Some(json!(number))).collect()
    }

    fn saved(numbers: &[i32]) -> Saved {
        let windows = numbers.iter().map(|&number| SavedWindow {
            placement: None,
            session: Some(json!(number)),
        });
        Saved {
            windows: windows.collect(),
        }
    }

    #[test]
    fn a_window_that_was_closed_before_the_others_does_not_return() {
        let test = TestWindows::new("several", Prefs::default());
        let first = test.open(Some(json!(1)));
        test.open(Some(json!(2)));
        let third = test.open(Some(json!(3)));
        test.windows.used(&first);
        test.windows.save();
        // The one used last comes first, because it is in front.
        assert_eq!(sessions(&test), numbers(&[1, 3, 2]));

        test.windows.close(&third);
        // Windows may have activated either of them.
        test.windows.used(&first);
        test.windows.save();
        assert_eq!(sessions(&test), numbers(&[1, 2]));
        // The process may be gone after this, so all of them are kept, as they are now.
        first.contents.session.replace(Some(json!(4)));
        test.windows.session_ends();
        assert_eq!(sessions(&test), numbers(&[4, 2]));
    }

    #[test]
    fn all_windows_of_the_last_run_come_back_behind_the_first() {
        let test = TestWindows::new("rest", Prefs::default());
        test.windows.prefs.set(None);
        test.windows
            .open_first(saved(&[1, 2, 3]), Request::default())
            .unwrap();
        let [first] = &test.windows.all()[..] else {
            panic!("the others must wait")
        };
        // Nothing is lost when the application ends before they are there.
        test.windows.save();
        assert_eq!(sessions(&test), numbers(&[1, 2, 3]));
        test.ready(first);
        assert_eq!(test.windows.all().len(), 1);

        test.windows.set_prefs(Prefs::default());
        let all = test.windows.all();
        let sessions: Vec<_> = all
            .iter()
            .map(|w| w.contents.session.borrow().clone())
            .collect();
        assert_eq!(sessions, numbers(&[1, 2, 3]));
    }

    #[test]
    fn the_end_of_the_session_stores_what_is_open() {
        let test = TestWindows::new("session", Prefs::default());
        let window = test.open(Some(json!(1)));
        // SAFETY: a plain call on a live window.
        unsafe { SendMessageW(window.handle, WM_ENDSESSION, Some(WPARAM(1)), None) };
        // Already on the disk: the process may be gone now.
        let saved = crate::state::load(&test.file).saved;
        assert_eq!(saved.windows[0].session, Some(json!(1)));
    }

    #[test]
    fn changing_the_size_is_stored_when_it_is_over() {
        let test = TestWindows::new("moving", Prefs::default());
        let window = test.open(None);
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
