//! Windows of the application and their message loop. Everything here runs on one thread,
//! which does no file work: requests go to the command pool and answers come back through
//! the outbox.

mod notice;

use notice::Notice;

use crate::outbox::{Outbox, Outgoing, WM_OUTBOX};
use crate::webview::{self, Environment, Listener, Pages, ResourceQuestion, WebView};
use crate::{colors, environment};
use gf_contracts::app::{EnvironmentChanged, WindowAction, WindowStateChanged};
use gf_runtime::{NativeWindow, Runtime, WindowId, perf};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetMonitorInfoW,
    InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, GetSystemMetricsForDpi,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("GoodFiles.Window");
const DISPATCHER_CLASS: PCWSTR = w!("GoodFiles.Dispatcher");

/// Smallest and first window size, at 100% scaling. The interface is designed from 720 × 480.
const MIN_SIZE: (i32, i32) = (720, 480);
const FIRST_SIZE: (i32, i32) = (1440, 900);

/// After this time without a window, a notice says that it is still being opened. Being slow is
/// no failure: the first start of WebView2 takes far longer than any later one, and how long
/// depends on the computer. A start fails when Windows or WebView2 says so, or ends when the
/// person closes the notice.
const READY_LIMIT_MS: u32 = 4000;
const READY_TIMER: usize = 1;

thread_local! {
    static WINDOWS: OnceCell<Rc<Windows>> = const { OnceCell::new() };
}

fn windows() -> Option<Rc<Windows>> {
    // Windows still sends messages while a thread that owns windows ends.
    WINDOWS.try_with(|cell| cell.get().cloned()).ok().flatten()
}

pub struct Windows {
    instance: HINSTANCE,
    outbox: Arc<Outbox>,
    pages: Rc<Pages>,
    runtime: OnceCell<Arc<Runtime>>,
    environment: RefCell<Option<Environment>>,
    open: RefCell<HashMap<u32, Rc<Window>>>,
    last: Cell<u32>,
    /// A window has appeared, so an error is no longer one of the start.
    started: Cell<bool>,
    /// The message loop is over; only the box with an error may follow.
    ended: Cell<bool>,
    failure: RefCell<Option<windows::core::Error>>,
}

struct Window {
    id: WindowId,
    handle: HWND,
    folder: Option<PathBuf>,
    view: OnceCell<WebView>,
    /// The interface has drawn its first frame.
    ready: Cell<bool>,
    /// What the first drawing waits for, for the log.
    step: Cell<&'static str>,
    /// Shown while the window takes long to appear.
    notice: RefCell<Option<Notice>>,
    /// The person was told that something does not work here; once is enough.
    reported: Cell<bool>,
    /// Placement before full screen, `None` in a normal window.
    before_fullscreen: RefCell<Option<WINDOWPLACEMENT>>,
}

