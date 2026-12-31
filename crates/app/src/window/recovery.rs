//! Brings the interface back when a process of WebView2 has ended. A page that loads again asks
//! for `app.start` and gets the tabs that it stored last.

use super::lifetime::destroy;
use super::opening::Opening;
use super::{Page, Window, Windows, chinese, keep_error, windows};
use crate::outbox::Outgoing;
use crate::reports;
use crate::webview::{self, Crash};
use gf_runtime::WindowId;
use std::cell::{Cell, RefCell};
use std::cmp::Reverse;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result, w};

/// A window recovers this often within `PERIOD`. Then something is wrong that loading again does
/// not change, and the person decides.
const ATTEMPTS: usize = 3;
const PERIOD: Duration = Duration::from_secs(300);
/// WebView2 reports a page that hangs every few seconds. Two reports further apart than this are
/// about two moments, also when nothing was heard in between.
const STUCK_AGAIN: Duration = Duration::from_secs(30);
/// Reports about the same crash arrive within this time.
const TOGETHER: Duration = Duration::from_secs(1);
/// WebView2 may report a crash this long after the first call that fails because of it.
const REPORT_DELAY: Duration = Duration::from_secs(1);

/// What a window knows about its crashes.
#[derive(Default)]
pub struct Recovery {
    /// Number of the view that counts; reports of older ones are out of date.
    pub view: Cell<u32>,
    /// Counts the pages, so that an answer to one that is gone does not reach the next.
    pub page: Cell<u32>,
    /// From the crash until the interface has drawn itself again.
    pub active: Cell<bool>,
    /// When the page was last reported not to react. It has not been heard since.
    pub stuck: Cell<Option<Instant>>,
    /// Nothing happens any more until somebody asks for it.
    pub given_up: Cell<bool>,
    /// Exit code of the process that ended last.
    code: Cell<Option<u32>>,
    attempts: RefCell<Vec<Instant>>,
}

impl Recovery {
    fn begin(&self) {
        self.active.set(true);
        self.stuck.take();
    }

    /// Whether the page has hung since the last report as well.
    fn still_stuck(&self, now: Instant) -> bool {
        let before = self.stuck.replace(Some(now));
        before.is_some_and(|at| now.saturating_duration_since(at) < STUCK_AGAIN)
    }

    /// Whether to try once more.
    fn attempt(&self, now: Instant) -> bool {
        let mut attempts = self.attempts.borrow_mut();
        attempts.retain(|&at| now.saturating_duration_since(at) < PERIOD);
        let more = attempts.len() < ATTEMPTS;
        attempts.push(now);
        self.given_up.set(!more);
        more
    }

    fn just_now(&self, now: Instant) -> bool {
        let attempts = self.attempts.borrow();
        let last = attempts.last().copied();
        last.is_some_and(|at| now.saturating_duration_since(at) < TOGETHER)
    }

    fn forgive(&self) {
        self.attempts.take();
        self.given_up.set(false);
    }
}

/// The browser process, which all windows share.
pub struct Browser {
    /// Counts the starts, so that what belongs to an earlier one is known.
    pub number: Cell<u32>,
    /// It starts right now.
    starts: Cell<bool>,
    /// A box asks the person what to do.
    asking: Cell<bool>,
    actions: Actions,
}

/// Replaced in tests, which have no WebView2 and nobody who answers.
pub struct Actions {
    /// Starts the browser process; `browser_started` follows.
    pub start: Box<dyn Fn() -> Result<()>>,
    /// Asks whether to load the interface again after all.
    pub ask: Box<dyn Fn(HWND) -> bool>,
    /// Keeps a report, with the exit code of the process that has failed.
    pub report: Box<dyn Fn(Option<u32>)>,
}

impl Default for Actions {
    fn default() -> Self {
        let done = |result| {
            if let Some(windows) = windows() {
                windows.browser_started(result);
            }
        };
        Self {
            start: Box::new(move || webview::start_environment(done)),
            ask: Box::new(ask),
            report: Box::new(reports::interface_failed),
        }
    }
}

impl Browser {
    pub fn new(actions: Actions) -> Self {
        Self {
            number: Cell::new(0),
            starts: Cell::new(false),
            asking: Cell::new(false),
            actions,
        }
    }
}

