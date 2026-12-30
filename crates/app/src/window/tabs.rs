//! Tabs that move to another window. What a tab is, only the interface knows.

use super::frame::scaled;
use super::opening::{Hears, Opening};
use super::{Window, Windows, windows};
use crate::state::{Placement, SavedWindow, Store};
use gf_contracts::ErrorCode;
use gf_contracts::app::{MoveTab, OpenWindowInfo, OpenWindows, Point, TabReceived, TabTarget};
use gf_runtime::{NativeWindow, WindowId};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::cmp::Reverse;
use std::ffi::c_void;
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint, ScreenToClient};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Where the first tab of a window lies below the pointer that dropped it, from the corner of
/// the window, at 100% scaling.
const GRIP: (i32, i32) = (96, 20);

/// Where a tab was dropped.
#[derive(Clone, Copy)]
struct Dropped {
    at: POINT,
    /// The window of any application that lies there.
    window: HWND,
}

/// Tabs that other windows have handed over, until the page of this one has stored them itself.
/// The session of the window has them all, so a page that loads later begins with them.
#[derive(Default)]
pub struct Arrivals(RefCell<Vec<Arrival>>);

struct Arrival {
    from: WindowId,
    event: TabReceived,
    /// The page that is loaded knows of it.
    told: bool,
}

impl Arrivals {
    /// The session that is left when the person does not want the one of the last run.
    pub fn session(&self) -> Option<Value> {
        let arrivals = self.0.borrow();
        let tabs: Vec<_> = arrivals.iter().map(|it| &it.event.tab).collect();
        (!tabs.is_empty()).then(|| json!({ "tabs": tabs }))
    }

    /// For a window that is stored as it is and comes back with the next start.
    pub fn clear(&self) {
        self.0.take();
    }

    /// A page gets the session now.
    pub fn told(&self) {
        self.0.borrow_mut().iter_mut().for_each(|it| it.told = true);
    }

    /// The page stores its tabs. Answers with those that it cannot know yet as well.
    pub fn stored(&self, session: Value) -> Value {
        let mut arrivals = self.0.borrow_mut();
        arrivals.retain(|it| !it.told);
        arrivals.iter().fold(session, |session, it| {
            with_tab(Some(session.clone()), &it.event.tab).unwrap_or(session)
        })
    }
}

/// Adds a tab at the end. `None` for a session of another form.
fn with_tab(session: Option<Value>, tab: &Value) -> Option<Value> {
    let mut session = session.unwrap_or_else(|| json!({}));
    let tabs = session.as_object_mut()?.entry("tabs");
    let tabs = tabs.or_insert_with(|| json!([])).as_array_mut()?;
    tabs.push(tab.clone());
    Some(session)
}

/// The windows that the person sees, for the window that asks. Call on the window thread.
pub fn list(asking: NativeWindow) -> OpenWindows {
    let windows = windows().map(|windows| windows.list(asking));
    OpenWindows {
        windows: windows.unwrap_or_default(),
    }
}

/// Hands a tab of a window over to another one. When it fails, the tab stays. Call on the window
/// thread, and wait for the store on another one before the old window removes the tab.
pub fn move_tab(from: NativeWindow, params: MoveTab) -> Result<Store, ErrorCode> {
    let windows = windows().ok_or(ErrorCode::Unavailable)?;
    let from = windows.of_handle(from).ok_or(ErrorCode::Unavailable)?;
    match params.to {
        TabTarget::NewWindow => windows.open_with(from.id, params.tab, from.next_place()),
        TabTarget::Window { id } => {
            let to = windows.get(WindowId(id)).ok_or(ErrorCode::NotFound)?;
            windows.hand_over(from.id, &to, params.tab, None)
        }
        TabTarget::Pointer => windows.drop_tab(&from, params.tab, dropped()?),
    }?;
    // Both windows are in one file, so the tab is never in none of them.
    windows.save();
    Ok(windows.store.clone())
}

/// Where the pointer is now.
fn dropped() -> Result<Dropped, ErrorCode> {
    let mut at = POINT::default();
    // SAFETY: plain calls; the point lives until they return. Inside a window of ours are those
    // of WebView2.
    unsafe {
        GetCursorPos(&mut at).map_err(|_| ErrorCode::Unavailable)?;
        let window = GetAncestor(WindowFromPoint(at), GA_ROOT);
        Ok(Dropped { at, window })
    }
}