impl Windows {
    pub fn new(outbox: Arc<Outbox>, pages: Pages) -> webview2_com::Result<Rc<Self>> {
        // SAFETY: plain calls that set up this thread and the process, in the required order.
        let instance: HINSTANCE = unsafe {
            // Fails only when a manifest already set it.
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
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
                None,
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
        outbox.attach(dispatcher);
        let this = Rc::new(Self {
            instance,
            outbox,
            pages: Rc::new(pages),
            runtime: OnceCell::new(),
            environment: RefCell::new(None),
            open: RefCell::new(HashMap::new()),
            last: Cell::new(0),
            started: Cell::new(false),
            ended: Cell::new(false),
            failure: RefCell::new(None),
        });
        let _ = WINDOWS.with(|cell| cell.set(this.clone()));
        webview::start_environment(|result| {
            let Some(windows) = windows() else { return };
            match result {
                Ok(environment) => {
                    *windows.environment.borrow_mut() = Some(environment);
                    for window in windows.all() {
                        windows.create_view(&window);
                    }
                }
                Err(error) => windows.fail(error),
            }
        })?;
        Ok(this)
    }

    pub fn attach(&self, runtime: Arc<Runtime>) {
        let _ = self.runtime.set(runtime);
    }

    /// Opens a window. It appears when the interface has drawn its first frame.
    pub fn open(&self, folder: Option<&Path>) -> Result<()> {
        let id = self.last.get() + 1;
        self.last.set(id);
        let handle = create_window(self.instance, id)?;
        let window = Rc::new(Window {
            id: WindowId(id),
            handle,
            folder: folder.map(Path::to_owned),
            view: OnceCell::new(),
            ready: Cell::new(false),
            step: Cell::new("WebView2"),
            notice: RefCell::new(None),
            reported: Cell::new(false),
            before_fullscreen: RefCell::new(None),
        });
        window.scale_first_size();
        window.apply_theme();
        window.expect_ready();
        self.open.borrow_mut().insert(id, window.clone());
        perf::mark("window:created");
        self.create_view(&window);
        Ok(())
    }

    /// Does nothing until the environment exists; its arrival calls this again.
    fn create_view(&self, window: &Rc<Window>) {
        let Some(environment) = self.environment.borrow().clone() else {
            return;
        };
        window.waits_for("its view");
        let kept = window.clone();
        let created = WebView::create(&environment, window.handle, move |result| {
            let Some(windows) = windows() else { return };
            if let Err(error) = result.and_then(|view| windows.show_page(&kept, view)) {
                windows.window_failed(kept.id, &error);
            }
        });
        if let Err(error) = created {
            self.window_failed(window.id, &error);
        }
    }

    fn show_page(&self, window: &Rc<Window>, view: WebView) -> Result<()> {
        window.waits_for("the page");
        view.resize(window.client());
        let hosts = self.runtime.get().into_iter();
        view.load(
            &self.pages,
            window.folder.as_deref(),
            environment::prefers_dark(),
            hosts.flat_map(|runtime| runtime.resource_hosts()),
            Page(window.id),
        )?;
        let _ = window.view.set(view);
        Ok(())
    }

    /// Delivers one item from the worker threads.
    fn deliver(&self) {
        let Some(item) = self.outbox.next() else {
            return;
        };
        match item {
            Outgoing::Message(Some(id), json) => {
                if let Some(window) = self.get(id) {
                    window.with_view(|view| view.send(&json));
                }
            }
            Outgoing::Message(None, json) => {
                for window in self.all() {
                    window.with_view(|view| view.send(&json));
                }
            }
            Outgoing::Frame(id, bytes) => {
                if let Some(window) = self.get(id) {
                    let sent = {
                        let _span = perf::span("webview:frame");
                        window
                            .view
                            .get()
                            .map_or(Ok(()), |view| view.send_frame(&bytes))
                    };
                    if let Err(error) = sent
                        && !window.reported.replace(true)
                    {
                        show_error(Some(window.handle), Problem::Contents, &error.to_string());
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
        if self.ended.get() {
            return;
        }
        self.failure.borrow_mut().get_or_insert(error);
        // SAFETY: posts a message to this thread.
        unsafe { PostQuitMessage(1) };
    }

    /// A window cannot show the interface. If it is the first one, the application could not
    /// start. Later, only this window closes, after a message.
    fn window_failed(&self, id: WindowId, error: &windows::core::Error) {
        if !self.started.get() {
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
                window.notice.take();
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
            window.notice.take();
            window.with_view(WebView::close);
            if let Some(runtime) = self.runtime.get() {
                runtime.window_closed(window.id);
            }
        }
        if self.open.borrow().is_empty() && !self.ended.get() {
            // SAFETY: posts a message to this thread.
            unsafe { PostQuitMessage(0) };
        }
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

    /// The window has not appeared after `READY_LIMIT_MS`.
    fn is_slow(&self, window: &Window) {
        if window.ready.get() || window.reported.get() || window.notice.borrow().is_some() {
            return;
        }
        window.log_step();
        let starting = !self.started.get();
        // Without a notice the window still appears when it is ready.
        if let Ok(notice) = Notice::new(self.instance, window.handle, window.id, starting) {
            window.notice.replace(Some(notice));
            window.notice.borrow().as_ref().inspect(|it| it.appear());
        }
    }

    /// The person closes the notice instead of waiting for the window.
    fn give_up(&self, id: WindowId) {
        let Some(window) = self.get(id) else { return };
        window.notice.take();
        if !self.started.get() {
            // Closing the window could wait for WebView2, which may not answer. Nothing has been
            // shown or changed, so nothing is lost.
            std::process::exit(0);
        }
        // SAFETY: a plain call on a window of this thread.
        let _ = unsafe { DestroyWindow(window.handle) };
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
            *self.environment.borrow_mut() = None;
            OleUninitialize();
        }
        self.failure
            .borrow_mut()
            .take()
            .map_or(Ok(()), |error| Err(error.into()))
    }
}

/// Opens one more window. Call on the window thread.
pub fn open_another(folder: Option<&str>) {
    if let Some(windows) = windows()
        && let Err(error) = windows.open(folder.map(Path::new))
    {
        show_error(None, Problem::Window, &error.to_string());
    }
}

/// Process time at which the page of a window began to load. Call on the window thread.
pub fn page_start_ms(window: NativeWindow) -> f64 {
    let window = windows().and_then(|all| all.of_handle(window));
    let view = window.as_ref().and_then(|window| window.view.get());
    view.map_or(0.0, WebView::page_start_ms)
}

/// Passes on what the page of a window reports.
struct Page(WindowId);

impl Listener for Page {
    fn message(&self, json: String) {
        let Some(windows) = windows() else { return };
        let (Some(runtime), id) = (windows.runtime.get(), self.0) else {
            return;
        };
        let outbox = windows.outbox.clone();
        runtime.receive(id, json, move |answer| {
            outbox.push(Outgoing::Message(Some(id), answer));
        });
    }

    fn loaded(&self) {
        if let Some(window) = windows().and_then(|all| all.get(self.0)) {
            window.waits_for("the first drawing");
        }
    }

    fn failed(&self, error: windows::core::Error) {
        if let Some(windows) = windows() {
            windows.window_failed(self.0, &error);
        }
    }

    fn resource(&self, question: ResourceQuestion) {
        let Some(windows) = windows() else { return };
        let (Some(runtime), id) = (windows.runtime.get(), self.0) else {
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
                window.ready.set(true);
                let _ = KillTimer(Some(handle), READY_TIMER);
                windows.started.set(true);
                let _ = ShowWindow(handle, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(handle);
                window.notice.take();
                window.with_view(WebView::focus);
                perf::mark("window:shown");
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
        if let Some(view) = self.view.get() {
            use_view(view);
        }
    }

    /// What comes next on the way to the first drawing. The log says so when that takes long.
    fn waits_for(&self, step: &'static str) {
        self.step.set(step);
        if self.notice.borrow().is_some() {
            self.log_step();
        }
    }

    fn log_step(&self) {
        let step = self.step.get();
        std::thread::spawn(move || {
            log_wait(&format!(
                "Opening a window takes long; it waits for {step}."
            ));
        });
    }

    /// Starts the time after which a notice asks for patience.
    fn expect_ready(&self) {
        if self.ready.get() {
            return;
        }
        // SAFETY: a timer of a live window.
        unsafe { SetTimer(Some(self.handle), READY_TIMER, READY_LIMIT_MS, None) };
    }

    fn client(&self) -> RECT {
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
            let scale = |size: i32| size * GetDpiForWindow(self.handle) as i32 / 96;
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
        let dark = BOOL::from(environment::prefers_dark());
        let border = colors::border(dark.as_bool());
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

    fn toggle_fullscreen(&self) {
        let before = self.before_fullscreen.borrow_mut().take();
        // SAFETY: plain calls on a live window; the structures live until the calls return.
        unsafe {
            let style = GetWindowLongPtrW(self.handle, GWL_STYLE);
            let frame = WS_OVERLAPPEDWINDOW.0 as isize;
            if let Some(before) = before {
                SetWindowLongPtrW(self.handle, GWL_STYLE, style | frame);
                let _ = SetWindowPlacement(self.handle, &before);
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED;
                let _ = SetWindowPos(self.handle, None, 0, 0, 0, 0, flags);
            } else {
                let mut placement = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    ..Default::default()
                };
                if GetWindowPlacement(self.handle, &mut placement).is_err() {
                    return;
                }
                *self.before_fullscreen.borrow_mut() = Some(placement);
                let area = monitor_of(self.handle).rcMonitor;
                SetWindowLongPtrW(self.handle, GWL_STYLE, style & !frame);
                let _ = SetWindowPos(
                    self.handle,
                    Some(HWND_TOP),
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    SWP_FRAMECHANGED,
                );
            }
        }
    }

    fn report_state(&self) {
        let Some(runtime) = windows().and_then(|w| w.runtime.get().cloned()) else {
            return;
        };
        // SAFETY: plain calls on a live window.
        let (maximized, focused) = unsafe {
            (
                IsZoomed(self.handle).as_bool(),
                GetForegroundWindow() == self.handle,
            )
        };
        let state = WindowStateChanged {
            maximized,
            focused,
            fullscreen: self.before_fullscreen.borrow().is_some(),
        };
        runtime.context().for_window(self.id).emit_to_window(state);
    }
}

fn create_window(instance: HINSTANCE, id: u32) -> Result<HWND> {
    // SAFETY: the class is registered; the id fits in the pointer-sized parameter.
    unsafe {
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
    }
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
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` has its size set and lives until the call returns.
    let _ = unsafe {
        GetMonitorInfoW(
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
    };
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
                remove_title_bar(handle, &mut *(l.0 as *mut NCCALCSIZE_PARAMS));
                return LRESULT(0);
            }
            WM_GETMINMAXINFO => {
                let dpi = GetDpiForWindow(handle) as i32;
                (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT {
                    x: MIN_SIZE.0 * dpi / 96,
                    y: MIN_SIZE.1 * dpi / 96,
                };
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let context = BeginPaint(handle, &mut paint);
                let [r, g, b] = colors::background(environment::prefers_dark());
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
                        view.set_visible(!minimized);
                    });
                    window.report_state();
                }
                return LRESULT(0);
            }
            WM_MOVE | WM_MOVING => {
                if let Some(window) = window {
                    window.with_view(WebView::moved);
                }
            }
            WM_DPICHANGED => {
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
                return LRESULT(0);
            }
            WM_ACTIVATE => {
                if let Some(window) = window {
                    window.report_state();
                }
            }
            WM_SETFOCUS => {
                if let Some(window) = window {
                    window.with_view(WebView::focus);
                }
                return LRESULT(0);
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                if let (Some(window), Some(windows)) = (window, windows()) {
                    window.apply_theme();
                    if let Some(runtime) = windows.runtime.get() {
                        let context = runtime.context().for_window(window.id);
                        context.emit_to_window(EnvironmentChanged {
                            info: environment::info(),
                        });
                    }
                }
            }
            WM_TIMER if w.0 == READY_TIMER => {
                let _ = KillTimer(Some(handle), READY_TIMER);
                if let (Some(window), Some(windows)) = (window, windows()) {
                    windows.is_slow(&window);
                }
                return LRESULT(0);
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

/// Gives the title bar's space to the interface. The invisible borders at the sides stay, so
/// that Windows keeps the shadow, the rounded corners and resizing.
///
/// # Safety
/// `handle` must be a live window, and `size` the data of its `WM_NCCALCSIZE` message.
unsafe fn remove_title_bar(handle: HWND, size: &mut NCCALCSIZE_PARAMS) {
    // SAFETY: plain calls on a live window.
    unsafe {
        let style = GetWindowLongPtrW(handle, GWL_STYLE) as u32;
        if style & WS_THICKFRAME.0 == 0 {
            return;
        }
        let dpi = GetDpiForWindow(handle);
        let edge = |metric| {
            GetSystemMetricsForDpi(metric, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
        };
        let area = &mut size.rgrc[0];
        area.left += edge(SM_CXSIZEFRAME);
        area.right -= edge(SM_CXSIZEFRAME);
        area.bottom -= edge(SM_CYSIZEFRAME);
        if IsZoomed(handle).as_bool() {
            // A maximised window reaches past the monitor by the width of its frame.
            area.top += edge(SM_CYSIZEFRAME);
        }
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

/// Whether `error.log` has an error of this run. Locked while a wait is written to it.
fn failed() -> MutexGuard<'static, bool> {
    static FAILED: Mutex<bool> = Mutex::new(false);
    FAILED.lock().unwrap_or_else(|e| e.into_inner())
}

fn log_wait(text: &str) {
    let failed = failed();
    if !*failed {
        write_error_log(text);
    }
}

/// Tests must not write to the data of the person.
fn log_folder() -> PathBuf {
    if cfg!(test) {
        std::env::temp_dir().join(format!("goodfiles-test-{}", std::process::id()))
    } else {
        gf_runtime::data_folder()
    }
}

fn write_error_log(text: &str) {
    let data = log_folder();
    let _ = std::fs::create_dir_all(&data);
    let _ = std::fs::write(data.join("error.log"), text);
}

/// Shows an error in a box of Windows and keeps it in `error.log`.
pub fn show_error(owner: Option<HWND>, problem: Problem, error: &str) {
    // An error stays; what a window waits for does not replace it.
    *failed() = true;
    write_error_log(error);
    let chinese = environment::info().locale.starts_with("zh");
    let missing = webview::runtime_version().is_none();
    let text = match (problem, missing, chinese) {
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
    // SAFETY: the texts live until the call returns.
    unsafe {
        MessageBoxW(
            owner,
            &HSTRING::from(format!("{text}\n\n{error}")),
            w!("GoodFiles"),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::E_FAIL;
    use windows::Win32::Graphics::Gdi::ClientToScreen;

    /// The windows of this thread, with `window` as the only one.
    fn windows_with(window: &Rc<Window>, started: bool) -> Rc<Windows> {
        let windows = Rc::new(Windows {
            instance: instance(),
            outbox: Arc::default(),
            pages: Rc::new(Pages::Folder(PathBuf::new())),
            runtime: OnceCell::new(),
            environment: RefCell::new(None),
            open: RefCell::new(HashMap::from([(window.id.0, window.clone())])),
            last: Cell::new(1),
            started: Cell::new(started),
            ended: Cell::new(false),
            failure: RefCell::new(None),
        });
        assert!(WINDOWS.with(|cell| cell.set(windows.clone())).is_ok());
        windows
    }

    fn exists(window: &Window) -> bool {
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
        // SAFETY: plain calls on a window of this thread.
        unsafe {
            SendMessageW(window.handle, WM_TIMER, Some(WPARAM(READY_TIMER)), None);
            assert!(!IsWindowVisible(window.handle).as_bool());
            assert!(window.notice.borrow().is_some());
            act(window.handle.0 as NativeWindow, WindowAction::Ready);
            assert!(IsWindowVisible(window.handle).as_bool());
            assert!(window.notice.borrow().is_none());
        }
        act(window.handle.0 as NativeWindow, WindowAction::Close);
        assert!(windows.run().is_ok());
        assert!(!exists(&window));
    }

    #[test]
    fn every_new_window_is_awaited() {
        let first = Rc::new(window());
        let windows = windows_with(&first, true);
        windows.open(None).unwrap();
        let window = windows.get(WindowId(2)).unwrap();
        // SAFETY: a plain call on a window of this thread. It fails without a timer.
        unsafe { KillTimer(Some(window.handle), READY_TIMER) }.unwrap();
    }

    #[test]
    fn the_log_says_what_a_slow_window_waits_for() {
        let window = Rc::new(window());
        let windows = windows_with(&window, true);
        windows.is_slow(&window);
        window.waits_for("the step of this test");
        let file = log_folder().join("error.log");
        let read = || std::fs::read_to_string(&file).unwrap_or_default();
        let start = std::time::Instant::now();
        while !read().contains("the step of this test") {
            assert!(start.elapsed().as_secs() < 5, "{}", read());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_window_that_has_failed_gets_no_notice() {
        let window = Rc::new(window());
        let windows = windows_with(&window, true);
        window.reported.set(true);
        windows.is_slow(&window);
        assert!(window.notice.borrow().is_none());
    }

    #[test]
    fn closing_the_notice_gives_up_its_window() {
        let window = Rc::new(window());
        let windows = windows_with(&window, true);
        windows.is_slow(&window);
        let notice = window.notice.borrow().as_ref().unwrap().handle();
        // SAFETY: plain calls on a window of this thread.
        unsafe {
            SendMessageW(notice, WM_CLOSE, None, None);
            assert!(!IsWindow(Some(notice)).as_bool());
        }
        assert!(!exists(&window));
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

    fn instance() -> HINSTANCE {
        /// The tests run side by side, and the class belongs to the process.
        static CLASS_EXISTS: std::sync::Once = std::sync::Once::new();
        // SAFETY: a plain call.
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.unwrap().into();
        CLASS_EXISTS.call_once(|| register_class(instance, CLASS, window_procedure).unwrap());
        instance
    }

    /// A window without a page.
    fn window() -> Window {
        Window {
            id: WindowId(1),
            handle: create_window(instance(), 1).unwrap(),
            folder: None,
            view: OnceCell::new(),
            ready: Cell::new(false),
            step: Cell::new("WebView2"),
            notice: RefCell::new(None),
            reported: Cell::new(false),
            before_fullscreen: RefCell::new(None),
        }
    }

    #[test]
    fn a_window_that_is_ready_awaits_nothing() {
        let window = window();
        // SAFETY: plain calls on a window of this thread. Ending a timer fails without one.
        unsafe {
            window.expect_ready();
            KillTimer(Some(window.handle), READY_TIMER).unwrap();
            window.ready.set(true);
            window.expect_ready();
            assert!(KillTimer(Some(window.handle), READY_TIMER).is_err());
            DestroyWindow(window.handle).unwrap();
        }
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
            DestroyWindow(window.handle).unwrap();
        }
    }
}
