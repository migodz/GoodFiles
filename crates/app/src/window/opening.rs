//! How a window begins: what its page starts with, and when it appears.

use super::location::{resolve, resolve_soon};
use super::tabs::Arrivals;
use super::{Window, Windows, windows};
use crate::args::Location;
use crate::environment;
use crate::outbox::Outgoing;
use crate::prefs::Prefs;
use crate::state::SavedWindow;
use crate::webview::WebView;
use gf_contracts::app::{EnvironmentChanged, OpenRequested, WindowStart, WindowStateChanged};
use gf_contracts::shell::{GlobalShortcutPressed, NotificationActivated};
use gf_contracts::{ErrorCode, Event};
use gf_runtime::{Context, NativeWindow, perf};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The interface starts without a folder when it is not known this soon what to show. Long
/// enough for any disk that is awake.
const START_PATIENCE: Duration = Duration::from_millis(100);

/// Events that ask a page for something. They wait until it can hear them; anything else that a
/// page misses while it loads, it asks for itself.
const REQUESTS: [&str; 2] = [GlobalShortcutPressed::NAME, NotificationActivated::NAME];

#[derive(Default)]
pub struct Opening {
    pub saved: SavedWindow,
    /// `saved` is from the previous run, so the person can choose not to see its tabs.
    pub previous_run: bool,
    pub locations: Vec<Location>,
    /// Stay hidden until somebody asks for a window.
    pub background: bool,
    /// Appear without taking the keyboard from another window.
    pub quiet: bool,
}

type Waiting = Box<dyn FnOnce(&Context)>;

/// Part of a window that follows its page.
#[derive(Default)]
pub struct Contents {
    /// Last known session: the restored one, then what the page stored.
    pub session: RefCell<Option<Value>>,
    pub previous_run: Cell<bool>,
    /// What the page has not been told yet, because it has not started.
    pub locations: RefCell<Vec<Location>>,
    /// The first of `locations` is in the address of the page.
    in_address: Cell<bool>,
    pub background: Cell<bool>,
    pub shown: Cell<bool>,
    pub quiet: Cell<bool>,
    maximized: Cell<bool>,
    /// The person moves the window or changes its size right now.
    pub moving: Cell<bool>,
    /// The page has asked for `app.start` at some time.
    pub asked: Cell<bool>,
    /// The page that is loaded has the answer, so it knows what events are about.
    pub started: Cell<bool>,
    waiting: RefCell<Vec<Waiting>>,
    pub arrivals: Arrivals,
    /// Counts up; the largest number is the window that was used last.
    pub used: Cell<u32>,
}

/// Whether a page can be told to show something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hears {
    Now,
    /// It asks when it starts.
    Later,
    /// An interface that only reads its address. Goes away when it asks for `app.start`.
    Never,
}

impl Contents {
    pub fn new(opening: Opening) -> Self {
        Self {
            session: RefCell::new(opening.saved.session),
            previous_run: Cell::new(opening.previous_run),
            locations: RefCell::new(opening.locations),
            background: Cell::new(opening.background),
            quiet: Cell::new(opening.quiet),
            maximized: Cell::new(opening.saved.placement.is_some_and(|p| p.maximized)),
            ..Self::default()
        }
    }

    /// Folder for the address of the page, for an interface that does not ask for `app.start`.
    pub fn address(&self) -> Option<String> {
        let path = self.locations.borrow().first()?.path.clone();
        self.in_address.set(path.is_some());
        path
    }
}

/// `app.start` has no parameters. Longer messages, which can have thousands of file names, are
/// others and need not be searched.
const LONGEST_START: usize = 256;