impl Windows {
    fn list(&self, asking: NativeWindow) -> Vec<OpenWindowInfo> {
        let mut open = self.all();
        open.retain(|window| !window.contents.background.get());
        open.sort_by_key(|window| Reverse(window.contents.used.get()));
        let info = |window: &Window| OpenWindowInfo {
            id: window.id.0,
            title: window.page_title(),
            current: window.handle == HWND(asking as *mut c_void),
        };
        open.iter().map(|window| info(window)).collect()
    }

    fn drop_tab(&self, from: &Window, tab: Value, drop: Dropped) -> Result<(), ErrorCode> {
        match self.of_handle(drop.window.0 as NativeWindow) {
            Some(window) if window.id == from.id => Err(ErrorCode::Cancelled),
            Some(window) => self.hand_over(from.id, &window, tab, Some(window.inside(drop.at))),
            None => self.open_with(from.id, tab, from.place_below(drop.at)),
        }
    }

    fn open_with(
        &self,
        from: WindowId,
        tab: Value,
        placement: Option<Placement>,
    ) -> Result<(), ErrorCode> {
        let opened = self.open(Opening {
            saved: SavedWindow {
                placement,
                session: with_tab(None, &tab),
            },
            ..Opening::default()
        });
        let window = opened.map_err(|_| ErrorCode::Unavailable)?;
        let event = TabReceived { tab, at: None };
        window.expect_tab(from, event);
        Ok(())
    }

    fn hand_over(
        &self,
        from: WindowId,
        to: &Window,
        tab: Value,
        at: Option<Point>,
    ) -> Result<(), ErrorCode> {
        if to.contents.background.get() {
            return Err(ErrorCode::NotFound);
        }
        // Its interface would not take the tab, which would be lost.
        if to.hears() == Hears::Never {
            return Err(ErrorCode::Unavailable);
        }
        let session = with_tab(to.contents.session.borrow().clone(), &tab);
        let session = session.ok_or(ErrorCode::Unavailable)?;
        to.contents.session.replace(Some(session));
        to.expect_tab(from, TabReceived { tab, at });
        to.come_forward();
        self.tell_tabs(to);
        Ok(())
    }

    /// Sends the tabs that the page has not begun with, once it can hear them.
    pub(super) fn tell_tabs(&self, window: &Window) {
        if window.hears() != Hears::Now {
            return;
        }
        for arrival in window.contents.arrivals.0.borrow_mut().iter_mut() {
            if !std::mem::replace(&mut arrival.told, true) {
                self.tell(window, arrival.event.clone());
            }
        }
    }

    /// Gives tabs back when their new window has closed before its page could show them. They
    /// go to the window that they were in, or else to the one used last. Without any, the next
    /// start restores the window with them.
    pub(super) fn return_tabs(&self, closed: &Window) {
        if self.leaving.get() || self.ended.get() {
            // All windows were stored before.
            return;
        }
        let shown = closed.contents.started.get();
        let mut returned = false;
        for arrival in closed.contents.arrivals.0.take() {
            if arrival.told && shown {
                continue;
            }
            let Arrival { from, event, .. } = arrival;
            let give = |to: Rc<Window>| {
                let tab = event.tab.clone();
                self.hand_over(from, &to, tab, None).ok()
            };
            let done = self.get(from).and_then(give);
            let done = done.or_else(|| self.last_used().and_then(give));
            returned |= done.is_some();
        }
        if returned {
            self.save();
        }
    }
}

impl Window {
    fn expect_tab(&self, from: WindowId, event: TabReceived) {
        self.contents.arrivals.0.borrow_mut().push(Arrival {
            from,
            event,
            told: false,
        });
    }

    fn page_title(&self) -> String {
        let mut title = String::new();
        self.with_view(|view| title = view.title());
        title
    }

