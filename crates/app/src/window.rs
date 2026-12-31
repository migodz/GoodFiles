//! Windows of the application and their message loop. Everything here runs on one thread,
//! which does no file work: requests go to the command pool and answers come back through
//! the outbox.

mod desktop;
mod frame;
mod icon;
mod leaving;
mod lifetime;
mod location;
mod notice;
mod opening;
mod overlay;
mod placement;
mod recovery;
mod tabs;

pub use desktop::Front;
pub use frame::set_maximize_button;
pub use leaving::transfers_finished;
pub use lifetime::{open_another, set_prefs};
pub use opening::{answer_start, save_session};
pub use tabs::{list as open_windows, move_tab};

use crate::outbox::{Outbox, Outgoing, WM_OUTBOX};
use crate::prefs::Prefs;
use crate::state::{SavedWindow, Store};
use crate::transfers::Transfers;
use crate::webview::{self, Crash, Environment, Listener, Pages, ResourceQuestion, WebView};
use crate::{colors, environment, reports};
use gf_contracts::app::WindowAction;
use gf_runtime::{NativeWindow, Runtime, WindowId, perf};
use gf_shell::Drops;
use leaving::Reason;
use notice::{Reactions, Wait};
use opening::Opening;
use recovery::{Actions, Browser, Recovery};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetMonitorInfoW, HMONITOR,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("GoodFiles.Window");
pub const DISPATCHER_CLASS: PCWSTR = w!("GoodFiles.Dispatcher");

/// First window size, at 100% scaling.
const FIRST_SIZE: (i32, i32) = (1440, 900);

/// After this time without a window, a notice says that it is still being opened. Being slow is
/// no failure: the first start of WebView2 takes far longer than any later one, and how long
/// depends on the computer. A start fails when Windows or WebView2 says so, or ends when the
/// person closes the notice.
const PATIENCE: Duration = Duration::from_secs(4);

const FIRST_WINDOW: WindowId = WindowId(1);

thread_local! {
    static WINDOWS: OnceCell<Rc<Windows>> = const { OnceCell::new() };
}

fn windows() -> Option<Rc<Windows>> {
    // Also asked by windows that are destroyed while the thread ends.
    WINDOWS.try_with(|cell| cell.get().cloned()).ok().flatten()
}

/// Whether windows are dark: as the settings say, or else as in Windows.
fn dark() -> bool {
    let chosen = windows().and_then(|windows| windows.prefs().dark);
    chosen.unwrap_or_else(environment::prefers_dark)
}

/// Whether what the application says itself is in Chinese.
fn chinese() -> bool {
    let chosen = windows().and_then(|windows| windows.prefs().chinese);
    chosen.unwrap_or_else(|| environment::info().locale.starts_with("zh"))
}

/// How long the first window may still take, `passed` milliseconds after the process has started.
fn patience_left(passed: f64) -> Duration {
    PATIENCE.saturating_sub(Duration::from_secs_f64(passed / 1e3))
}

/// Begins to wait for a window to appear.
fn start_wait(
    outbox: Arc<Outbox>,
    started: Arc<AtomicBool>,
    id: WindowId,
    patience: Duration,
) -> Wait {
    let starting = !started.load(Ordering::Relaxed);
    let give_up = move || {
        if !started.load(Ordering::Relaxed) {
            // Ending in order could wait for WebView2, which may not answer. No page has shown
            // or changed anything, so `windows.json` still has all there is to keep.
            // SAFETY: a plain call.
            let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
        }
        outbox.push(Outgoing::Do(Box::new(move || {
            if let Some(windows) = windows() {
                windows.give_up(id);
            }
        })));
    };
    let reactions = Reactions {
        log: Box::new(log_wait),
        give_up: Box::new(give_up),
    };
    Wait::start(patience, starting, reactions)
}

/// The time before there are windows. It begins with the process: another copy that does not
/// answer already keeps the person waiting.
pub struct Start {
    outbox: Arc<Outbox>,
    started: Arc<AtomicBool>,
    wait: Option<Wait>,
}

impl Start {
    /// `awaited` when somebody expects a window.
    pub fn new(outbox: Arc<Outbox>, awaited: bool) -> Self {
        // Before the first window of the process, which can be the notice. Fails only when a
        // manifest already set it.
        // SAFETY: a plain call.
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let started = Arc::new(AtomicBool::new(false));
        let wait = awaited.then(|| {
            let patience = patience_left(perf::now_ms());
            start_wait(outbox.clone(), started.clone(), FIRST_WINDOW, patience)
        });
        let this = Self {
            outbox,
            started,
            wait,
        };
        this.reaches("a copy that already runs");
        this
    }

    fn reaches(&self, step: &'static str) {
        if let Some(wait) = &self.wait {
            wait.reaches(step);
        }
    }
}

pub struct Windows {
    instance: HINSTANCE,
    /// Receives messages for the application as a whole.
    dispatcher: HWND,
    outbox: Arc<Outbox>,
    pages: Rc<Pages>,
    store: Store,
    transfers: Transfers,
    save_expected: Cell<bool>,
    /// `None` until they were read.
    prefs: Cell<Option<Prefs>>,
    /// Windows of the last run that are not open yet.
    rest: RefCell<Vec<SavedWindow>>,
    /// Counts how often a window was activated.
    clock: Cell<u32>,
    /// The application is ending, unless somebody has asked for something before. Nothing is
    /// stored any more.
    leaving: Cell<bool>,
    /// What was asked for before does not count any more either.
    must_end: Cell<bool>,
    /// Nobody needs the application, but it stays until the file operations are over.
    ends_later: Cell<bool>,
    /// Windows shows the person that file operations keep it from ending the session.
    blocking: Cell<bool>,
    /// Later starts can hand over what they were asked for.
    accepting: Cell<bool>,
    /// Requests that were accepted and are not carried out yet.
    promises: Cell<u32>,
    runtime: OnceCell<Arc<Runtime>>,
    drops: OnceCell<Drops>,
    environment: RefCell<Option<Environment>>,
    browser: Browser,
    /// Counts the views.
    views: Cell<u32>,
    open: RefCell<BTreeMap<u32, Rc<Window>>>,
    last: Cell<u32>,
    /// A window has appeared, so an error is no longer one of the start.
    started: Arc<AtomicBool>,
    /// Taken over from `Start` for the first window. `None` when nobody waits for that one.
    first_wait: RefCell<Option<Wait>>,
    /// The message loop is over; only the box with an error may follow.
    ended: Cell<bool>,
    failure: RefCell<Option<windows::core::Error>>,
    /// The start failed in the background, where nobody is told.
    failed_unseen: Cell<bool>,
}

/// What must not be lost when the application ends.
pub struct Kept {
    pub store: Store,
    pub transfers: Transfers,
}