/// Runs `task` from the message loop, because WebView2 must not be used in a loop within its
/// events.
fn soon(windows: &Windows, task: impl FnOnce(&Windows) + Send + 'static) {
    windows.outbox.push(Outgoing::Do(Box::new(move || {
        if let Some(windows) = self::windows().filter(|it| !it.leaving.get() && !it.ended.get()) {
            task(&windows);
        }
    })));
}

impl Page {
    pub(super) fn has_crashed(&self, crash: Crash, code: Option<u32>) {
        let (id, view) = (self.window, self.view);
        if let Some(windows) = windows() {
            soon(&windows, move |windows| {
                if let Some(window) = windows.get(id) {
                    window.recovery.code.set(code);
                }
                windows.crashed(id, view, crash, Instant::now());
            });
        }
    }
}

impl Windows {
    pub(super) fn start_browser(&self) -> Result<()> {
        if self.browser.starts.replace(true) {
            return Ok(());
        }
        let started = (self.browser.actions.start)();
        if started.is_err() {
            self.browser.starts.set(false);
        }
        started
    }

    pub(super) fn browser_started(&self, result: Result<webview::Environment>) {
        self.browser.starts.set(false);
        match result {
            Ok(environment) => {
                *self.environment.borrow_mut() = Some(environment);
                for window in self.all() {
                    if window.view.borrow().is_none() && !window.recovery.given_up.get() {
                        self.create_view(&window);
                    }
                }
            }
            // The first start of all.
            Err(error) if self.browser.number.get() == 0 => self.fail(error),
            Err(_) => soon(self, |windows| windows.browser_ended(Instant::now(), false)),
        }
    }

    /// Part of WebView2 behind a view has ended or does not react.
    fn crashed(&self, id: WindowId, view: u32, crash: Crash, now: Instant) {
        let current = |window: &Rc<Window>| window.recovery.view.get() == view;
        let Some(window) = self.get(id).filter(current) else {
            return;
        };
        // A long task or a busy computer looks the same at first. WebView2 reports again after
        // some seconds, unless the page has reacted.
        if crash == Crash::Stuck && !window.recovery.still_stuck(now) {
            return;
        }
        keep_error(format!("A process of WebView2 has failed: {crash:?}."));
        match crash {
            Crash::Browser => self.browser_ended(now, true),
            // The second time in a row, the page alone is not the problem.
            Crash::Page | Crash::Stuck => {
                let reload = !window.recovery.active.get();
                self.recover(&window, now, reload);
            }
        }
    }

    /// All views are gone, and the environment with them. `reported` when a crash may have been
    /// reported for the page of a window as well.
    fn browser_ended(&self, now: Instant, reported: bool) {
        self.environment.take();
        self.browser.number.set(self.browser.number.get() + 1);
        let mut go_on = false;
        for window in self.all() {
            window.lose_page();
            window.recovery.view.set(0);
            if let Some(view) = window.view.take() {
                view.close();
            }
            let same = reported && window.recovery.just_now(now);
            go_on |= (same && !window.recovery.given_up.get()) || window.recovery.attempt(now);
        }
        if go_on && self.start_browser().is_err() {
            soon(self, |windows| windows.browser_ended(Instant::now(), false));
        }
        self.explain();
    }

    /// The new page of a window that recovers has failed, too.
    pub(super) fn failed_again(&self, id: WindowId) {
        soon(self, move |windows| {
            if let Some(window) = windows.get(id) {
                windows.recover(&window, Instant::now(), false);
            }
        });
    }

    fn recover(&self, window: &Rc<Window>, now: Instant, reload: bool) {
        window.lose_page();
        if window.recovery.attempt(now) {
            self.restart_page(window, reload);
        } else {
            self.explain();
        }
    }

    fn restart_page(&self, window: &Rc<Window>, reload: bool) {
        let view = window.view.borrow().clone();
        if reload && view.is_some_and(|view| view.reload().is_ok()) {
            return;
        }
        if self.environment.borrow().is_some() {
            // The old view stays until then, so that the browser process does not end.
            self.create_view(window);
        } else if self.start_browser().is_err() {
            self.failed_again(window.id);
        }
    }

