//! Which windows there are: those of the last run, those that later starts ask for, the one that
//! stays ready in the background, and what is kept when they close.

use super::leaving::Reason;
use super::location::resolve_soon;
use super::opening::{Hears, Opening};
use super::{Problem, Window, Windows, show_error, windows};
use crate::args::{Location, Request};
use crate::instance;
use crate::outbox::Outgoing;
use crate::prefs::Prefs;
use crate::state::{Saved, SavedWindow};
use gf_runtime::{WindowId, perf};
use std::cmp::Reverse;
use std::rc::Rc;
use std::time::Duration;
use windows::Win32::Foundation::LPARAM;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Several changes in a row are stored once.
const SAVE_DELAY_MS: u32 = 500;
pub const SAVE_TIMER: usize = 2;
/// Only for an interface that reads its folder from the address, which cannot change later.
const ADDRESS_PATIENCE: Duration = Duration::from_millis(300);

/// Opens one more window. Call on the window thread.
pub fn open_another(path: Option<String>) {
    // The page may have asked while its window was closing.
    if let Some(windows) = windows().filter(|windows| !windows.leaving.get()) {
        windows.stay();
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

/// Handles `WM_COPYDATA`: another start of the application hands over its request.
///
/// # Safety
/// `l` must be the parameter of such a message that is being handled.
pub unsafe fn handed_over(l: LPARAM) -> bool {
    let Some(windows) = windows().filter(|windows| windows.accepting.get()) else {
        return false;
    };
    // SAFETY: as the caller promises.
    let Some(request) = (unsafe { instance::received(l) }) else {
        return false;
    };
    if request.quit && windows.transfers.unfinished() {
        // Who asks tries again for some time.
        return false;
    }
    if request.quit {
        // Who starts from now on waits for the end.
        windows.accepting.set(false);
    } else if !request.background {
        perf::mark("window:wake");
    }
    // The other process waits for the answer, so the work comes after it.
    windows.promise(move |windows| windows.requested(request));
    true
}

impl Windows {
    /// The first window, at the place of the last run and, unless the person prefers the home
    /// page, with its tabs. The others follow when it has appeared and the settings are known.
    pub fn open_first(&self, saved: Saved, request: Request) -> windows::core::Result<()> {
        let mut saved = saved.windows.into_iter();
        let first = saved.next().unwrap_or_default();
        self.rest.replace(saved.collect());
        let mut locations = match request.background {
            true => Vec::new(),
            false => request.locations,
        };
        let apart = if request.new_window && locations.len() > 1 {
            locations.split_off(1)
        } else {
            Vec::new()
        };
        let opened = self.open(Opening {
            saved: first,
            previous_run: true,
            locations,
            background: request.background,
            quiet: false,
        });
        // Without a window an error follows, and the notice must not appear beside it.
        self.first_wait.take();
        if opened.is_ok() && !apart.is_empty() {
            self.promise(move |windows| windows.open_windows(apart));
        }
        opened.map(drop)
    }

    /// Runs `task` from the message loop. The application does not end before.
    fn promise(&self, task: impl FnOnce(&Self) + Send + 'static) {
        self.promises.set(self.promises.get() + 1);
        self.outbox
            .push(Outgoing::Do(Box::new(move || keep_promise(task))));
    }

    fn set_prefs(&self, prefs: Prefs) {
        let before = self.prefs();
        self.prefs.set(Some(prefs));
        let windows = self.all();
        if prefs.dark != before.dark {
            windows.iter().for_each(|window| window.apply_theme());
        }
        let hidden = windows.iter().all(|it| it.contents.background.get());
        if !prefs.background && hidden && !windows.is_empty() {
            self.quit(Reason::Unneeded);
        } else {
            self.open_rest();
        }
    }

    pub(super) fn prefs(&self) -> Prefs {
        self.prefs.get().unwrap_or_default()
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

    /// Carries out what a later start asked for.
    fn requested(&self, request: Request) {
        if request.quit {
            self.quit(Reason::Replaced);
        } else if !request.background {
            self.show(request.locations, request.new_window);
        }
    }

    /// The last window may have gone after this was asked for; see `promise`.
    fn stay(&self) {
        self.leaving.set(false);
        self.ends_later.set(false);
        self.accepting.set(true);
    }

    pub fn show(&self, mut locations: Vec<Location>, new_window: bool) {
        self.stay();
        let apart = new_window || self.prefs().folders_in_windows;
        if let Some(window) = self.background_window() {
            let rest = match apart && locations.len() > 1 {
                true => locations.split_off(1),
                false => Vec::new(),
            };
            self.wake(&window, locations);
            if !rest.is_empty() {
                self.open_windows(rest);
            }
            return;
        }
        match self.last_used() {
            Some(window) if !apart && !locations.is_empty() => {
                if window.hears() == Hears::Never {
                    self.instead_of(&window, locations);
                } else {
                    window.come_forward();
                    self.give(&window, locations, true);
                }
            }
            _ => self.open_windows(locations),
        }
    }

    /// Brings a window to the front and answers with its number: this one while it is open, or
    /// else the one used last, or the one that waits in the background.
    pub(super) fn bring_forward(&self, id: Option<WindowId>) -> Option<WindowId> {
        if self.leaving.get() || self.ended.get() {
            return None;
        }
        let open = id.and_then(|id| self.get(id));
        let open = open.filter(|window| !window.contents.background.get());
        if let Some(window) = open.or_else(|| self.last_used()) {
            window.come_forward();
            return Some(window.id);
        }
        if let Some(window) = self.background_window() {
            self.wake(&window, Vec::new());
            return Some(window.id);
        }
        self.open(Opening::default()).ok().map(|window| window.id)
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

    /// Opens windows for locations that the page of `window` cannot be told about. When that
    /// window is not visible, the first new one takes its place, with its tabs.
    pub(super) fn instead_of(&self, window: &Window, locations: Vec<Location>) {
        let id = window.id;
        let outbox = self.outbox.clone();
        self.promises.set(self.promises.get() + 1);
        std::thread::spawn(move || {
            let known = locations.into_iter().map(|location| {
                let open = resolve_soon(location.clone()).recv_timeout(ADDRESS_PATIENCE);
                open.ok().flatten().map_or(location, Location::from)
            });
            let mut known: Vec<_> = known.collect();
            let task = move |windows: &Self| {
                windows.stay();
                let hidden = windows
                    .get(id)
                    .filter(|window| !window.contents.shown.get());
                if let Some(hidden) = hidden {
                    let opened = windows.open(Opening {
                        saved: hidden.saved(),
                        previous_run: hidden.contents.previous_run.get(),
                        locations: vec![known.remove(0)],
                        ..Opening::default()
                    });
                    if opened.is_ok() {
                        destroy(&hidden);
                    }
                    if known.is_empty() {
                        return;
                    }
                }
                windows.open_windows(known);
            };
            outbox.push(Outgoing::Do(Box::new(move || keep_promise(task))));
        });
    }

    pub(super) fn background_window(&self) -> Option<Rc<Window>> {
        self.all().into_iter().find(|w| w.contents.background.get())
    }

    pub(super) fn last_used(&self) -> Option<Rc<Window>> {
        let windows = self.all().into_iter();
        windows
            .filter(|window| !window.contents.background.get())
            .max_by_key(|window| window.contents.used.get())
    }

    pub(super) fn used(&self, window: &Window) {
        let now = self.clock.get() + 1;
        self.clock.set(now);
        window.contents.used.set(now);
    }

    /// Shows the window that is ready in the background.
    fn wake(&self, window: &Rc<Window>, locations: Vec<Location>) {
        if !locations.is_empty() && window.hears() == Hears::Never {
            self.instead_of(window, locations);
            return;
        }
        window.contents.background.set(false);
        self.used(window);
        window.keep_in_view();
        window.with_view(|view| view.set_resting(false));
        self.revive(window);
        if window.ready.get() {
            window.appear();
        } else {
            // It appears when its page is ready. From now on somebody waits for that.
            self.expect(window);
        }
        if !locations.is_empty() {
            let restored = window.contents.session.borrow().is_some();
            self.give(window, locations, restored && !self.prefs().start_home);
        }
        self.expect_save();
    }

    /// Closes a window. When it is the last one, another one gets ready in the background, so
    /// that the next start shows it at once. A new page begins without what the old one had
    /// collected in memory. File operations go on in any case.
    pub(super) fn close(&self, window: &Window) {
        let unfinished = self.transfers.unfinished();
        let hidden = window.contents.background.get();
        // Who asks the hidden window to close wants the application to end.
        if hidden && unfinished {
            self.ends_later.set(true);
            return;
        }
        let last = !hidden && self.all().iter().all(|other| other.id == window.id);
        if last {
            self.save();
        } else {
            self.expect_save();
        }
        let stays = self.prefs().background;
        if last && (unfinished || window.ready.get() && stays) {
            self.ends_later.set(!stays);
            // SAFETY: a plain call on a live window.
            let _ = unsafe { ShowWindow(window.handle, SW_HIDE) };
            let _ = self.open(Opening {
                saved: window.saved(),
                previous_run: true,
                background: true,
                ..Opening::default()
            });
        }
        destroy(window);
    }

    /// Ends the message loop when nothing is open, promised or unfinished.
    pub fn end_when_empty(&self) {
        let busy = self.promises.get() != 0
            || (self.transfers.unfinished() && !self.must_end.get())
            || self.ended.get();
        if self.open.borrow().is_empty() && !busy {
            self.leaving.set(true);
            self.accepting.set(false);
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
            // All windows were stored, and now they close one after the other.
            return;
        }
        let mut open = self.all();
        open.retain(|window| !window.contents.background.get());
        open.sort_by_key(|window| Reverse(window.contents.used.get()));
        // Without a window, the ones that were there last are still the ones to restore. That is
        // also so while only a hidden one is there: it has the tabs of the last one.
        if !open.is_empty() {
            let mut saved: Vec<_> = open.iter().map(|window| window.saved()).collect();
            saved.extend(self.rest.borrow().iter().cloned());
            self.store.save(Saved { windows: saved });
        }
    }
}

fn keep_promise(task: impl FnOnce(&Windows)) {
    if let Some(windows) = windows() {
        if !windows.must_end.get() {
            task(&windows);
        }
        windows.promises.set(windows.promises.get() - 1);
        windows.end_when_empty();
    }
}

pub(super) fn destroy(window: &Window) {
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
    use crate::window;
    use crate::window::tests::{TestWindows, exists, folder, visible};
    use serde_json::{Value, json};
    use windows::Win32::Graphics::Gdi::{GetUpdateRect, ValidateRect};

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

    const APART: Prefs = Prefs {
        start_home: false,
        background: true,
        folders_in_windows: true,
        dark: None,
        chinese: None,
    };

    /// Closes the only window and answers the one that takes over in the background.
    fn closed_with(test: &TestWindows, session: Value) -> Rc<Window> {
        let window = test.open(Some(session));
        test.windows.close(&window);
        assert!(!exists(&window));
        test.windows.background_window().unwrap()
    }

    #[test]
    fn the_last_window_leaves_one_with_its_tabs_in_the_background() {
        let test = TestWindows::new("background", Prefs::default());
        let prepared = closed_with(&test, json!("tabs"));
        assert_eq!(test.windows.all().len(), 1);
        test.ready(&prepared);
        assert!(!visible(&prepared));
        assert_eq!(sessions(&test), [Some(json!("tabs"))]);
        assert_eq!(test.ask_start(&prepared).session, Some(json!("tabs")));

        test.windows.show(Vec::new(), false);
        assert!(visible(&prepared));
        assert_eq!(test.windows.all().len(), 1);
        assert!(test.windows.background_window().is_none());

        // Something that asks the hidden window to close wants the application to end.
        test.windows.close(&prepared);
        let prepared = test.windows.background_window().unwrap();
        test.windows.close(&prepared);
        assert!(test.windows.all().is_empty());
        assert!(test.ends());
    }

    #[test]
    fn without_the_background_nothing_stays() {
        let prefs = Prefs {
            background: false,
            ..Prefs::default()
        };
        let test = TestWindows::new("nothing", prefs);
        test.windows.close(&test.open(None));
        assert!(test.windows.all().is_empty());

        // The setting can also change while only the hidden window is there.
        assert!(test.ends());
        test.windows.stay();
        test.windows.set_prefs(Prefs::default());
        closed_with(&test, json!(1));
        test.windows.set_prefs(prefs);
        assert!(test.windows.all().is_empty());
        assert!(test.ends());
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
        assert!(test.windows.background_window().is_none());
        // Windows may have activated either of them.
        test.windows.used(&first);
        test.windows.save();
        assert_eq!(sessions(&test), numbers(&[1, 2]));
        // Ending the application keeps all of them, as they are now.
        first.contents.session.replace(Some(json!(4)));
        test.windows.quit(Reason::Unneeded);
        assert!(test.windows.all().is_empty());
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
    fn only_one_window_comes_back_when_the_home_page_is_preferred() {
        let home = Prefs {
            start_home: true,
            ..Prefs::default()
        };
        let test = TestWindows::new("only-one", home);
        test.windows.prefs.set(None);
        let request = Request {
            background: true,
            ..Request::default()
        };
        test.windows.open_first(saved(&[1, 2, 3]), request).unwrap();
        let first = test.windows.all().remove(0);
        test.ready(&first);
        assert!(!visible(&first));
        // Somebody asks for the window before the settings are read.
        test.windows.show(Vec::new(), false);
        assert!(visible(&first));
        assert_eq!(test.windows.all().len(), 1);
        test.windows.set_prefs(home);
        assert_eq!(test.windows.all().len(), 1);
    }

    #[test]
    fn a_folder_opens_where_the_person_wants_it() {
        let test = TestWindows::new("where", Prefs::default());
        let window = test.open(None);
        test.start(&window);
        test.windows
            .show(vec![folder("D:\\a"), folder("D:\\b")], false);
        test.settle_until(|| test.heard().iter().any(|event| event == "open D:\\b"));
        assert_eq!(test.windows.all().len(), 1);

        test.windows.show(vec![folder("D:\\c")], true);
        assert_eq!(test.windows.all().len(), 2);
        test.windows.set_prefs(APART);
        test.windows
            .show(vec![folder("D:\\d"), folder("D:\\e")], false);
        let all = test.windows.all();
        let places: Vec<_> = all.iter().filter_map(|w| w.placement()).collect();
        assert_eq!(places.len(), 4);
        assert_ne!(places[2], places[3]);
        let locations = all[2..]
            .iter()
            .map(|w| w.contents.locations.borrow().clone());
        let expected = [vec![folder("D:\\d")], vec![folder("D:\\e")]];
        assert!(locations.eq(expected));
        assert!(!test.heard().iter().any(|event| event == "open D:\\d"));
    }

    #[test]
    fn a_first_start_opens_a_window_for_each_folder_when_asked_to() {
        let test = TestWindows::new("apart", Prefs::default());
        let request = Request {
            locations: vec![folder("D:\\a"), folder("D:\\b")],
            new_window: true,
            ..Request::default()
        };
        test.windows.open_first(saved(&[1]), request).unwrap();
        test.settle_until(|| test.windows.all().len() == 2);
        let all = test.windows.all();
        let locations = all.iter().map(|w| w.contents.locations.borrow().clone());
        assert!(locations.eq([vec![folder("D:\\a")], vec![folder("D:\\b")]]));
        assert_eq!(*all[0].contents.session.borrow(), Some(json!(1)));
        assert_eq!(*all[1].contents.session.borrow(), None);
        assert_ne!(all[0].placement(), all[1].placement());
    }

    #[test]
    fn tabs_stay_when_a_folder_comes_before_the_hidden_page_has_started() {
        let test = TestWindows::new("tabs", Prefs::default());
        let prepared = closed_with(&test, json!("many tabs"));
        test.windows.show(vec![folder("D:\\a")], false);
        assert_eq!(test.windows.all().len(), 1);
        test.windows.save();
        assert_eq!(sessions(&test), [Some(json!("many tabs"))]);
        let answer = test.ask_start(&prepared);
        assert_eq!(answer.session, Some(json!("many tabs")));
        assert_eq!(answer.open.unwrap().path, "D:\\a");
        test.ready(&prepared);
        assert!(visible(&prepared));
    }

    /// Until the interface asks for `app.start`.
    #[test]
    fn tabs_stay_when_the_hidden_page_cannot_be_told_about_a_folder() {
        let test = TestWindows::new("old-page", Prefs::default());
        let window = test.open(Some(json!("many tabs")));
        let place = window.placement();
        test.windows.close(&window);
        let prepared = test.windows.background_window().unwrap();
        test.ready(&prepared);
        test.windows.show(vec![folder("D:\\a")], false);
        test.settle_until(|| !exists(&prepared));
        let [window] = &test.windows.all()[..] else {
            panic!("one window takes the place of the other")
        };
        assert!(!window.contents.background.get());
        assert_eq!(window.contents.address().as_deref(), Some("D:\\a"));
        test.windows.save();
        assert_eq!(sessions(&test), [Some(json!("many tabs"))]);
        assert_eq!(test.stored()[0].placement, place);

        // Its page shows the folder of the address. Others get windows of their own.
        test.windows.show(vec![folder("D:\\b")], false);
        test.ready(window);
        assert!(visible(window));
        test.settle_until(|| test.windows.all().len() == 2);
    }

    #[test]
    fn a_folder_that_was_accepted_opens_although_the_last_window_closes() {
        let prefs = Prefs {
            background: false,
            ..Prefs::default()
        };
        let test = TestWindows::new("promise", prefs);
        let window = test.open(None);
        let request = Request {
            locations: vec![folder("D:\\a")],
            ..Request::default()
        };
        test.windows
            .promise(move |windows| windows.requested(request));
        test.windows.close(&window);
        assert!(test.windows.all().is_empty());
        assert!(!test.ends());
        test.settle();
        let [window] = &test.windows.all()[..] else {
            panic!("the folder has no window")
        };
        assert!(test.windows.accepting.get());
        // What it shows is kept again.
        window.contents.session.replace(Some(json!(1)));
        test.windows.save();
        assert_eq!(sessions(&test), numbers(&[1]));
        test.windows.close(window);
        assert!(test.ends());
        assert!(!test.windows.accepting.get());
    }

    #[test]
    fn a_hidden_window_that_fails_says_nothing() {
        let test = TestWindows::new("hidden", Prefs::default());
        let prepared = closed_with(&test, json!(1));
        test.windows
            .window_failed(prepared.id, &windows::Win32::Foundation::E_FAIL.into());
        test.settle();
        assert!(!exists(&prepared));
        assert!(test.ends());
        assert!(test.windows.failure.borrow().is_none());
        // The application had started long before.
        assert!(!test.windows.start_failed());
    }

    #[test]
    fn only_windows_that_somebody_waits_for_ask_for_patience() {
        let test = TestWindows::new("patience", Prefs::default());
        let prepared = closed_with(&test, json!(1));
        assert!(prepared.wait.borrow().is_none());
        test.windows.show(Vec::new(), false);
        assert!(prepared.wait.borrow().is_some());
        test.ready(&prepared);
        assert!(prepared.wait.borrow().is_none());
    }

    #[test]
    fn all_windows_follow_a_change_of_theme_or_language() {
        let test = TestWindows::new("theme", Prefs::default());
        let windows = [test.open(None), test.open(None)];
        // SAFETY: a plain call on a live window.
        let clean = |window: &Window| unsafe { ValidateRect(Some(window.handle), None) }.unwrap();
        // SAFETY: as above.
        let repaints =
            |window: &Window| unsafe { GetUpdateRect(window.handle, None, false) }.as_bool();
        for dark in [true, false] {
            windows.iter().for_each(|window| clean(window));
            assert!(!windows.iter().any(|window| repaints(window)));
            test.windows.set_prefs(Prefs {
                dark: Some(dark),
                chinese: Some(dark),
                ..Prefs::default()
            });
            assert_eq!((window::dark(), window::chinese()), (dark, dark));
            assert!(windows.iter().all(|window| repaints(window)));
        }
        // Windows tells every window about its own settings.
        for window in &windows {
            // SAFETY: a plain call on a live window.
            unsafe { SendMessageW(window.handle, WM_SETTINGCHANGE, None, None) };
        }
        test.settle_until(|| {
            let heard = test.heard();
            let environments = heard.iter().filter(|event| *event == "environment");
            // One more each when the page was ready.
            environments.count() == 4
        });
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