struct Window {
    id: WindowId,
    handle: HWND,
    contents: opening::Contents,
    view: RefCell<Option<Rc<WebView>>>,
    recovery: Recovery,
    /// The interface has drawn its first frame.
    ready: Cell<bool>,
    /// What comes next on the way to the first drawing.
    step: Cell<&'static str>,
    /// While somebody waits for it to appear.
    wait: RefCell<Option<Wait>>,
    /// The person was told that something does not work here; once is enough.
    reported: Cell<bool>,
    /// Placement before full screen, `None` in a normal window.
    before_fullscreen: RefCell<Option<WINDOWPLACEMENT>>,
    frame: frame::Frame,
}

impl Windows {
    /// `name` is where later starts find this one.
    pub fn new(
        start: Start,
        pages: Pages,
        kept: Kept,
        name: &str,
    ) -> webview2_com::Result<Rc<Self>> {
        start.reaches("WebView2");
        let Start {
            outbox,
            started,
            wait,
        } = start;
        // SAFETY: plain calls that set up this thread.
        let instance: HINSTANCE = unsafe {
            OleInitialize(None)?;
            GetModuleHandleW(None)?.into()
        };
        for (name, procedure) in [
            (CLASS, window_procedure as WndProc),
            (DISPATCHER_CLASS, dispatcher_procedure),
        ] {
            register_class(instance, name, procedure)?;
        }
        // SAFETY: creates a window that only receives messages.
        let dispatcher = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                DISPATCHER_CLASS,
                &HSTRING::from(name),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance),
                None,
            )
        }?;
        // A start without administrator rights may hand over to a copy that has them; two
        // copies with different rights cannot share the data of WebView2.
        // SAFETY: a plain call on our window.
        let _ = unsafe { ChangeWindowMessageFilterEx(dispatcher, WM_COPYDATA, MSGFLT_ALLOW, None) };
        outbox.attach(dispatcher);
        let this = Rc::new(Self {
            instance,
            dispatcher,
            outbox,
            pages: Rc::new(pages),
            store: kept.store,
            transfers: kept.transfers,
            save_expected: Cell::new(false),
            prefs: Cell::new(None),
            rest: RefCell::default(),
            clock: Cell::new(0),
            leaving: Cell::new(false),
            must_end: Cell::new(false),
            ends_later: Cell::new(false),
            blocking: Cell::new(false),
            accepting: Cell::new(true),
            promises: Cell::new(0),
            runtime: OnceCell::new(),
            drops: OnceCell::new(),
            environment: RefCell::new(None),
            browser: Browser::new(Actions::default()),
            views: Cell::new(0),
            open: RefCell::new(BTreeMap::new()),
            last: Cell::new(0),
            started,
            first_wait: RefCell::new(wait),
            ended: Cell::new(false),
            failure: RefCell::new(None),
            failed_unseen: Cell::new(false),
        });
        let _ = WINDOWS.with(|cell| cell.set(this.clone()));
        this.start_browser()?;
        Ok(this)
    }

    pub fn attach(&self, runtime: Arc<Runtime>, drops: Drops) {
        let _ = self.runtime.set(runtime);
        let _ = self.drops.set(drops);
    }

    /// Opens a window. It appears when the interface has drawn its first frame.
    fn open(&self, opening: Opening) -> Result<Rc<Window>> {
        let id = self.last.get() + 1;
        self.last.set(id);
        let handle = create_window(self.instance, id)?;
        let place = opening.saved.placement;
        let window = Rc::new(Window {
            id: WindowId(id),
            handle,
            contents: opening::Contents::new(opening),
            view: RefCell::default(),
            recovery: Recovery::default(),
            ready: Cell::new(false),
            step: Cell::new("WebView2"),
            wait: RefCell::new(None),
            reported: Cell::new(false),
            before_fullscreen: RefCell::new(None),
            frame: frame::Frame::default(),
        });
        if !place.is_some_and(|place| window.place(place)) {
            window.scale_first_size();
        }
        window.apply_theme();
        if !window.contents.quiet.get() && !window.contents.background.get() {
            self.expect(&window);
        }
        self.open.borrow_mut().insert(id, window.clone());
        perf::mark("window:created");
        self.create_view(&window);
        Ok(window)
    }

    /// Does nothing until the environment exists; its arrival calls this again.
    fn create_view(&self, window: &Rc<Window>) {
        let environment = self.environment.borrow().clone();
        let Some(environment) = environment else {
            // After crashes there is none until somebody needs it.
            if self.browser.number.get() > 0
                && let Err(error) = self.start_browser()
            {
                self.window_failed(window.id, &error);
            }
            return;
        };
        window.reaches("its view");
        let kept = window.clone();
        let browser = self.browser.number.get();
        let created = WebView::create(&environment, window.handle, move |result| {
            let current = |windows: &Rc<Self>| windows.browser.number.get() == browser;
            let Some(windows) = windows().filter(current) else {
                return;
            };
            if let Err(error) = result.and_then(|view| windows.show_page(&kept, view)) {
                windows.window_failed(kept.id, &error);
            }
        });
        if let Err(error) = created {
            self.window_failed(window.id, &error);
        }
    }

    fn show_page(&self, window: &Rc<Window>, view: WebView) -> Result<()> {
        window.reaches("the page");
        view.resize(window.client());
        let hosts = self.runtime.get().into_iter();
        let number = self.views.get() + 1;
        self.views.set(number);
        view.load(
            &self.pages,
            window.contents.address().as_deref(),
            dark(),
            hosts.flat_map(|runtime| runtime.resource_hosts()),
            Page {
                window: window.id,
                view: number,
            },
        )?;
        window.recovery.view.set(number);
        if let Some(old) = window.view.replace(Some(Rc::new(view))) {
            old.close();
        }
        window.place_overlays();
        Ok(())
    }

    /// Hands an answer to the page that has asked. The next page counts its requests anew and
    /// would take it for one of its own.
    fn answer(&self, id: WindowId, page: u32, json: &str, starts: bool) {
        let asked = |window: &Rc<Window>| window.recovery.page.get() == page;
        if let Some(window) = self.get(id).filter(asked) {
            window.with_view(|view| view.send(json));
            // What waits for the answer to `app.start` comes right after it.
            if starts {
                self.started(&window);
            }
        }
    }

    /// Delivers one item from the worker threads.
    fn deliver(&self) {
        let Some(item) = self.outbox.next() else {
            return;
        };
        match item {
            Outgoing::Message(json) => {
                for window in self.all() {
                    window.with_view(|view| view.send(&json));
                }
            }
            Outgoing::Event(id, name, json) => {
                if let Some(window) = self.get(id) {
                    self.deliver_event(&window, name, json);
                }
            }
            Outgoing::Frame(id, bytes) => {
                if let Some(window) = self.get(id) {
                    let sent = {
                        let _span = perf::span("webview:frame");
                        let view = window.view.borrow().clone();
                        view.map_or(Ok(()), |view| view.send_frame(&bytes))
                    };
                    if let Err(error) = sent {
                        self.contents_failed(&window, &error);
                    }
                }
            }
            // Dropping a task for a closed window tells its sender.
            Outgoing::Task(id, task) => {
                if let Some(window) = self.get(id) {
                    task(window.handle.0 as NativeWindow);
                }
            }
            Outgoing::Resource(id, number, resource) => {
                if let Some(window) = self.get(id) {
                    // The page sees a picture that did not load, and draws the icon instead.
                    window.with_view(|view| drop(view.answer(number, &resource)));
                }
            }
            Outgoing::Do(task) => task(),
        }
    }

    fn all(&self) -> Vec<Rc<Window>> {
        self.open.borrow().values().cloned().collect()
    }

    fn get(&self, id: WindowId) -> Option<Rc<Window>> {
        self.open.borrow().get(&id.0).cloned()
    }

    fn of_handle(&self, handle: NativeWindow) -> Option<Rc<Window>> {
        let handle = HWND(handle as *mut c_void);
        let open = self.open.borrow();
        open.values()
            .find(|window| window.handle == handle)
            .cloned()
    }

    /// Ends the message loop with an error of the start.
    fn fail(&self, error: windows::core::Error) {
        // WebView2 answers for a window that is gone, too.
        if self.ended.get() || self.leaving.get() {
            return;
        }
        let windows = self.all();
        if !windows.is_empty() && windows.iter().all(|w| w.contents.background.get()) {
            // Nobody has asked for a window, so nobody is told. The next start tries again.
            keep_error(error.to_string());
            self.outbox.push(Outgoing::Do(Box::new(|| {
                if let Some(windows) = self::windows() {
                    windows
                        .failed_unseen
                        .set(!windows.started.load(Ordering::Relaxed));
                    windows.quit(Reason::Unneeded);
                }
            })));
            return;
        }
        self.failure.borrow_mut().get_or_insert(error);
        // SAFETY: posts a message to this thread.
        unsafe { PostQuitMessage(1) };
    }

    /// A window cannot show the interface. If it is the first one, the application could not
    /// start. Later, only this window closes, after a message.
    fn window_failed(&self, id: WindowId, error: &windows::core::Error) {
        if self.leaving.get() {
            return;
        }
        if self.get(id).is_some_and(|it| it.recovery.active.get()) {
            self.failed_again(id);
            return;
        }
        let hidden = |window: &Window| window.contents.background.get() && !window.ready.get();
        if self.get(id).is_some_and(|window| hidden(&window)) {
            let error = error.clone();
            keep_error(error.to_string());
            self.outbox.push(Outgoing::Do(Box::new(move || {
                let Some(windows) = windows() else { return };
                match windows.get(id) {
                    Some(window) if hidden(&window) => {
                        windows
                            .failed_unseen
                            .set(!windows.started.load(Ordering::Relaxed));
                        lifetime::destroy(&window);
                    }
                    // Somebody has asked for it in the meantime.
                    _ => windows.window_failed(id, &error),
                }
            })));
            return;
        }
        if !self.started.load(Ordering::Relaxed) {
            self.fail(error.clone());
            return;
        }
        let Some(window) = self.get(id) else { return };
        if window.reported.replace(true) {
            return;
        }
        let text = error.to_string();
        // From the message loop, because WebView2 must not be used in a loop within its events.
        self.outbox.push(Outgoing::Do(Box::new(move || {
            let Some(windows) = windows() else { return };
            // It may have appeared before the message loop came to this.
            if let Some(window) = windows.get(id).filter(|window| !window.ready.get()) {
                window.wait.take();
                show_error(None, Problem::Window, &text);
            }
            windows.close_failed(id);
        })));
    }

    /// Closes a window after the message about its failure, unless the interface has appeared
    /// in the meantime.
    fn close_failed(&self, id: WindowId) {
        let Some(window) = self.get(id) else { return };
        if window.ready.get() {
            window.reported.set(false);
            return;
        }
        // SAFETY: a plain call on a window of this thread.
        let _ = unsafe { DestroyWindow(window.handle) };
    }

    fn closed(&self, id: u32) {
        let window = self.open.borrow_mut().remove(&id);
        if let Some(window) = window {
            window.wait.take();
            Drops::refuse(window.handle.0 as NativeWindow);
            if let Some(view) = window.view.take() {
                view.close();
            }
            if let Some(runtime) = self.runtime.get() {
                runtime.window_closed(window.id);
            }
            self.return_tabs(&window);
        }
        self.end_when_empty();
    }

    /// Closes what is still open when the start failed. The box with the error runs a message
    /// loop too, in which a window would go on starting and appear behind the box.
    fn end(&self) {
        self.ended.set(true);
        for window in self.all() {
            // SAFETY: a plain call on a window of this thread.
            let _ = unsafe { DestroyWindow(window.handle) };
        }
    }

    /// Somebody waits for this window from now on.
    fn expect(&self, window: &Window) {
        let wait = self.first_wait.take().unwrap_or_else(|| {
            let started = self.started.clone();
            start_wait(self.outbox.clone(), started, window.id, PATIENCE)
        });
        wait.reaches(window.step.get());
        window.wait.replace(Some(wait));
    }

    /// Closes a window whose notice the person has closed, unless it has appeared before the
    /// message loop came to this.
    fn give_up(&self, id: WindowId) {
        if let Some(window) = self.get(id).filter(|window| !window.ready.get()) {
            // SAFETY: a plain call on a window of this thread.
            let _ = unsafe { DestroyWindow(window.handle) };
        }
    }

    /// For the exit code, after `run` has not reported an error.
    pub fn start_failed(&self) -> bool {
        self.failed_unseen.get()
    }

    pub fn run(&self) -> webview2_com::Result<()> {
        let mut message = MSG::default();
        // SAFETY: the usual loop; `message` outlives every call.
        unsafe {
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            self.end();
            // The modules end next. None of them may wait for this thread any more.
            self.outbox.close();
            // A start that comes now waits for this process to end instead of asking it.
            let _ = DestroyWindow(self.dispatcher);
            *self.environment.borrow_mut() = None;
            OleUninitialize();
        }
        self.failure
            .borrow_mut()
            .take()
            .map_or(Ok(()), |error| Err(error.into()))
    }
}