    /// A point of the screen as the page counts, whose zoom is always 100%.
    fn inside(&self, mut at: POINT) -> Point {
        // SAFETY: a plain call on a live window; the point lives until it returns.
        let _ = unsafe { ScreenToClient(self.handle, &mut at) };
        let css = |pixels: i32| f64::from(pixels) * 96.0 / f64::from(self.dpi());
        Point {
            x: css(at.x),
            y: css(at.y),
        }
    }

    /// Place for a window of the size of this one, with its first tab below the pointer.
    fn place_below(&self, pointer: POINT) -> Option<Placement> {
        let (mut dpi, mut same) = (0, 0);
        // SAFETY: plain calls; both numbers live until they return.
        unsafe {
            let monitor = MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST);
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same).ok()?;
        }
        Some(Placement {
            left: pointer.x - scaled(GRIP.0, dpi),
            top: pointer.y - scaled(GRIP.1, dpi),
            maximized: false,
            ..self.placement()?.at(dpi)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;
    use crate::window::tests::{TestWindows, exists, native, visible};
    use crate::window::{opening, save_session};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::ClientToScreen;

    fn to(target: TabTarget) -> MoveTab {
        MoveTab {
            tab: json!("tab"),
            to: target,
        }
    }

    fn area(window: &Window) -> RECT {
        let mut area = RECT::default();
        // SAFETY: a plain call; the rectangle lives until it returns.
        unsafe { GetWindowRect(window.handle, &mut area) }.unwrap();
        area
    }

    fn arrived(test: &TestWindows) -> Vec<String> {
        let mut heard = test.heard();
        heard.retain(|event| event.starts_with("tab"));
        heard
    }

    #[test]
    fn a_window_knows_the_others_that_the_person_sees() {
        let test = TestWindows::new("windows", Prefs::default());
        let (first, second) = (test.open(None), test.open(None));
        test.loading(Opening {
            background: true,
            ..Opening::default()
        });
        test.windows.used(&second);
        test.windows.used(&first);
        let of = |windows: OpenWindows| -> Vec<_> {
            let windows = windows.windows.into_iter();
            windows.map(|it| (it.id, it.current)).collect()
        };
        let (one, two) = (first.id.0, second.id.0);
        assert_eq!(of(list(native(&second))), [(one, false), (two, true)]);
    }

    #[test]
    fn a_tab_gets_a_window_of_its_own_that_is_kept() {
        let test = TestWindows::new("own-window", Prefs::default());
        let from = test.open(Some(json!("others")));
        move_tab(native(&from), to(TabTarget::NewWindow)).unwrap();
        let [_, new] = &test.windows.all()[..] else {
            panic!("one window more")
        };
        assert_eq!(new.placement(), from.next_place());
        // Stored at once, because the old one removes it now.
        assert!(stored(&test).contains(&tabs(&["tab"])));
        // Also when the person prefers to start with the home page.
        assert_eq!(test.ask_start(new).session, tabs(&["tab"]));
    }

    #[test]
    fn a_page_that_has_not_started_begins_with_the_tab() {
        let test = TestWindows::new("arrives", Prefs::default());
        let from = test.open(None);
        let other = test.loading(Opening::default());
        let id = other.id.0;
        move_tab(native(&from), to(TabTarget::Window { id })).unwrap();
        test.settle();
        assert_eq!(arrived(&test), [] as [&str; 0]);
        assert_eq!(test.ask_start(&other).session, tabs(&["tab"]));
        test.windows.started(&other);
        test.settle();
        assert_eq!(arrived(&test), [] as [&str; 0]);
        assert_eq!(test.windows.all().len(), 2);
    }

    fn tabs(tabs: &[&str]) -> Option<Value> {
        Some(json!({ "tabs": tabs }))
    }

    fn stored(test: &TestWindows) -> Vec<Option<Value>> {
        test.stored().into_iter().map(|it| it.session).collect()
    }

    #[test]
    fn a_tab_is_stored_in_its_new_window_before_the_old_one_removes_it() {
        let test = TestWindows::new("tab-stored", Prefs::default());
        let from = test.open(tabs(&["tab", "old"]));
        let other = test.open(tabs(&["other"]));
        test.start(&other);
        let id = other.id.0;
        move_tab(native(&from), to(TabTarget::Window { id })).unwrap();
        // Nothing has run in the meantime. Both have it until the old one stores its tabs.
        let both = [tabs(&["other", "tab"]), tabs(&["tab", "old"])];
        assert_eq!(stored(&test), both);
        test.settle_until(|| !arrived(&test).is_empty());

        // Its page ends before it stores the tab, and the next one gets it only once.
        other.contents.started.set(false);
        assert_eq!(test.ask_start(&other).session, both[0]);
        test.windows.started(&other);
        test.settle();
        assert_eq!(arrived(&test).len(), 1);
    }

    #[test]
    fn a_tab_that_comes_while_a_page_starts_reaches_it_once() {
        let test = TestWindows::new("tab-between", Prefs::default());
        let from = test.open(None);
        let other = test.loading(Opening {
            saved: SavedWindow {
                placement: None,
                session: tabs(&["old"]),
            },
            previous_run: true,
            ..Opening::default()
        });
        let mut moved = to(TabTarget::Window { id: other.id.0 });
        move_tab(native(&from), moved.clone()).unwrap();
        assert_eq!(test.ask_start(&other).session, tabs(&["old", "tab"]));
        // The page has its answer, but not yet from here.
        moved.tab = json!("late");
        move_tab(native(&from), moved).unwrap();
        save_session(native(&other), json!({ "tabs": ["old", "tab"] }));
        assert!(stored_soon(&test).contains(&tabs(&["old", "tab", "late"])));
        test.windows.started(&other);
        test.settle();
        assert_eq!(arrived(&test), ["tab \"late\" None"]);
        // What the person closes does not come back.
        save_session(native(&other), json!({ "tabs": ["late"] }));
        assert_eq!(other.saved().session, tabs(&["late"]));
    }

    /// Without waiting for the time after which changes are stored.
    fn stored_soon(test: &TestWindows) -> Vec<Option<Value>> {
        assert!(test.windows.save_expected.get());
        test.windows.save();
        stored(test)
    }

    #[test]
    fn who_starts_with_the_home_page_keeps_a_tab_that_was_moved() {
        let home = Prefs {
            start_home: true,
            ..Prefs::default()
        };
        let test = TestWindows::new("tab-home", home);
        let from = test.open(None);
        let other = test.loading(Opening {
            saved: SavedWindow {
                placement: None,
                session: tabs(&["old"]),
            },
            previous_run: true,
            ..Opening::default()
        });
        let id = other.id.0;
        move_tab(native(&from), to(TabTarget::Window { id })).unwrap();
        let start = opening::start(native(&other), home, None);
        assert_eq!(start.unwrap().session, tabs(&["tab"]));
    }

    #[test]
    fn a_tab_returns_when_its_window_closes_before_it_has_loaded() {
        let test = TestWindows::new("tab-returns", Prefs::default());
        let from = test.open(tabs(&["old"]));
        test.start(&from);
        let other = test.loading(Opening::default());
        let id = other.id.0;
        move_tab(native(&from), to(TabTarget::Window { id })).unwrap();
        test.windows.close(&other);
        assert_eq!(stored(&test), [tabs(&["old", "tab"])]);
        test.settle_until(|| !arrived(&test).is_empty());
        assert_eq!(arrived(&test), ["tab \"tab\" None"]);

        // One of its own whose notice the person has closed.
        move_tab(native(&from), to(TabTarget::NewWindow)).unwrap();
        let [_, new] = &test.windows.all()[..] else {
            panic!("one window more")
        };
        test.windows.give_up(new.id);
        test.settle_until(|| arrived(&test).len() == 2);
        assert_eq!(test.windows.all().len(), 1);
    }

    #[test]
    fn a_tab_whose_old_window_is_gone_goes_to_another_one() {
        let test = TestWindows::new("tab-nowhere", Prefs::default());
        let from = test.open(None);
        let left = test.open(None);
        test.start(&left);
        let other = test.loading(Opening::default());
        let id = other.id.0;
        move_tab(native(&from), to(TabTarget::Window { id })).unwrap();
        test.windows.close(&from);
        test.windows.close(&other);
        assert_eq!(left.saved().session, tabs(&["tab"]));

        // Without any other window it is there again with the next start.
        let last = test.loading(Opening::default());
        let id = last.id.0;
        move_tab(native(&left), to(TabTarget::Window { id })).unwrap();
        left.contents.session.take();
        test.windows.close(&left);
        test.windows.close(&last);
        assert_eq!(stored(&test), [tabs(&["tab"])]);
    }

    #[test]
    fn a_tab_that_its_window_has_shown_goes_with_it() {
        let test = TestWindows::new("tab-shown", Prefs::default());
        let (from, other) = (test.open(None), test.open(None));
        test.start(&other);
        let id = other.id.0;
        move_tab(native(&from), to(TabTarget::Window { id })).unwrap();
        test.windows.close(&other);
        test.settle();
        assert_eq!(from.saved().session, None);
        assert_eq!(arrived(&test).len(), 1);
    }

    #[test]
    fn a_tab_stays_when_no_window_can_take_it() {
        let test = TestWindows::new("stays", Prefs::default());
        let from = test.open(None);
        let refused = |id| {
            let moved = move_tab(native(&from), to(TabTarget::Window { id }));
            moved.map(drop).unwrap_err()
        };
        assert_eq!(refused(99), ErrorCode::NotFound);
        let hidden = test.loading(Opening {
            background: true,
            ..Opening::default()
        });
        assert_eq!(refused(hidden.id.0), ErrorCode::NotFound);
        // An interface that never asks for `app.start` knows nothing about tabs.
        let old = test.open(None);
        assert_eq!(refused(old.id.0), ErrorCode::Unavailable);
        // Nor does one with something else than tabs.
        let strange = test.loading(Opening {
            saved: SavedWindow {
                placement: None,
                session: Some(json!(["tab"])),
            },
            ..Opening::default()
        });
        assert_eq!(refused(strange.id.0), ErrorCode::Unavailable);
        assert_eq!(test.windows.all().len(), 4);
    }

    #[test]
    fn a_dropped_tab_goes_to_what_lies_below_the_pointer() {
        let test = TestWindows::new("dropped", Prefs::default());
        let (from, other) = (test.open(None), test.open(None));
        test.start(&other);
        let mut at = POINT { x: 40, y: 30 };
        // SAFETY: a plain call; the point lives until it returns.
        assert!(unsafe { ClientToScreen(other.handle, &mut at) }.as_bool());
        let drop = |window: HWND, at| {
            let drop = Dropped { at, window };
            test.windows.drop_tab(&from, json!("tab"), drop)
        };
        assert_eq!(drop(from.handle, at), Err(ErrorCode::Cancelled));
        assert_eq!(drop(other.handle, at), Ok(()));
        test.settle_until(|| !arrived(&test).is_empty());
        let css = |pixels: f64| pixels * 96.0 / f64::from(other.dpi());
        let point = Some((css(40.0), css(30.0)));
        assert_eq!(arrived(&test), [format!("tab \"tab\" {point:?}")]);

        // Nothing, or a window of another application.
        assert_eq!(drop(HWND::default(), POINT { x: 200, y: 100 }), Ok(()));
        let [.., new] = &test.windows.all()[..] else {
            panic!("no window")
        };
        assert!(exists(new) && !visible(new));
        let (size, wanted) = (area(new), area(&from));
        assert_eq!(size.right - size.left, wanted.right - wanted.left);
        assert!(size.left <= 200 && size.top <= 100);
        test.ready(new);
        assert!(visible(new));
    }

    #[test]
    fn a_window_dropped_at_the_edge_of_the_screen_can_be_reached() {
        let test = TestWindows::new("edge", Prefs::default());
        let from = test.open(None);
        let work = crate::window::monitor_of(from.handle).rcWork;
        let corner = POINT {
            x: work.right - 1,
            y: work.bottom - 1,
        };
        let window = HWND::default();
        let drop = Dropped { at: corner, window };
        test.windows.drop_tab(&from, json!("tab"), drop).unwrap();
        let [_, new] = &test.windows.all()[..] else {
            panic!("no window")
        };
        let place = area(new);
        // The borders are invisible and may lie outside.
        let (side, below) = crate::window::placement::borders(new.dpi());
        assert!(place.right - side <= work.right && place.bottom - below <= work.bottom);
        assert!(place.left + side >= work.left && place.top >= work.top);
    }
}