/// Whether a message of the page asks for `app.start`. Quotation marks within a value have a
/// backslash before them, so no text of the person looks like this.
pub fn is_start(json: &str) -> bool {
    json.len() <= LONGEST_START && json.contains(r#""method":"app.start""#)
}

/// Answers `app.start`. For a worker thread.
pub fn answer_start(context: &Context) -> gf_runtime::Result<WindowStart> {
    let mut locations = context.on_window_thread(|window| {
        let (_, window) = of(window)?;
        window.contents.asked.set(true);
        window.contents.started.set(false);
        Some(window.contents.locations.take())
    })?;
    let mut locations = locations.take().ok_or(ErrorCode::Unavailable)?;
    let first = (!locations.is_empty()).then(|| resolve_soon(locations.remove(0)));
    let known = first.as_ref().map(|it| it.recv_timeout(START_PATIENCE));
    let late = first.filter(|_| matches!(known, Some(Err(_))));
    let open = known.and_then(Result::ok).flatten();
    let prefs = Prefs::read(context);
    let start = context
        .on_window_thread(move |window| start(window, prefs, open))?
        .ok_or(ErrorCode::Unavailable)?;
    if late.is_some() || !locations.is_empty() {
        let new_tab = start.session.is_some();
        let context = context.clone();
        std::thread::spawn(move || {
            if let Some(open) = late.and_then(|late| late.recv().ok()).flatten() {
                show_in(&context, OpenRequested { new_tab, ..open });
            }
            for open in locations.iter().filter_map(resolve) {
                show_in(&context, open);
            }
        });
    }
    Ok(start)
}

/// Asks the page of the window of this context to show a folder. The person may have closed the
/// window in the meantime; then they do not want to see it any more.
fn show_in(context: &Context, open: OpenRequested) {
    let _ = context.on_window_thread(|window| {
        if let Some((windows, window)) = of(window) {
            windows.tell(&window, open);
        }
    });
}

pub(super) fn start(
    window: NativeWindow,
    prefs: Prefs,
    open: Option<OpenRequested>,
) -> Option<WindowStart> {
    let (_, window) = of(window)?;
    let contents = &window.contents;
    if contents.previous_run.take() && prefs.start_home {
        contents.session.replace(contents.arrivals.session());
    }
    contents.arrivals.told();
    Some(WindowStart {
        session: contents.session.borrow().clone(),
        open,
        state: window.state(),
    })
}

/// Keeps what the tabs of a window show. Call on the window thread.
pub fn save_session(window: NativeWindow, session: Value) {
    if let Some((windows, window)) = of(window) {
        let session = window.contents.arrivals.stored(session);
        window.contents.session.replace(Some(session));
        windows.expect_save();
    }
}

fn of(window: NativeWindow) -> Option<(Rc<Windows>, Rc<Window>)> {
    let windows = windows()?;
    let window = windows.of_handle(window)?;
    Some((windows, window))
}

impl Windows {
    /// Shows locations in a window whose page has started or will start. The window does not
    /// wait for the disk.
    pub(super) fn give(&self, window: &Window, locations: Vec<Location>, new_tab: bool) {
        if window.hears() == Hears::Later {
            window.contents.locations.borrow_mut().extend(locations);
            return;
        }
        let Some(runtime) = self.runtime.get() else {
            return;
        };
        let context = runtime.context().for_window(window.id);
        std::thread::spawn(move || {
            for (index, open) in locations.iter().filter_map(resolve).enumerate() {
                let new_tab = new_tab || index > 0;
                show_in(&context, OpenRequested { new_tab, ..open });
            }
        });
    }

    /// Sends an event to one window, after its page has learned what it starts with.
    pub(super) fn tell(&self, window: &Window, event: impl Event) {
        let id = window.id;
        let send: Waiting = Box::new(move |context| context.for_window(id).emit_to_window(event));
        if window.hears() == Hears::Later {
            window.contents.waiting.borrow_mut().push(send);
        } else if let Some(runtime) = self.runtime.get() {
            send(runtime.context());
        }
    }

    /// Hands an event of a module to the page.
    pub(super) fn deliver_event(&self, window: &Window, name: &'static str, json: String) {
        if REQUESTS.contains(&name) && window.hears() == Hears::Later {
            let (outbox, id) = (self.outbox.clone(), window.id);
            let send = move |_: &Context| outbox.push(Outgoing::Event(id, name, json));
            window.contents.waiting.borrow_mut().push(Box::new(send));
        } else {
            window.with_view(|view| view.send(&json));
        }
    }

    /// Sends what the page could not hear before.
    fn release(&self, window: &Window) {
        if let Some(runtime) = self.runtime.get() {
            for send in window.contents.waiting.take() {
                send(runtime.context());
            }
        }
    }

    /// The page has the answer to `app.start`.
    pub(super) fn started(&self, window: &Window) {
        window.contents.started.set(true);
        // They may have changed after the answer was put together.
        window.report_state();
        window.report_environment();
        self.release(window);
        self.tell_tabs(window);
    }
}

impl Window {
    pub fn hears(&self) -> Hears {
        if self.contents.started.get() {
            Hears::Now
        } else if self.contents.asked.get() || !self.ready.get() {
            Hears::Later
        } else {
            Hears::Never
        }
    }

    /// The page has drawn itself. A window in the background waits; any other one appears.
    pub fn page_ready(&self) {
        if self.hears() == Hears::Never {
            let mut locations = self.contents.locations.take();
            let in_address = self.contents.in_address.take() && !locations.is_empty();
            if in_address {
                locations.remove(0);
            }
            if let Some(windows) = windows().filter(|_| !locations.is_empty()) {
                windows.instead_of(self, locations);
                if !in_address && !self.contents.shown.get() {
                    // A window that shows the folder takes its place.
                    return;
                }
            }
            self.report_environment();
            windows().inspect(|windows| windows.release(self));
        }
        self.recovered();
        if self.contents.background.get() {
            self.with_view(|view| {
                view.set_resting(true);
                if view.is_resting() == Ok(true) {
                    perf::mark("window:resting");
                }
            });
        } else if !self.contents.shown.get() {
            self.appear();
        }
    }

    pub fn appear(&self) {
        self.contents.shown.set(true);
        let quiet = self.contents.quiet.get();
        let how = match (self.contents.maximized.get(), quiet) {
            (true, _) => SW_SHOWMAXIMIZED,
            (false, true) => SW_SHOWNOACTIVATE,
            (false, false) => SW_SHOWNORMAL,
        };
        let windows = windows();
        let front = windows.as_ref().and_then(|windows| windows.last_used());
        let front = front.filter(|front| quiet && front.contents.shown.get());
        if let Some(wait) = &*self.wait.borrow() {
            wait.settle();
        }
        // SAFETY: plain calls on live windows.
        unsafe {
            let _ = ShowWindow(self.handle, how);
            if let Some(front) = front {
                // Behind the window in use. Windows activates a maximised one, so give it back.
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                let _ = SetWindowPos(self.handle, Some(front.handle), 0, 0, 0, 0, flags);
                if GetForegroundWindow() == self.handle {
                    let _ = SetForegroundWindow(front.handle);
                }
            } else {
                let _ = SetForegroundWindow(self.handle);
                self.with_view(WebView::focus);
            }
        }
        self.wait.take();
        perf::mark("window:shown");
        // They must not compete with this one while it starts.
        if let Some(windows) = windows {
            windows.open_rest();
        }
    }

    pub fn come_forward(&self) {
        // One that has not appeared yet comes to the front when it does.
        if !self.contents.shown.get() {
            self.contents.quiet.set(false);
            return;
        }
        // SAFETY: plain calls on a live window.
        unsafe {
            if IsIconic(self.handle).as_bool() {
                let _ = ShowWindow(self.handle, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.handle);
        }
    }

    pub fn will_be_maximized(&self) -> bool {
        !self.contents.shown.get() && self.contents.maximized.get()
    }

    pub fn state(&self) -> WindowStateChanged {
        // SAFETY: plain calls on a live window.
        let (maximized, focused) = unsafe {
            (
                IsZoomed(self.handle).as_bool(),
                GetForegroundWindow() == self.handle,
            )
        };
        WindowStateChanged {
            maximized: maximized || self.will_be_maximized(),
            focused,
            fullscreen: self.before_fullscreen.borrow().is_some(),
        }
    }

    pub fn report_state(&self) {
        self.report(self.state());
    }

    pub fn report_environment(&self) {
        self.report(EnvironmentChanged {
            info: environment::info(),
        });
    }

    /// Sends what the page gets again when it starts, so it is not kept for one that has not.
    fn report(&self, event: impl Event) {
        if self.hears() == Hears::Later {
            return;
        }
        if let Some(runtime) = windows().and_then(|windows| windows.runtime.get().cloned()) {
            let context = runtime.context().for_window(self.id);
            context.emit_to_window(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::tests::{TestWindows, folder, native, visible};
    use gf_contracts::Command;
    use gf_contracts::app::GetStart;
    use serde_json::json;

    #[test]
    fn who_starts_with_the_home_page_gets_only_moved_tabs_back() {
        let home = Prefs {
            start_home: true,
            ..Prefs::default()
        };
        let test = TestWindows::new("home", Prefs::default());
        let window = test.open(Some(json!("moved")));
        let session = start(native(&window), home, None).unwrap().session;
        assert_eq!(session, Some(json!("moved")));

        window.contents.previous_run.set(true);
        assert_eq!(start(native(&window), home, None).unwrap().session, None);
        // A page that loads again continues where it was.
        save_session(native(&window), json!("new"));
        let session = start(native(&window), home, None).unwrap().session;
        assert_eq!(session, Some(json!("new")));
    }

    #[test]
    fn the_first_question_of_a_page_is_recognised() {
        let message = |method: &str, params| {
            json!({ "id": 1, "method": method, "params": params }).to_string()
        };
        assert!(is_start(&message(GetStart::NAME, json!({}))));
        let text = json!({ "path": message(GetStart::NAME, json!({})) });
        assert!(!is_start(&message("browse.open", text)));
        // Nobody searches a long message, not even this one.
        let long = json!({ "names": "a".repeat(LONGEST_START) });
        assert!(!is_start(&message(GetStart::NAME, long)));
    }

    #[test]
    fn a_page_hears_nothing_before_it_has_the_answer_to_its_start() {
        let test = TestWindows::new("start", Prefs::default());
        let window = test.loading(Opening {
            locations: vec![folder("D:\\a"), folder("D:\\b")],
            ..Opening::default()
        });
        // While it loads, a later start does not open a second window.
        test.windows.used(&window);
        test.windows.show(vec![folder("D:\\c")], false);
        assert_eq!(test.windows.all().len(), 1);

        let answer = test.ask_start(&window);
        assert_eq!(answer.open.unwrap().path, "D:\\a");
        test.windows.tell(
            &window,
            OpenRequested {
                path: "D:\\d".into(),
                select: Vec::new(),
                new_tab: true,
            },
        );
        window.report_state();
        test.settle();
        assert_eq!(test.heard(), [] as [&str; 0]);

        test.windows.started(&window);
        test.settle_until(|| test.heard().len() >= 5);
        let mut heard = test.heard();
        heard.retain(|event| event.starts_with("open"));
        heard.sort();
        assert_eq!(heard, ["open D:\\b", "open D:\\c", "open D:\\d"]);
        assert!(test.heard().contains(&"state".to_owned()));

        // The same page loads again.
        window.contents.started.set(false);
        test.windows.show(vec![folder("D:\\e")], false);
        window.report_state();
        test.settle();
        assert_eq!(test.heard().len(), heard.len() + 2);
        assert_eq!(test.ask_start(&window).open.unwrap().path, "D:\\e");
    }

    /// Pages that never load note nothing, so this looks at what waits.
    #[test]
    fn requests_of_modules_wait_for_the_page_and_other_events_do_not() {
        let test = TestWindows::new("requests", Prefs::default());
        let window = test.loading(Opening::default());
        let waiting = || window.contents.waiting.borrow().len();
        let send = |name| test.windows.deliver_event(&window, name, String::new());
        send(GlobalShortcutPressed::NAME);
        send(NotificationActivated::NAME);
        send(EnvironmentChanged::NAME);
        assert_eq!(waiting(), 2);
        // An interface that never asks for `app.start` hears them when it is ready.
        test.ready(&window);
        assert_eq!(waiting(), 0);
        let name = |item| match item {
            Some(Outgoing::Event(id, name, _)) if id == window.id => name,
            _ => panic!("no event"),
        };
        let mut sent = std::iter::repeat_with(|| test.windows.outbox.next())
            .filter(|item| matches!(item, Some(Outgoing::Event(..)) | None))
            .map(name);
        let requests = sent.by_ref().filter(|name| REQUESTS.contains(name));
        assert_eq!(requests.take(2).collect::<Vec<_>>(), REQUESTS);

        // A page that loads again asks again, and hears them after the answer.
        test.start(&window);
        window.contents.started.set(false);
        send(GlobalShortcutPressed::NAME);
        assert_eq!(waiting(), 1);
        test.start(&window);
        assert_eq!(waiting(), 0);
    }

    #[test]
    fn a_window_that_waits_for_a_slow_disk_is_there_at_once() {
        let test = TestWindows::new("slow", Prefs::default());
        let window = test.open(None);
        test.ask_start(&window);
        test.windows.started(&window);
        window.contents.background.set(true);
        test.hide(&window);
        // Nothing here has looked at the disk when this returns.
        test.windows
            .show(vec![folder("\\\\no-such-server\\share\\说明.txt")], false);
        assert!(visible(&window));
        assert_eq!(test.windows.all().len(), 1);
    }
}