/// Process time at which the page of a window began to load. Call on the window thread.
pub fn page_start_ms(window: NativeWindow) -> f64 {
    let window = windows().and_then(|all| all.of_handle(window));
    let view = window.and_then(|window| window.view.borrow().clone());
    view.map_or(0.0, |view| view.page_start_ms())
}

/// Passes on what the page of a window reports.
struct Page {
    window: WindowId,
    /// See `Recovery::view`.
    view: u32,
}

impl Listener for Page {
    fn message(&self, json: String) {
        let Some(windows) = windows() else { return };
        let (Some(runtime), Some(window)) = (windows.runtime.get(), windows.get(self.window))
        else {
            return;
        };
        window.recovery.stuck.take();
        let outbox = windows.outbox.clone();
        let (id, page) = (window.id, window.recovery.page.get());
        let starts = opening::is_start(&json);
        runtime.receive(id, json, move |answer| {
            outbox.push(Outgoing::Do(Box::new(move || {
                if let Some(windows) = self::windows() {
                    windows.answer(id, page, &answer, starts);
                }
            })));
        });
    }

    fn loading(&self) {
        // A page that loads again asks again what it starts with.
        if let Some(window) = windows().and_then(|all| all.get(self.window)) {
            window.contents.started.set(false);
            window.recovery.page.set(window.recovery.page.get() + 1);
        }
    }

