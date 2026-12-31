//! How the application ends when somebody other than the person who closes its last window wants
//! that: Windows, the installer, or an update.

use super::lifetime::destroy;
use super::{Windows, windows};
use crate::environment;
use crate::outbox::Outgoing;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::UI::WindowsAndMessaging::{ENDSESSION_CLOSEAPP, ENDSESSION_CRITICAL};
use windows::core::HSTRING;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Its files are replaced: by the installer, or by an update that starts it again.
    Replaced,
    /// Windows asked before, and nothing stood against it.
    SessionEnds,
    /// Nothing is visible, and the person does not want it to wait in the background, or it
    /// cannot.
    Unneeded,
}

/// The last file operation is over. Call on the window thread.
pub fn transfers_finished() {
    if let Some(windows) = windows() {
        windows.transfers_finished();
    }
}

fn has(l: LPARAM, flag: u32) -> bool {
    l.0 as u32 & flag != 0
}

fn block_reason(chinese: bool) -> &'static str {
    match chinese {
        true => "文件操作尚未完成。现在关闭会中断操作。",
        false => "File operations are still in progress. Closing now interrupts them.",
    }
}

impl Windows {
    /// Ends the application and keeps all windows for the next start. Answers `false`, and
    /// closes nothing, when that can wait for file operations.
    pub fn quit(&self, reason: Reason) -> bool {
        if self.transfers.unfinished() {
            match reason {
                Reason::SessionEnds => {}
                Reason::Replaced => {
                    // `handed_over` has stopped this.
                    self.accepting.set(true);
                    return false;
                }
                Reason::Unneeded => {
                    self.ends_later.set(true);
                    return false;
                }
            }
        }
        self.save();
        self.leaving.set(true);
        if reason != Reason::Unneeded {
            self.must_end.set(true);
            self.accepting.set(false);
        }
        for window in self.all() {
            destroy(&window);
        }
        true
    }

    /// Answers `WM_QUERYENDSESSION`: Windows or the restart manager asks whether the application
    /// can end. When it cannot, Windows shows the person why, and they decide.
    pub(super) fn may_end(&self, window: HWND, l: LPARAM) -> bool {
        if has(l, ENDSESSION_CRITICAL) || !self.transfers.unfinished() {
            return true;
        }
        let chinese = environment::info().locale.starts_with("zh");
        let text = HSTRING::from(block_reason(chinese));
        // SAFETY: a plain call on a live window; the text lives until it returns.
        let _ = unsafe { ShutdownBlockReasonCreate(window, &text) };
        self.blocking.set(true);
        false
    }

    /// Windows may end the session from now on, and so may what only waited for this.
    fn transfers_finished(&self) {
        if self.transfers.unfinished() {
            return;
        }
        if self.blocking.take() {
            for window in self.all() {
                // SAFETY: a plain call on a live window. Fails for those that had no reason.
                let _ = unsafe { ShutdownBlockReasonDestroy(window.handle) };
            }
        }
        if self.ends_later.take() {
            self.quit(Reason::Unneeded);
        }
        self.end_when_empty();
    }