    /// Tries again although the window had given up.
    pub(super) fn revive(&self, window: &Rc<Window>) {
        if window.recovery.given_up.get() {
            window.recovery.forgive();
            self.restart_page(window, false);
        }
    }

    /// Asks the person what to do with windows that have given up. Hidden ones try again when
    /// somebody wants to see them.
    fn explain(&self) {
        let given_up = || {
            let mut windows = self.all();
            windows.retain(|it| it.recovery.given_up.get() && !it.contents.background.get());
            windows
        };
        let affected = given_up();
        let Some(first) = affected.first() else {
            return;
        };
        if !self.started.load(std::sync::atomic::Ordering::Relaxed) {
            self.fail(E_FAIL.into());
            return;
        }
        if self.browser.asking.replace(true) {
            return;
        }
        (self.browser.actions.report)(first.recovery.code.get());
        affected.iter().for_each(|window| drop(window.wait.take()));
        // A window that has not appeared cannot own a box that should be seen.
        let owner = match first.contents.shown.get() {
            true => first.handle,
            false => HWND::default(),
        };
        let again = (self.browser.actions.ask)(owner);
        self.browser.asking.set(false);
        // Others may have given up while the box was open.
        let affected = given_up();
        if again {
            affected.iter().for_each(|window| self.revive(window));
        } else if affected.len() == self.all().len() {
            // Nothing is left to use. The next start brings all of them back.
            self.save();
            if self.transfers.unfinished() {
                self.go_on_unseen(&affected);
            }
            for window in &affected {
                // They are stored with it.
                window.contents.arrivals.clear();
                destroy(window);
            }
        } else {
            affected.iter().for_each(|window| self.close(window));
        }
    }

    /// The windows close, but file operations go on. Whoever starts the application in the
    /// meantime gets the windows back like after an end: one waits in the background, and the
    /// others follow it.
    fn go_on_unseen(&self, windows: &[Rc<Window>]) {
        let mut windows = windows.to_vec();
        windows.sort_by_key(|window| Reverse(window.contents.used.get()));
        let mut saved = windows.iter().map(|window| window.saved());
        let opened = self.open(Opening {
            saved: saved.next().unwrap_or_default(),
            previous_run: true,
            background: true,
            ..Opening::default()
        });
        if opened.is_ok() {
            self.rest.borrow_mut().splice(0..0, saved);
        }
    }

    /// Something could not be handed to the page. Says so, unless that was the first sign of a
    /// crash.
    pub(super) fn contents_failed(&self, window: &Window, error: &windows::core::Error) {
        if !window.ready.get() || window.reported.replace(true) {
            return;
        }
        let (id, view) = (window.id, window.recovery.view.get());
        let (outbox, text) = (self.outbox.clone(), error.to_string());
        std::thread::spawn(move || {
            std::thread::sleep(REPORT_DELAY);
            outbox.push(Outgoing::Do(Box::new(move || {
                let window = windows().and_then(|windows| windows.get(id));
                let Some(window) = window else { return };
                if window.ready.get() && window.recovery.view.get() == view {
                    super::show_error(Some(window.handle), super::Problem::Contents, &text);
                } else {
                    window.reported.set(false);
                }
            })));
        });
    }
}

impl Window {
    /// The page is gone. What arrives for it waits for the next one.
    fn lose_page(&self) {
        self.recovery.begin();
        self.ready.set(false);
        self.contents.started.set(false);
    }

    /// The interface is there again.
    pub(super) fn recovered(&self) {
        if self.recovery.active.take() {
            // SAFETY: a plain call.
            if unsafe { GetForegroundWindow() } == self.handle {
                self.with_view(|view| view.focus());
            }
        }
    }
}