    fn loaded(&self) {
        let Some(windows) = windows() else { return };
        let Some(window) = windows.get(self.window) else {
            return;
        };
        window.reaches("the first drawing");
        // Only now does WebView2 have all its windows, and a page that loads again gets new ones.
        if let (Some(runtime), Some(drops)) = (windows.runtime.get(), windows.drops.get()) {
            let context = runtime.context().for_window(window.id);
            if let Err(error) = drops.accept(&context, window.handle.0 as NativeWindow) {
                keep_error(format!(
                    "Windows does not let the window accept drops: {error:?}"
                ));
            }
        }
    }

    fn failed(&self, error: windows::core::Error) {
        if let Some(windows) = windows() {
            windows.window_failed(self.window, &error);
        }
    }

    fn crashed(&self, crash: Crash, code: Option<u32>) {
        self.has_crashed(crash, code);
    }

    fn resource(&self, question: ResourceQuestion) {
        let Some(windows) = windows() else { return };
        let (Some(runtime), id) = (windows.runtime.get(), self.window) else {
            return;
        };
        let outbox = windows.outbox.clone();
        let ResourceQuestion {
            number,
            address,
            range,
        } = question;
        runtime.load(id, &address, range, move |resource| {
            outbox.push(Outgoing::Resource(id, number, resource));
        });
    }
}

/// Performs an action that the interface asked for. Call on the window thread.
pub fn act(window: NativeWindow, action: WindowAction) {
    let Some(windows) = windows() else { return };
    let Some(window) = windows.of_handle(window) else {
        return;
    };
    let handle = window.handle;
    // SAFETY: plain calls on a live window of this thread.
    unsafe {
        match action {
            WindowAction::Ready => {
                reports::reaches("the interface is shown");
                window.ready.set(true);
                if !windows.started.swap(true, Ordering::Relaxed) {
                    crate::app::confirm_start();
                }
                window.page_ready();
            }
            WindowAction::Minimize => {
                let _ = ShowWindow(handle, SW_MINIMIZE);
            }
            WindowAction::ToggleMaximize => {
                let zoomed = IsZoomed(handle).as_bool();
                let _ = ShowWindow(handle, if zoomed { SW_RESTORE } else { SW_MAXIMIZE });
            }
            WindowAction::ToggleFullscreen => window.toggle_fullscreen(),
            WindowAction::Close => {
                let _ = PostMessageW(Some(handle), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            WindowAction::BeginDrag => {
                SendMessageW(
                    handle,
                    WM_SYSCOMMAND,
                    Some(WPARAM(SC_MOVE as usize | 2)),
                    None,
                );
            }
        }
    }
}

impl Window {
    fn with_view(&self, use_view: impl FnOnce(&WebView)) {
        // The view may be replaced in the meantime.
        let view = self.view.borrow().clone();
        if let Some(view) = view {
            use_view(&view);
        }
    }

    /// What comes next on the way to the first drawing.
    fn reaches(&self, step: &'static str) {
        self.step.set(step);
        reports::reaches(step);
        if let Some(wait) = &*self.wait.borrow() {
            wait.reaches(step);
        }
    }

    /// The area of the interface. A window that will be maximised has that size before, so that
    /// its page is laid out once.
    fn client(&self) -> RECT {
        if self.will_be_maximized() {
            let area = self.frame.maximized(monitor_of(self.handle).rcWork);
            return RECT {
                right: area.right - area.left,
                bottom: area.bottom - area.top,
                ..RECT::default()
            };
        }
        let mut bounds = RECT::default();
        // SAFETY: `bounds` lives until the call returns. A failure leaves it empty.
        let _ = unsafe { GetClientRect(self.handle, &mut bounds) };
        bounds
    }

    /// The first size is for 100% scaling; Windows chose the monitor just now. The size may
    /// stay the same, and Windows asks for the frame without a title bar only when it changes
    /// or with `SWP_FRAMECHANGED`.
    fn scale_first_size(&self) {
        // SAFETY: plain calls on a live window.
        unsafe {
            let scale = |size: i32| frame::scaled(size, self.dpi());
            let work = monitor_of(self.handle).rcWork;
            let width = scale(FIRST_SIZE.0).min(work.right - work.left);
            let height = scale(FIRST_SIZE.1).min(work.bottom - work.top);
            let _ = SetWindowPos(
                self.handle,
                None,
                work.left + (work.right - work.left - width) / 2,
                work.top + (work.bottom - work.top - height) / 2,
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }

    fn apply_theme(&self) {
        let dark = dark();
        let border = colors::border(dark);
        self.with_view(|view| drop(view.set_background(dark)));
        let dark = BOOL::from(dark);
        // SAFETY: both values live until the calls return and have the expected sizes.
        unsafe {
            let _ = DwmSetWindowAttribute(
                self.handle,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                size_of::<BOOL>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.handle,
                DWMWA_BORDER_COLOR,
                (&raw const border).cast(),
                size_of::<u32>() as u32,
            );
            let _ = InvalidateRect(Some(self.handle), None, true);
        }
    }

    /// Its place is stored, but not at every step while the person drags it.
    fn moved(&self) {
        if !self.contents.moving.get() && !self.contents.background.get() {
            windows().inspect(|windows| windows.expect_save());
        }
    }
}

fn create_window(instance: HINSTANCE, id: u32) -> Result<HWND> {
    // SAFETY: the class is registered; the id fits in the pointer-sized parameter.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("GoodFiles"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            FIRST_SIZE.0,
            FIRST_SIZE.1,
            None,
            None,
            Some(instance),
            Some(id as usize as *const c_void),
        )
    }?;
    icon::apply(window);
    Ok(window)
}

fn register_class(instance: HINSTANCE, name: PCWSTR, procedure: WndProc) -> Result<()> {
    let class = WNDCLASSW {
        hInstance: instance,
        lpszClassName: name,
        lpfnWndProc: Some(procedure),
        // SAFETY: loads a cursor of Windows.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }?,
        ..Default::default()
    };
    // SAFETY: the class and its strings live until the call returns.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(windows::core::Error::from_thread());
    }
    Ok(())
}

fn monitor_of(window: HWND) -> MONITORINFO {
    // SAFETY: a plain call.
    monitor_info(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) })
}