    /// Handles `WM_ENDSESSION`.
    pub(super) fn session_ends(&self, window: HWND, w: WPARAM, l: LPARAM) {
        // SAFETY: a plain call on a live window. Fails when nothing was in the way.
        let _ = unsafe { ShutdownBlockReasonDestroy(window) };
        if w.0 == 0 {
            // It does not end after all.
            return;
        }
        // The process can be gone right after this message.
        self.save();
        self.store.finish(Duration::from_secs(1));
        if has(l, ENDSESSION_CLOSEAPP) {
            // The restart manager only waits for the end. After this message, because WebView2
            // cannot be used while another process waits for the answer.
            self.outbox.push(Outgoing::Do(Box::new(|| {
                if let Some(windows) = windows() {
                    windows.quit(Reason::SessionEnds);
                }
            })));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Request;
    use crate::instance::tests::handing_over;
    use crate::prefs::Prefs;
    use crate::state::load;
    use crate::transfers::tests::status;
    use crate::window::Window;
    use crate::window::lifetime::handed_over;
    use crate::window::opening::Opening;
    use crate::window::tests::{TestWindows, exists, folder, visible};
    use serde_json::json;
    use std::rc::Rc;
    use windows::Win32::Foundation::E_FAIL;
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageW, WM_ENDSESSION, WM_QUERYENDSESSION,
    };
    use windows::core::{BOOL, s, w};

    fn asked(window: &Window, flags: u32) -> bool {
        let l = Some(LPARAM(flags as isize));
        // SAFETY: a plain call on a live window.
        unsafe { SendMessageW(window.handle, WM_QUERYENDSESSION, None, l) }.0 != 0
    }

    fn told(window: &Window, ends: bool, flags: u32) {
        let (w, l) = (WPARAM(ends.into()), LPARAM(flags as isize));
        // SAFETY: a plain call on a live window.
        unsafe { SendMessageW(window.handle, WM_ENDSESSION, Some(w), Some(l)) };
    }

    #[test]
    fn the_end_of_the_session_stores_what_is_open() {
        let test = TestWindows::new("session", Prefs::default());
        let window = test.open(Some(json!(1)));
        assert!(asked(&window, 0));
        told(&window, true, 0);
        // Already on the disk: the process may be gone now.
        let session = |saved: &crate::state::Saved| saved.windows[0].session.clone();
        assert_eq!(session(&load(&test.file).saved), Some(json!(1)));
        // Windows ends the process itself.
        test.settle();
        assert!(exists(&window));
    }

    #[test]
    fn the_restart_manager_closes_all_windows_and_keeps_them() {
        let test = TestWindows::new("manager", Prefs::default());
        let window = test.open(Some(json!(1)));
        test.open(Some(json!(2)));
        assert!(asked(&window, ENDSESSION_CLOSEAPP));
        told(&window, true, ENDSESSION_CLOSEAPP);
        test.settle();
        assert!(test.windows.all().is_empty());
        assert!(test.ends());
        assert!(!test.windows.start_failed());
        assert_eq!(test.stored().len(), 2);
    }

    #[test]
    fn file_operations_are_not_interrupted_without_asking_the_person() {
        let test = TestWindows::new("transfer", Prefs::default());
        let window = test.open(Some(json!(1)));
        test.windows.transfers.note(&status(1, "copy", "running"));
        for flags in [0, ENDSESSION_CLOSEAPP] {
            assert!(!asked(&window, flags));
            told(&window, false, flags);
        }
        // The person or Windows has decided.
        assert!(asked(&window, ENDSESSION_CRITICAL));

        assert!(!test.windows.quit(Reason::Replaced));
        assert!(exists(&window));
        test.windows.transfers.note(&status(1, "copy", "done"));
        assert!(asked(&window, 0));
        assert!(test.windows.quit(Reason::Replaced));
        assert!(!exists(&window));
        assert!(test.ends());
    }

    #[test]
    fn file_operations_do_not_keep_an_application_that_has_to_end() {
        let test = TestWindows::new("critical", Prefs::default());
        let window = test.open(Some(json!(1)));
        copying(&test);
        let flags = ENDSESSION_CLOSEAPP | ENDSESSION_CRITICAL;
        assert!(asked(&window, flags));
        told(&window, true, flags);
        test.settle();
        assert!(test.windows.all().is_empty());
        assert!(test.ends());
        assert_eq!(test.stored()[0].session, Some(json!(1)));
    }

    fn without_background() -> Prefs {
        Prefs {
            background: false,
            ..Prefs::default()
        }
    }

    fn copying(test: &TestWindows) {
        test.windows.transfers.note(&status(1, "copy", "running"));
    }

    fn copied(test: &TestWindows) {
        assert!(test.windows.transfers.note(&status(1, "copy", "done")));
        test.windows.transfers_finished();
    }

    /// Hidden windows of an application that goes on.
    fn goes_on_unseen(test: &TestWindows) -> bool {
        let all = test.windows.all();
        !test.ends() && !all.is_empty() && !all.iter().any(|window| visible(window))
    }

    #[test]
    fn file_operations_go_on_when_the_last_window_closes() {
        let test = TestWindows::new("goes-on", without_background());
        let window = test.open(None);
        copying(&test);
        test.windows.close(&window);
        assert!(!exists(&window));
        assert!(goes_on_unseen(&test));
        // Closing the next one, which does not have a page yet, changes nothing.
        test.windows.show(Vec::new(), false);
        test.windows.close(&test.windows.all()[0]);
        assert!(goes_on_unseen(&test));
        copied(&test);
        assert!(test.windows.all().is_empty());
        assert!(test.ends());
    }

    #[test]
    fn file_operations_go_on_when_the_background_is_switched_off() {
        let test = TestWindows::new("switched-off", Prefs::default());
        let window = test.open(Some(json!(1)));
        test.windows.close(&window);
        copying(&test);
        crate::window::set_prefs(without_background());
        assert!(goes_on_unseen(&test));
        // Another one has begun when the end of the first arrives.
        test.windows.transfers.note(&status(2, "move", "queued"));
        test.windows.transfers.note(&status(1, "copy", "done"));
        test.windows.transfers_finished();
        assert!(goes_on_unseen(&test));
        test.windows.transfers.note(&status(2, "move", "done"));
        test.windows.transfers_finished();
        assert!(test.ends());
        assert_eq!(test.stored()[0].session, Some(json!(1)));
    }

    #[test]
    fn a_hidden_window_that_is_asked_to_close_does_so_after_the_file_operations() {
        let test = TestWindows::new("hidden-close", Prefs::default());
        test.windows.close(&test.open(None));
        copying(&test);
        test.windows.close(&test.windows.all()[0]);
        assert!(goes_on_unseen(&test));
        copied(&test);
        assert!(test.ends());
    }

    #[test]
    fn a_window_that_is_wanted_again_stays_after_the_file_operations() {
        let test = TestWindows::new("again", without_background());
        let window = test.open(None);
        copying(&test);
        test.windows.close(&window);
        test.windows.show(Vec::new(), false);
        copied(&test);
        assert!(!test.ends());
        assert_eq!(test.windows.all().len(), 1);
    }

    #[test]
    fn a_window_that_a_page_has_asked_for_stays_after_the_file_operations() {
        let test = TestWindows::new("asked-for", without_background());
        let window = test.open(None);
        copying(&test);
        // The request comes to the window thread after the window has closed.
        test.windows.close(&window);
        crate::window::open_another(Some("D:\\a".into()));
        copied(&test);
        assert!(!test.ends());
        assert!(showing(&test, "D:\\a"));
    }

    /// Until the interface asks for `app.start`.
    #[test]
    fn a_window_instead_of_one_that_has_closed_stays_after_the_file_operations() {
        let test = TestWindows::new("instead", without_background());
        let window = test.open(None);
        copying(&test);
        // Its page cannot be told about the folder, whose address is looked up first.
        test.windows.show(vec![folder("D:\\a")], false);
        test.windows.close(&window);
        assert!(test.windows.ends_later.get());
        test.settle_until(|| showing(&test, "D:\\a"));
        copied(&test);
        assert!(!test.ends());
        assert!(showing(&test, "D:\\a"));
    }

    fn showing(test: &TestWindows, path: &str) -> bool {
        let shows = |window: &Rc<Window>| *window.contents.locations.borrow() == [folder(path)];
        test.windows.all().iter().any(shows)
    }

    #[test]
    fn file_operations_go_on_without_any_window() {
        let test = TestWindows::new("no-window", Prefs::default());
        let window = test.loading(Opening {
            background: true,
            ..Opening::default()
        });
        copying(&test);
        test.windows.window_failed(window.id, &E_FAIL.into());
        test.settle();
        assert!(test.windows.all().is_empty());
        assert!(!test.ends());
        copied(&test);
        assert!(test.ends());
    }

    #[test]
    fn windows_no_longer_names_a_reason_when_the_file_operations_are_over() {
        let test = TestWindows::new("reason", Prefs::default());
        let window = test.open(None);
        copying(&test);
        assert!(!asked(&window, 0));
        assert!(test.windows.blocking.get());
        assert_ne!(names_a_reason(&window), Some(false));
        copied(&test);
        assert!(!test.windows.blocking.get());
        assert_ne!(names_a_reason(&window), Some(true));
        assert!(!test.ends());

        // Nor when the session goes on.
        copying(&test);
        assert!(!asked(&window, 0));
        assert_ne!(names_a_reason(&window), Some(false));
        told(&window, false, 0);
        assert_ne!(names_a_reason(&window), Some(true));
    }

    /// `None` in Wine, which does not have this function.
    fn names_a_reason(window: &Window) -> Option<bool> {
        type Query = unsafe extern "system" fn(HWND, *mut u16, *mut u32) -> BOOL;
        // SAFETY: the signature is the one that Windows documents. The length outlives the call,
        // which only counts because there is no place for the text.
        unsafe {
            let library = GetModuleHandleW(w!("user32.dll")).unwrap();
            let Some(query) = GetProcAddress(library, s!("ShutdownBlockReasonQuery")) else {
                println!("NOT TESTED without Windows: the reason");
                return None;
            };
            let query: Query = std::mem::transmute(query);
            let mut length = 0;
            Some(query(window.handle, std::ptr::null_mut(), &mut length).as_bool() && length != 0)
        }
    }

    #[test]
    fn another_start_cannot_end_the_application_during_file_operations() {
        let test = TestWindows::new("refused", Prefs::default());
        let window = test.open(None);
        let quit = Request {
            quit: true,
            ..Request::default()
        };
        // SAFETY: the parameter is valid until `handed_over` returns.
        let accepted = || handing_over(&quit, |l| unsafe { handed_over(l) });
        copying(&test);
        assert!(!accepted());
        assert!(test.windows.accepting.get());
        copied(&test);
        assert!(accepted());
        assert!(!test.windows.accepting.get());
        // One can begin before the request is carried out.
        copying(&test);
        test.settle();
        assert!(exists(&window));
        assert!(test.windows.accepting.get());
    }

    #[test]
    fn windows_that_close_with_the_application_are_not_forgotten() {
        let test = TestWindows::new("one-by-one", Prefs::default());
        test.open(Some(json!(1)));
        test.open(Some(json!(2)));
        test.windows.save();
        // Closing a page can handle messages, such as the one of the timer.
        test.windows.leaving.set(true);
        destroy(&test.windows.all()[0]);
        test.windows.save();
        assert_eq!(test.stored().len(), 2);
    }

    #[test]
    fn nothing_opens_any_more_when_the_application_has_to_end() {
        let test = TestWindows::new("no-more", Prefs::default());
        test.open(None);
        let request = Request {
            locations: vec![folder("D:\\a")],
            ..Request::default()
        };
        // Accepted before, but not carried out yet.
        // SAFETY: as above.
        assert!(handing_over(&request, |l| unsafe { handed_over(l) }));
        assert!(test.windows.quit(Reason::Replaced));
        assert!(!test.ends());
        test.settle();
        assert!(test.windows.all().is_empty());
        crate::window::open_another(None);
        assert!(test.windows.all().is_empty());
        assert!(test.ends());
        // SAFETY: as above.
        assert!(!handing_over(&request, |l| unsafe { handed_over(l) }));
    }

    #[test]
    fn windows_can_show_the_reason_in_full() {
        for chinese in [true, false] {
            // `MAX_STR_BLOCKREASON`.
            assert!(block_reason(chinese).encode_utf16().count() < 256);
        }
    }

    #[test]
    fn a_start_in_the_background_that_fails_is_known_by_the_exit_code() {
        let test = TestWindows::new("unseen", Prefs::default());
        test.windows
            .started
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let window = test.loading(Opening {
            background: true,
            ..Opening::default()
        });
        test.windows.window_failed(window.id, &E_FAIL.into());
        test.settle();
        assert!(test.ends());
        assert!(test.windows.start_failed());
    }
}