fn ask(owner: HWND) -> bool {
    let text = match chinese() {
        true => {
            "界面多次意外停止运行，GoodFiles 已不再自动重新载入。\n可以重试；如果取消，将关闭受影响的窗口。"
        }
        false => {
            "The interface stopped unexpectedly several times, so GoodFiles no longer reloads it automatically.\nYou can retry. If you cancel, the affected windows close."
        }
    };
    let owner = (!owner.is_invalid()).then_some(owner);
    let style = MB_RETRYCANCEL | MB_ICONERROR;
    // SAFETY: the texts live until the call returns.
    unsafe { MessageBoxW(owner, &HSTRING::from(text), w!("GoodFiles"), style) == IDRETRY }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::prefs::Prefs;
    use crate::transfers::tests::status;
    use crate::window::tests::{TestWindows, exists, native, visible};
    use crate::window::{answer_start, move_tab, save_session};
    use gf_contracts::app::{MoveTab, TabTarget, WindowStart};
    use serde_json::json;

    thread_local! {
        static STARTS: Cell<u32> = const { Cell::new(0) };
        static ASKED: Cell<u32> = const { Cell::new(0) };
        static REPORTED: Cell<Option<u32>> = const { Cell::new(None) };
        static ANSWER: Cell<bool> = const { Cell::new(false) };
    }

    /// Counts instead of starting WebView2 or showing a box.
    pub fn actions() -> Actions {
        let count = |counter: &Cell<u32>| counter.set(counter.get() + 1);
        Actions {
            start: Box::new(move || {
                STARTS.with(count);
                Ok(())
            }),
            ask: Box::new(move |_| {
                ASKED.with(count);
                ANSWER.get()
            }),
            report: Box::new(|code| REPORTED.set(code)),
        }
    }

    /// Starts of the browser process and questions to the person since the last call.
    fn done() -> (u32, u32) {
        (STARTS.take(), ASKED.take())
    }

    /// The tests have no views, so nothing can load again without a new browser process. Here
    /// one has started that does not get to views.
    fn browser_runs(test: &TestWindows) {
        test.windows.browser.starts.set(false);
    }

    fn crash(test: &TestWindows, window: &Window, crash: Crash, now: Instant) {
        let view = window.recovery.view.get();
        test.windows.crashed(window.id, view, crash, now);
    }

    fn asks_start(test: &TestWindows, window: &Window) -> WindowStart {
        let start = test.ask_start(window);
        test.windows.started(window);
        start
    }

    #[test]
    fn a_page_that_ends_loads_again_with_its_tabs() {
        let test = TestWindows::new("page-ends", Prefs::default());
        let window = test.open(Some(json!("old")));
        asks_start(&test, &window);
        save_session(native(&window), json!("tabs"));
        crash(&test, &window, Crash::Page, Instant::now());
        assert_eq!(done(), (1, 0));
        assert!(visible(&window) && !window.ready.get());

        // What comes in the meantime waits for the new page.
        window.report_state();
        let before = test.heard().len();
        test.settle();
        assert_eq!(test.heard().len(), before);
        assert_eq!(asks_start(&test, &window).session, Some(json!("tabs")));
        test.ready(&window);
        assert!(!window.recovery.active.get());
        assert_eq!(test.windows.all().len(), 1);
    }

    #[test]
    fn a_page_that_is_busy_for_a_moment_is_left_alone() {
        let test = TestWindows::new("busy", Prefs::default());
        let window = test.open(None);
        let now = Instant::now();
        crash(&test, &window, Crash::Stuck, now);
        assert!(window.ready.get());
        // It has reacted in the meantime.
        let page = Page {
            window: window.id,
            view: 0,
        };
        webview::Listener::message(&page, "{}".into());
        crash(&test, &window, Crash::Stuck, now);
        assert_eq!(done(), (0, 0));
        crash(&test, &window, Crash::Stuck, now);
        assert_eq!(done(), (1, 0));
        assert!(!window.ready.get());
    }

    #[test]
    fn two_moments_that_lie_apart_are_not_one_page_that_hangs() {
        let test = TestWindows::new("apart", Prefs::default());
        let window = test.open(None);
        let mut now = Instant::now();
        for _ in 0..3 {
            crash(&test, &window, Crash::Stuck, now);
            now += STUCK_AGAIN;
        }
        assert_eq!(done(), (0, 0));
        now -= STUCK_AGAIN / 2;
        crash(&test, &window, Crash::Stuck, now);
        assert_eq!(done(), (1, 0));
    }

    #[test]
    fn all_windows_lose_the_browser_process_only_once() {
        let test = TestWindows::new("browser-ends", Prefs::default());
        let windows = [test.open(None), test.open(None)];
        for (number, window) in windows.iter().enumerate() {
            window.recovery.view.set(number as u32 + 1);
        }
        // The process of a page can be reported as well.
        let now = Instant::now();
        crash(&test, &windows[0], Crash::Page, now);
        browser_runs(&test);
        done();
        // Every view reports it, with the number that it had then.
        for (number, window) in windows.iter().enumerate() {
            let view = number as u32 + 1;
            test.windows.crashed(window.id, view, Crash::Browser, now);
        }
        assert_eq!(done(), (1, 0));
        assert_eq!(test.windows.browser.number.get(), 1);
        for window in &windows {
            assert!(!window.ready.get());
            assert_eq!(window.recovery.attempts.borrow().len(), 1);
        }
    }

    #[test]
    fn repeated_crashes_end_with_a_question() {
        let test = TestWindows::new("repeated", Prefs::default());
        let window = test.open(Some(json!("tabs")));
        let other = test.open(None);
        let start = Instant::now();
        let mut at = start;
        let mut again = |times: usize| {
            for _ in 0..times {
                at += Duration::from_secs(10);
                crash(&test, &window, Crash::Page, at);
                browser_runs(&test);
            }
            done()
        };
        assert_eq!(again(ATTEMPTS), (3, 0));
        let page = Page {
            window: window.id,
            view: u32::MAX,
        };
        webview::Listener::crashed(&page, Crash::Page, Some(7));
        test.settle();
        assert_eq!(REPORTED.take(), None);
        // The person wants to try again, which counts from the beginning.
        ANSWER.set(true);
        assert_eq!(again(1), (1, 1));
        assert_eq!(REPORTED.take(), Some(7));
        assert_eq!(again(ATTEMPTS), (3, 0));
        ANSWER.set(false);
        assert_eq!(again(1), (0, 1));
        assert!(!exists(&window) && exists(&other));
    }

    #[test]
    fn crashes_that_lie_far_apart_do_not_add_up() {
        let recovery = Recovery::default();
        let mut at = Instant::now();
        for _ in 0..10 {
            assert!(recovery.attempt(at));
            at += PERIOD / ATTEMPTS as u32;
        }
        assert!(recovery.attempt(at) && recovery.just_now(at));
        assert!(!recovery.just_now(at + TOGETHER));
        assert!((0..ATTEMPTS).any(|_| !recovery.attempt(at)));
    }

    #[test]
    fn all_windows_come_back_with_the_next_start_when_none_can_be_shown() {
        let test = TestWindows::new("none", Prefs::default());
        let windows = [test.open(Some(json!(1))), test.open(Some(json!(2)))];
        let mut at = Instant::now();
        for _ in 0..=ATTEMPTS {
            at += Duration::from_secs(10);
            crash(&test, &windows[0], Crash::Browser, at);
            browser_runs(&test);
        }
        // One question for both.
        assert_eq!(done(), (3, 1));
        assert!(test.windows.all().is_empty() && test.ends());
        let sessions: Vec<_> = test.stored().into_iter().map(|it| it.session).collect();
        assert_eq!(sessions, [Some(json!(2)), Some(json!(1))]);
    }

    /// Crashes until nothing is tried any more.
    fn give_up(test: &TestWindows, window: &Window, how: Crash) {
        let mut at = Instant::now();
        for _ in 0..=ATTEMPTS {
            at += Duration::from_secs(10);
            crash(test, window, how, at);
            browser_runs(test);
        }
    }

    #[test]
    fn closing_what_cannot_be_shown_does_not_interrupt_file_operations() {
        let test = TestWindows::new("crash-copy", Prefs::default());
        let windows = [test.open(Some(json!(1))), test.open(Some(json!(2)))];
        test.windows.transfers.note(&status(1, "copy", "running"));
        give_up(&test, &windows[0], Crash::Browser);
        assert!(!windows.iter().any(|window| exists(window)));
        assert!(!test.ends());

        // Whoever starts it in the meantime gets everything back.
        test.windows.show(Vec::new(), false);
        let sessions = || -> Vec<_> {
            let all = test.windows.all().into_iter();
            all.map(|window| window.saved().session).collect()
        };
        assert_eq!(sessions(), [Some(json!(2))]);
        test.ready(&test.windows.all()[0]);
        assert_eq!(sessions(), [Some(json!(2)), Some(json!(1))]);
        test.windows.save();
        assert_eq!(test.stored().len(), 2);
    }

    #[test]
    fn a_moved_tab_returns_when_its_new_window_does_not_recover() {
        let test = TestWindows::new("crash-tab", Prefs::default());
        let from = test.open(Some(json!({ "tabs": ["old"] })));
        let to = test.open(None);
        asks_start(&test, &from);
        asks_start(&test, &to);
        crash(&test, &to, Crash::Page, Instant::now());
        browser_runs(&test);
        let tab = MoveTab {
            tab: json!("tab"),
            to: TabTarget::Window { id: to.id.0 },
        };
        move_tab(native(&from), tab).unwrap();
        give_up(&test, &to, Crash::Page);
        assert!(!exists(&to));
        let both = Some(json!({ "tabs": ["old", "tab"] }));
        assert_eq!(from.saved().session, both);
        assert_eq!(test.stored()[0].session, both);
        test.settle();
        assert!(test.heard().contains(&"tab \"tab\" None".to_owned()));
        done();
    }

    #[test]
    fn a_moved_tab_comes_back_with_its_new_window_when_no_window_can_be_shown() {
        let test = TestWindows::new("crash-tabs", Prefs::default());
        let to = test.open(None);
        let from = test.open(None);
        asks_start(&test, &to);
        crash(&test, &to, Crash::Browser, Instant::now());
        browser_runs(&test);
        let tab = MoveTab {
            tab: json!("tab"),
            to: TabTarget::Window { id: to.id.0 },
        };
        move_tab(native(&from), tab).unwrap();
        give_up(&test, &to, Crash::Browser);
        assert!(test.windows.all().is_empty() && test.ends());
        let sessions: Vec<_> = test.stored().into_iter().map(|it| it.session).collect();
        assert_eq!(sessions.len(), 2);
        assert!(sessions.contains(&Some(json!({ "tabs": ["tab"] }))));
        done();
    }

    #[test]
    fn a_hidden_window_tries_again_when_it_is_wanted() {
        let test = TestWindows::new("hidden-crash", Prefs::default());
        let window = test.loading(Opening {
            background: true,
            ..Opening::default()
        });
        test.ready(&window);
        let mut at = Instant::now();
        for _ in 0..=ATTEMPTS {
            at += Duration::from_secs(10);
            crash(&test, &window, Crash::Browser, at);
            browser_runs(&test);
        }
        assert_eq!(done(), (3, 0));
        assert!(exists(&window) && window.recovery.given_up.get());
        // One that is new needs the browser process, too.
        let new = test.loading(Opening::default());
        assert_eq!(done(), (1, 0));
        destroy(&new);
        browser_runs(&test);

        test.windows.show(Vec::new(), false);
        assert_eq!(done(), (1, 0));
        assert!(!visible(&window));
        test.ready(&window);
        assert!(visible(&window));
    }

    #[test]
    fn a_new_view_that_fails_counts_like_a_crash() {
        let test = TestWindows::new("fails-again", Prefs::default());
        let window = test.open(None);
        crash(&test, &window, Crash::Browser, Instant::now());
        for _ in 0..ATTEMPTS {
            browser_runs(&test);
            // A window that recovers is not one that could not be opened.
            test.windows.window_failed(window.id, &E_FAIL.into());
            test.settle();
        }
        assert_eq!(done(), (3, 1));
        assert!(!exists(&window));
    }

    #[test]
    fn an_answer_does_not_reach_the_next_page() {
        let test = TestWindows::new("answers", Prefs::default());
        let window = test.open(None);
        let context = test.windows.runtime.get().unwrap().context();
        let context = context.for_window(window.id);
        let asking = std::thread::spawn(move || answer_start(&context).is_ok());
        test.settle_until(|| asking.is_finished());
        assert!(asking.join().unwrap());
        let page = Page {
            window: window.id,
            view: 0,
        };
        let old = window.recovery.page.get();
        webview::Listener::loading(&page);
        test.windows.answer(window.id, old, "{}", true);
        assert!(!window.contents.started.get());
        let new = window.recovery.page.get();
        test.windows.answer(window.id, new, "{}", true);
        assert!(window.contents.started.get());
    }
}