/// Empty areas without a monitor.
fn monitor_info(monitor: HMONITOR) -> MONITORINFO {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` has its size set and lives until the call returns.
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    info
}

type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

unsafe extern "system" fn dispatcher_procedure(
    handle: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    if message == WM_OUTBOX {
        if let Some(windows) = windows() {
            windows.deliver();
        }
        return LRESULT(0);
    }
    if message == WM_TIMER && w.0 == lifetime::SAVE_TIMER {
        if let Some(windows) = windows() {
            windows.save();
        }
        return LRESULT(0);
    }
    if message == WM_COPYDATA {
        // SAFETY: the parameter of this message.
        return LRESULT(unsafe { lifetime::handed_over(l) }.into());
    }
    // SAFETY: forwards the arguments Windows passed.
    unsafe { DefWindowProcW(handle, message, w, l) }
}

unsafe extern "system" fn window_procedure(
    handle: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        // SAFETY: for this message `l` points at the creation data, which holds our number.
        unsafe {
            let created = &*(l.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(handle, GWLP_USERDATA, created.lpCreateParams as isize);
        }
    }
    // SAFETY: plain calls on the window that receives the message. `l` is used as a pointer
    // only for the messages that document it as one.
    unsafe {
        let id = GetWindowLongPtrW(handle, GWLP_USERDATA) as u32;
        let window = windows().and_then(|all| all.get(WindowId(id)));
        match message {
            WM_NCCALCSIZE if w.0 != 0 => {
                let size = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
                frame::remove_title_bar(handle, window.as_deref(), size);
                return LRESULT(0);
            }
            WM_GETMINMAXINFO => {
                let work = monitor_of(handle).rcWork;
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize =
                    placement::smallest(GetDpiForWindow(handle), work);
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let context = BeginPaint(handle, &mut paint);
                let [r, g, b] = colors::background(dark());
                let brush = CreateSolidBrush(COLORREF(u32::from_le_bytes([r, g, b, 0])));
                FillRect(context, &paint.rcPaint, brush);
                let _ = DeleteObject(brush.into());
                let _ = EndPaint(handle, &paint);
                return LRESULT(0);
            }
            WM_SIZE => {
                if let Some(window) = window {
                    let minimized = w.0 as u32 == SIZE_MINIMIZED;
                    window.with_view(|view| {
                        if !minimized {
                            view.resize(window.client());
                        }
                        view.set_visible(!minimized && !window.contents.background.get());
                    });
                    window.place_overlays();
                    window.follow_monitor();
                    window.report_state();
                    window.moved();
                }
                return LRESULT(0);
            }
            WM_MOVE | WM_MOVING => {
                if let Some(window) = window {
                    window.with_view(WebView::moved);
                    window.moved();
                    window.follow_monitor();
                }
            }
            WM_DISPLAYCHANGE => {
                if let Some(window) = window {
                    window.display_changed();
                }
            }
            WM_DPICHANGED => {
                icon::apply(handle);
                let dpi = w.0 as u32 & 0xFFFF;
                if window
                    .as_ref()
                    .is_some_and(|it| it.fullscreen_scaling_changed(dpi))
                {
                    return LRESULT(0);
                }
                let area = &*(l.0 as *const RECT);
                let _ = SetWindowPos(
                    handle,
                    None,
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                if let Some(window) = window {
                    window.place_overlays();
                }
                return LRESULT(0);
            }
            WM_ENTERSIZEMOVE | WM_EXITSIZEMOVE => {
                if let Some(window) = window {
                    window.contents.moving.set(message == WM_ENTERSIZEMOVE);
                    window.moved();
                }
            }
            WM_ACTIVATE => {
                if let (Some(window), Some(windows)) = (window, windows()) {
                    if w.0 as u32 & 0xFFFF != WA_INACTIVE {
                        windows.used(&window);
                    }
                    window.report_state();
                }
            }
            WM_CLOSE => {
                if let (Some(window), Some(windows)) = (window, windows()) {
                    windows.close(&window);
                    return LRESULT(0);
                }
            }
            WM_QUERYENDSESSION => {
                let may_end = windows().is_none_or(|windows| windows.may_end(handle, l));
                return LRESULT(may_end.into());
            }
            WM_ENDSESSION => {
                windows().inspect(|windows| windows.session_ends(handle, w, l));
                return LRESULT(0);
            }
            WM_SETFOCUS => {
                if let Some(window) = window {
                    window.with_view(WebView::focus);
                }
                return LRESULT(0);
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                if let Some(window) = window {
                    window.apply_theme();
                    if w.0 as u32 == SPI_SETWORKAREA.0 {
                        window.look_for_hidden_bars();
                    }
                    window.report_environment();
                }
            }
            WM_DESTROY => {
                if let Some(windows) = windows() {
                    windows.closed(id);
                }
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(handle, message, w, l)
    }
}

/// What the interface cannot report itself.
#[derive(Clone, Copy)]
pub enum Problem {
    Start,
    /// One window did not open; the others go on.
    Window,
    /// A window no longer receives folder contents.
    Contents,
}

/// Whether `error.log` has an error of this run. Locked while something else is written to it.
fn failed() -> MutexGuard<'static, bool> {
    static FAILED: Mutex<bool> = Mutex::new(false);
    FAILED.lock().unwrap_or_else(|e| e.into_inner())
}

fn log_wait(step: &'static str) {
    let failed = failed();
    if !*failed {
        write_error_log(&format!(
            "Opening a window takes long; it waits for {step}."
        ));
    }
}

/// Keeps an error that nobody is told about, without waiting for the disk.
fn keep_error(text: String) {
    std::thread::spawn(move || {
        let mut failed = failed();
        *failed = true;
        write_error_log(&text);
    });
}

fn write_error_log(text: &str) {
    let data = gf_runtime::data_folder();
    let _ = std::fs::create_dir_all(&data);
    let _ = std::fs::write(data.join("error.log"), text);
}

/// Shows an error in a box of Windows and keeps it in `error.log`.
pub fn show_error(owner: Option<HWND>, problem: Problem, error: &str) {
    // An error stays; what a window waits for does not replace it.
    *failed() = true;
    write_error_log(error);
    let missing = webview::runtime_version().is_none();
    let text = match (problem, missing, chinese()) {
        (Problem::Start, true, true) => {
            "未安装 Microsoft Edge WebView2 运行时，无法显示界面。\n请从 Microsoft 网站安装后，重新启动 GoodFiles。"
        }
        (Problem::Start, true, false) => {
            "Microsoft Edge WebView2 Runtime isn’t installed, so the window can’t be shown.\nInstall it from the Microsoft website, then start GoodFiles again."
        }
        (Problem::Start, false, true) => {
            "GoodFiles 无法启动。\n请重新启动应用；如果问题仍然存在，请重新安装。"
        }
        (Problem::Start, false, false) => {
            "GoodFiles can’t start.\nStart it again. If the problem continues, reinstall it."
        }
        (Problem::Window, _, true) => {
            "无法打开新窗口。\n请重试；如果问题仍然存在，请重新启动 GoodFiles。"
        }
        (Problem::Window, _, false) => {
            "The new window can’t be opened.\nTry again. If the problem continues, restart GoodFiles."
        }
        (Problem::Contents, _, true) => {
            "无法在此窗口中显示文件夹内容。\n请关闭此窗口，然后重新打开文件夹。"
        }
        (Problem::Contents, _, false) => {
            "Folder contents can’t be shown in this window.\nClose the window, then open the folder again."
        }
    };
    show_box(owner, &format!("{text}\n\n{error}"));
}

/// Returns when the person has closed the box.
fn show_box(owner: Option<HWND>, text: &str) {
    // When no window could be created, the start is still awaited; its notice would cover the
    // box and say that the application is starting.
    if let Some(windows) = windows() {
        windows.first_wait.take();
    }
    // SAFETY: the texts live until the call returns.
    unsafe {
        MessageBoxW(
            owner,
            &HSTRING::from(text),
            w!("GoodFiles"),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Location;
    use gf_contracts::app::{
        EnvironmentChanged, OpenRequested, TabReceived, WindowStart, WindowStateChanged,
    };
    use gf_runtime::{Builder, Module};
    use serde_json::Value;
    use std::path::PathBuf;
    use std::time::Instant;
    use windows::Win32::Foundation::{E_FAIL, POINT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::System::Threading::GetCurrentThreadId;

    /// The windows of this thread, with `window` as the only one.
    pub(super) fn windows_with(window: &Rc<Window>, started: bool) -> Rc<Windows> {
        let windows = without_pages("goodfiles-unused.json");
        windows
            .open
            .borrow_mut()
            .insert(window.id.0, window.clone());
        windows.last.set(window.id.0);
        windows.started.store(started, Ordering::Relaxed);
        windows.prefs.set(Some(Prefs {
            background: false,
            ..Prefs::default()
        }));
        windows
    }

    pub(super) fn exists(window: &Window) -> bool {
        // SAFETY: a plain call.
        unsafe { IsWindow(Some(window.handle)) }.as_bool()
    }

    /// The first start of WebView2 takes longer than the limit on a busy computer.
    #[test]
    fn a_window_that_is_slow_to_appear_has_not_failed() {
        // SAFETY: `run` takes this back.
        unsafe { OleInitialize(None) }.unwrap();
        let window = Rc::new(window());
        let windows = windows_with(&window, false);
        let (wait, _reports) = notice::tests::wait(Duration::ZERO);
        let notice = notice::tests::notice(&wait);
        window.wait.replace(Some(wait));
        // SAFETY: plain calls on a window of this thread.
        let visible = || unsafe { IsWindowVisible(window.handle) }.as_bool();
        assert!(!visible());
        act(window.handle.0 as NativeWindow, WindowAction::Ready);
        assert!(visible());
        notice::tests::gone(notice);
        act(window.handle.0 as NativeWindow, WindowAction::Close);
        assert!(windows.run().is_ok());
        assert!(!exists(&window));
    }

    #[test]
    fn a_window_that_should_appear_is_awaited_until_it_does_or_closes() {
        let test = TestWindows::new("awaited", Prefs::default());
        let window = test.loading(Opening::default());
        assert!(window.wait.borrow().is_some());
        test.ready(&window);
        assert!(window.wait.borrow().is_none());

        let window = test.loading(Opening::default());
        // SAFETY: a plain call on a window of this thread.
        unsafe { DestroyWindow(window.handle) }.unwrap();
        assert!(window.wait.borrow().is_none());

        // Nobody has asked for this one now.
        let window = test.loading(Opening {
            quiet: true,
            ..Opening::default()
        });
        assert!(window.wait.borrow().is_none());
    }

    #[test]
    fn closing_the_notice_closes_only_the_window_that_is_late() {
        let test = TestWindows::new("late", Prefs::default());
        let other = test.open(None);
        let late = test.loading(Opening::default());
        let windows = &test.windows;
        let started = windows.started.clone();
        let wait = start_wait(windows.outbox.clone(), started, late.id, Duration::ZERO);
        let notice = notice::tests::notice(&wait);
        late.wait.replace(Some(wait));
        // SAFETY: a plain call.
        unsafe { PostMessageW(Some(notice), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        test.settle_until(|| !exists(&late));
        // It may have appeared before the message loop came to this.
        windows.give_up(other.id);
        assert!(exists(&other));
    }

    /// The box with the error runs a message loop, in which a window that is still there would
    /// go on starting and appear behind it. A message to quit that is left would close the box.
    #[test]
    fn a_start_that_failed_leaves_no_window_and_no_message_to_quit() {
        // SAFETY: `run` takes this back.
        unsafe { OleInitialize(None) }.unwrap();
        let window = Rc::new(window());
        let windows = windows_with(&window, false);
        windows.window_failed(window.id, &E_FAIL.into());
        assert!(windows.run().is_err());
        // WebView2 may only now say that it could not use the window.
        windows.window_failed(window.id, &E_FAIL.into());
        assert!(!exists(&window));

        let mut message = MSG::default();
        // SAFETY: plain calls on this thread; `message` outlives them.
        unsafe {
            PostMessageW(None, WM_APP, WPARAM(0), LPARAM(0)).unwrap();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                assert_ne!(message.message, WM_QUIT);
            }
        }
    }

    /// Without WebView2 the start fails before there is a window that could end the wait.
    #[test]
    fn the_box_with_an_error_ends_the_wait_for_the_start() {
        let window = Rc::new(window());
        let windows = windows_with(&window, false);
        let (wait, _reports) = notice::tests::wait(Duration::ZERO);
        let notice = notice::tests::notice(&wait);
        windows.first_wait.replace(Some(wait));
        // SAFETY: a plain call.
        let thread = unsafe { GetCurrentThreadId() };
        let notice = notice.0 as usize;
        let person = std::thread::spawn(move || {
            let shown = notice::tests::until(|| message_box(thread));
            let gone = || notice::tests::gone(HWND(notice as *mut c_void));
            let result = std::panic::catch_unwind(gone);
            // Always, because the other thread waits for this.
            // SAFETY: a plain call.
            unsafe { PostMessageW(Some(shown), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
            assert!(result.is_ok(), "the notice stays");
        });
        show_box(None, "a test");
        person.join().unwrap();
    }

    /// The visible box of a thread.
    fn message_box(thread: u32) -> Option<HWND> {
        unsafe extern "system" fn find(window: HWND, found: LPARAM) -> BOOL {
            let mut name = [0; 16];
            // SAFETY: plain calls; `found` points at a value that outlives the enumeration.
            unsafe {
                let length = GetClassNameW(window, &mut name) as usize;
                let is_box = String::from_utf16_lossy(&name[..length]) == "#32770"
                    && IsWindowVisible(window).as_bool();
                if is_box {
                    *(found.0 as *mut HWND) = window;
                }
                BOOL::from(!is_box)
            }
        }
        let mut found = HWND::default();
        // SAFETY: `found` outlives the call.
        let _ = unsafe { EnumThreadWindows(thread, Some(find), LPARAM(&raw mut found as isize)) };
        (!found.is_invalid()).then_some(found)
    }

    /// Runs a test in a process that ends in good order before the test does. Answers its output
    /// and `error.log`.
    fn run_as_application(test: &str, mark: &str) -> (String, std::io::Result<String>) {
        let id = std::process::id();
        let data = std::env::temp_dir().join(format!("{}-{id}", mark.to_lowercase()));
        let ended = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test])
            .env(mark, "1")
            .env("GOODFILES_DATA", &data)
            .output()
            .unwrap();
        let log = std::fs::read_to_string(data.join("error.log"));
        let _ = std::fs::remove_dir_all(&data);
        let output = String::from_utf8_lossy(&ended.stdout).into_owned();
        assert!(ended.status.success(), "{output}");
        // The test runner itself did not come to its end.
        assert!(!output.contains("test result"), "{output}");
        (output, log)
    }

    /// Runs the test itself as the application that is closed while it starts.
    #[test]
    fn closing_the_notice_of_the_start_ends_the_application_at_once() {
        const STARTING: &str = "GOODFILES_TEST_STARTING";
        if std::env::var_os(STARTING).is_some() {
            // Nearly all of the patience has passed. Meant as a start that never ends.
            let started = Arc::new(AtomicBool::new(false));
            let patience = patience_left(3_990.0);
            let wait = start_wait(Arc::default(), started, FIRST_WINDOW, patience);
            let start = Instant::now();
            let notice = notice::tests::notice(&wait);
            assert!(start.elapsed() < PATIENCE);
            // SAFETY: a plain call.
            unsafe { PostMessageW(Some(notice), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
            std::thread::sleep(Duration::from_secs(30));
            panic!("the application goes on");
        }
        let test = "window::tests::closing_the_notice_of_the_start_ends_the_application_at_once";
        let (output, log) = run_as_application(test, STARTING);
        assert!(log.unwrap().contains("it waits for WebView2"), "{output}");
    }

    /// As above, with another copy that holds the name and does not answer.
    #[test]
    fn a_copy_that_does_not_answer_is_not_waited_for_in_silence() {
        const BLOCKED: &str = "GOODFILES_TEST_BLOCKED";
        if std::env::var_os(BLOCKED).is_some() {
            let _other = crate::instance::tests::held();
            let start = Instant::now();
            std::thread::spawn(|| {
                let own = std::process::id();
                let notice = notice::tests::until(|| {
                    let mut process = 0;
                    // SAFETY: plain calls; `process` outlives them.
                    unsafe {
                        let notice = FindWindowW(w!("GoodFiles.Notice"), None).ok()?;
                        GetWindowThreadProcessId(notice, Some(&mut process));
                        (process == own && IsWindowVisible(notice).as_bool())
                            .then_some(notice.0 as usize)
                    }
                });
                // SAFETY: a plain call.
                unsafe {
                    let notice = HWND(notice as *mut c_void);
                    PostMessageW(Some(notice), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
                }
            });
            let _ = crate::app::run(crate::args::Args::default());
            panic!("nobody closed the notice in {:?}", start.elapsed());
        }
        let test = "window::tests::a_copy_that_does_not_answer_is_not_waited_for_in_silence";
        let (output, log) = run_as_application(test, BLOCKED);
        assert!(
            log.unwrap().contains("a copy that already runs"),
            "{output}"
        );
    }

    fn instance() -> HINSTANCE {
        /// The tests run side by side, and the class belongs to the process.
        static CLASS_EXISTS: std::sync::Once = std::sync::Once::new();
        // SAFETY: a plain call.
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.unwrap().into();
        CLASS_EXISTS.call_once(|| register_class(instance, CLASS, window_procedure).unwrap());
        instance
    }

    /// The windows of this thread, whose pages never load.
    fn without_pages(file: &str) -> Rc<Windows> {
        let windows = Rc::new(Windows {
            instance: instance(),
            dispatcher: HWND::default(),
            outbox: Arc::default(),
            pages: Rc::new(Pages::Folder(Default::default())),
            store: Store::new(std::env::temp_dir().join(file), &Default::default()),
            transfers: Transfers::default(),
            save_expected: Cell::new(false),
            prefs: Cell::new(None),
            rest: RefCell::default(),
            clock: Cell::new(0),
            leaving: Cell::new(false),
            must_end: Cell::new(false),
            ends_later: Cell::new(false),
            blocking: Cell::new(false),
            accepting: Cell::new(true),
            promises: Cell::new(0),
            runtime: OnceCell::new(),
            drops: OnceCell::new(),
            environment: RefCell::new(None),
            browser: Browser::new(recovery::tests::actions()),
            views: Cell::new(0),
            open: RefCell::default(),
            last: Cell::new(0),
            started: Arc::new(AtomicBool::new(true)),
            first_wait: RefCell::new(None),
            ended: Cell::new(false),
            failure: RefCell::new(None),
            failed_unseen: Cell::new(false),
        });
        assert!(WINDOWS.with(|cell| cell.set(windows.clone())).is_ok());
        windows
    }

    pub(super) fn visible(window: &Window) -> bool {
        // SAFETY: a plain call.
        unsafe { IsWindowVisible(window.handle) }.as_bool()
    }

    pub(super) fn native(window: &Window) -> NativeWindow {
        window.handle.0 as NativeWindow
    }

    pub(super) fn folder(path: &str) -> Location {
        Location {
            path: Some(path.into()),
            select: Vec::new(),
        }
    }

    /// Notes the events that windows get.
    #[derive(Default, Clone)]
    struct Heard(Arc<Mutex<Vec<String>>>);

    impl Module for Heard {
        fn name(&self) -> &'static str {
            "heard"
        }

        fn register(self: Arc<Self>, builder: &mut Builder) {
            let note = |heard: &Arc<Self>, text: String| heard.0.lock().unwrap().push(text);
            let heard = self.clone();
            builder.on::<OpenRequested>(move |_, open| {
                note(&heard, format!("open {}", open.path));
            });
            let heard = self.clone();
            builder.on::<TabReceived>(move |_, it| {
                let at = it.at.map(|at| (at.x, at.y));
                note(&heard, format!("tab {} {at:?}", it.tab));
            });
            let heard = self.clone();
            builder.on::<WindowStateChanged>(move |_, _| note(&heard, "state".into()));
            builder.on::<EnvironmentChanged>(move |_, _| note(&self, "environment".into()));
        }
    }

    /// The windows of this thread, whose pages never load, with a file of their own.
    pub(super) struct TestWindows {
        pub(super) windows: Rc<Windows>,
        pub(super) file: PathBuf,
        heard: Heard,
    }

    impl Drop for TestWindows {
        fn drop(&mut self) {
            self.windows.store.finish(Duration::from_secs(5));
            let _ = std::fs::remove_file(&self.file);
        }
    }

    impl TestWindows {
        /// The settings are already read.
        pub(super) fn new(test: &str, prefs: Prefs) -> Self {
            let name = format!("goodfiles-{test}-{}.json", std::process::id());
            let windows = without_pages(&name);
            windows.prefs.set(Some(prefs));
            let heard = Heard::default();
            let runtime = Builder::new().module(heard.clone());
            windows.attach(
                Arc::new(runtime.build(windows.outbox.clone())),
                gf_shell::Shell::default().drops(),
            );
            Self {
                windows,
                file: std::env::temp_dir().join(name),
                heard,
            }
        }

        pub(super) fn open(&self, session: Option<Value>) -> Rc<Window> {
            let window = self.loading(Opening {
                saved: SavedWindow {
                    placement: None,
                    session,
                },
                ..Opening::default()
            });
            self.ready(&window);
            self.windows.used(&window);
            window
        }

        pub(super) fn loading(&self, opening: Opening) -> Rc<Window> {
            self.windows.open(opening).unwrap()
        }

        /// As after the first drawing of the page.
        pub(super) fn ready(&self, window: &Window) {
            act(native(window), WindowAction::Ready);
        }

        pub(super) fn hide(&self, window: &Window) {
            // SAFETY: a plain call.
            let _ = unsafe { ShowWindow(window.handle, SW_HIDE) };
        }

        /// The page asks for `app.start`; `started` has to follow.
        pub(super) fn ask_start(&self, window: &Window) -> WindowStart {
            let context = self.windows.runtime.get().unwrap().context();
            let context = context.for_window(window.id);
            let asking = std::thread::spawn(move || answer_start(&context));
            self.settle_until(|| asking.is_finished());
            asking.join().unwrap().unwrap()
        }

        pub(super) fn start(&self, window: &Window) {
            self.ask_start(window);
            self.windows.started(window);
        }

        /// Runs what waits for the window thread.
        pub(super) fn settle(&self) {
            let until = Instant::now() + Duration::from_millis(100);
            while Instant::now() < until {
                self.windows.deliver();
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        pub(super) fn settle_until(&self, done: impl Fn() -> bool) {
            let limit = Instant::now() + Duration::from_secs(10);
            while !done() {
                assert!(Instant::now() < limit, "nothing happened");
                self.windows.deliver();
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        pub(super) fn heard(&self) -> Vec<String> {
            self.heard.0.lock().unwrap().clone()
        }

        pub(super) fn stored(&self) -> Vec<SavedWindow> {
            self.windows.store.finish(Duration::from_secs(5));
            crate::state::load(&self.file).saved.windows
        }

        /// Whether the message loop has been told to end.
        pub(super) fn ends(&self) -> bool {
            let mut message = MSG::default();
            // SAFETY: plain calls; `message` outlives them.
            unsafe {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    if message.message == WM_QUIT {
                        return true;
                    }
                    DispatchMessageW(&message);
                }
            }
            false
        }
    }

    /// A window without a page.
    pub(super) fn window() -> Window {
        Window {
            id: WindowId(1),
            handle: create_window(instance(), 1).unwrap(),
            contents: opening::Contents::default(),
            view: RefCell::default(),
            recovery: Recovery::default(),
            ready: Cell::new(false),
            step: Cell::new("WebView2"),
            wait: RefCell::new(None),
            reported: Cell::new(false),
            before_fullscreen: RefCell::new(None),
            frame: frame::Frame::default(),
        }
    }

    #[test]
    fn a_window_accepts_drops_from_when_its_page_has_loaded_until_it_closes() {
        // SAFETY: the end of the thread takes this back.
        unsafe { OleInitialize(None) }.unwrap();
        let test = TestWindows::new("drops", Prefs::default());
        let window = test.open(None);
        // SAFETY: a plain call.
        let accepts =
            || !unsafe { GetPropW(window.handle, w!("OleDropTargetInterface")) }.is_invalid();
        assert!(!accepts());
        for _ in 0..2 {
            let page = Page {
                window: window.id,
                view: 0,
            };
            page.loaded();
            assert!(accepts());
        }
        test.windows.close(&window);
        assert!(!exists(&window));
    }

    #[test]
    fn a_window_that_appears_while_its_failure_is_reported_stays() {
        let window = Rc::new(window());
        window.reported.set(true);
        let windows = windows_with(&window, true);

        window.ready.set(true);
        windows.close_failed(window.id);
        assert!(exists(&window));
        // A later problem is reported again.
        assert!(!window.reported.get());

        window.ready.set(false);
        windows.close_failed(window.id);
        assert!(!exists(&window));
    }

    #[test]
    fn a_new_window_has_no_title_bar_even_when_its_first_size_stays() {
        let window = window();
        // SAFETY: plain calls on a window of this thread.
        unsafe {
            // The second time nothing about the size changes, as on a monitor at 100% scaling.
            for _ in 0..2 {
                window.scale_first_size();
            }
            let mut outer = RECT::default();
            GetWindowRect(window.handle, &mut outer).unwrap();
            let mut client = POINT::default();
            assert!(ClientToScreen(window.handle, &mut client).as_bool());
            assert_eq!(client.y, outer.top);
            assert!(icon::tests::shown(window.handle, ICON_BIG) >= 32);
            icon::tests::follow_scaling(window.handle);
            DestroyWindow(window.handle).unwrap();
        }
    }
}
