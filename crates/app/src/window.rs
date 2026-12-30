//! Windows of the application and their message loop. Everything here runs on one thread,
//! which does no file work: requests go to the command pool and answers come back through
//! the outbox.

use crate::outbox::{Outbox, Outgoing, WM_OUTBOX};
use crate::webview::{self, Environment, Pages, WebView};
use crate::{colors, environment};
use gf_contracts::app::{EnvironmentChanged, WindowAction, WindowStateChanged};
use gf_runtime::{NativeWindow, Pool, Runtime, WindowId, perf};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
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

thread_local! {
    static WINDOWS: OnceCell<Rc<Windows>> = const { OnceCell::new() };
}

fn windows() -> Option<Rc<Windows>> {
    WINDOWS.with(|cell| cell.get().cloned())
}

pub struct Windows {
    instance: HINSTANCE,
    outbox: Arc<Outbox>,
    pages: Rc<Pages>,
    pool: Pool,
    runtime: OnceCell<Arc<Runtime>>,
    environment: RefCell<Option<Environment>>,
    open: RefCell<HashMap<u32, Rc<Window>>>,
    last: Cell<u32>,
    failure: RefCell<Option<windows::core::Error>>,
}

struct Window {
    id: WindowId,
    handle: HWND,
    folder: Option<PathBuf>,
    view: OnceCell<WebView>,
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
                return Err(windows::core::Error::from_thread().into());
            }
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
            pool: Pool::new(),
            runtime: OnceCell::new(),
            environment: RefCell::new(None),
            open: RefCell::new(HashMap::new()),
            last: Cell::new(0),
            failure: RefCell::new(None),
        });
        let _ = WINDOWS.with(|cell| cell.set(this.clone()));
        webview::start_environment(|result| {
            let Some(windows) = windows() else { return };
            match result {
                Ok(environment) => {
                    *windows.environment.borrow_mut() = Some(environment);
                    let open: Vec<_> = windows.open.borrow().values().cloned().collect();
                    for window in open {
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
        // SAFETY: the class is registered; the id fits in the pointer-sized parameter.
        let handle = unsafe {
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
                Some(self.instance),
                Some(id as usize as *const c_void),
            )
        }?;
        let window = Rc::new(Window {
            id: WindowId(id),
            handle,
            folder: folder.map(Path::to_owned),
            view: OnceCell::new(),
            before_fullscreen: RefCell::new(None),
        });
        window.scale_first_size();
        window.apply_theme();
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
        let kept = window.clone();
        let created = WebView::create(&environment, window.handle, move |result| {
            let Some(windows) = windows() else { return };
            if let Err(error) = result.and_then(|view| windows.show_page(&kept, view)) {
                windows.fail(error);
            }
        });
        if let Err(error) = created {
            self.fail(error);
        }
    }

    fn show_page(&self, window: &Rc<Window>, view: WebView) -> Result<()> {
        let id = window.id;
        view.resize(window.client());
        view.load(
            &self.pages,
            window.folder.as_deref(),
            environment::prefers_dark(),
            move |message| {
                if let Some(windows) = windows() {
                    windows.answer(id, message);
                }
            },
            |error| {
                if let Some(windows) = windows() {
                    windows.fail(error);
                }
            },
        )?;
        let _ = window.view.set(view);
        Ok(())
    }

    /// Runs a request on the command pool; the answer returns through the outbox.
    fn answer(&self, window: WindowId, message: String) {
        let Some(runtime) = self.runtime.get().cloned() else {
            return;
        };
        let outbox = self.outbox.clone();
        self.pool.run(move || {
            if let Some(answer) = runtime.handle(window, &message) {
                outbox.push(Outgoing::Message(Some(window), answer));
            }
        });
    }

    fn deliver(&self) {
        for item in self.outbox.take() {
            match item {
                Outgoing::Message(Some(id), json) => {
                    if let Some(window) = self.get(id) {
                        window.with_view(|view| view.send(&json));
                    }
                }
                Outgoing::Message(None, json) => {
                    for window in self.open.borrow().values() {
                        window.with_view(|view| view.send(&json));
                    }
                }
                Outgoing::Frame(id, bytes) => {
                    if let Some(window) = self.get(id) {
                        window.with_view(|view| {
                            let _span = perf::span("webview:frame");
                            if let Err(error) = view.send_frame(&bytes) {
                                self.fail(error);
                            }
                        });
                    }
                }
                // Dropping a task for a closed window tells its sender.
                Outgoing::Task(id, task) => {
                    if let Some(window) = self.get(id) {
                        task(window.handle.0 as NativeWindow);
                    }
                }
                Outgoing::Do(task) => task(),
            }
        }
    }

    fn get(&self, id: WindowId) -> Option<Rc<Window>> {
        self.open.borrow().get(&id.0).cloned()
    }

    /// Ends the message loop with an error.
    fn fail(&self, error: windows::core::Error) {
        self.failure.borrow_mut().get_or_insert(error);
        // SAFETY: posts a message to this thread.
        unsafe { PostQuitMessage(1) };
    }

    fn closed(&self, id: u32) {
        let window = self.open.borrow_mut().remove(&id);
        if let Some(window) = window {
            window.with_view(WebView::close);
            if let Some(runtime) = self.runtime.get() {
                runtime.window_closed(window.id);
            }
        }
        if self.open.borrow().is_empty() {
            // SAFETY: posts a message to this thread.
            unsafe { PostQuitMessage(0) };
        }
    }

    pub fn run(&self) -> webview2_com::Result<()> {
        let mut message = MSG::default();
        // SAFETY: the usual loop; `message` outlives every call.
        unsafe {
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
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
        windows.fail(error);
    }
}

/// Performs an action that the interface asked for. Call on the window thread.
pub fn act(window: NativeWindow, action: WindowAction) {
    let handle = HWND(window as *mut c_void);
    let Some(windows) = windows() else { return };
    let Some(window) = windows
        .open
        .borrow()
        .values()
        .find(|window| window.handle == handle)
        .cloned()
    else {
        return;
    };
    // SAFETY: plain calls on a live window of this thread.
    unsafe {
        match action {
            WindowAction::Ready => {
                let _ = ShowWindow(handle, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(handle);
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

    fn client(&self) -> RECT {
        let mut bounds = RECT::default();
        // SAFETY: `bounds` lives until the call returns. A failure leaves it empty.
        let _ = unsafe { GetClientRect(self.handle, &mut bounds) };
        bounds
    }

    /// The first size is for 100% scaling; Windows chose the monitor just now.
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
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    fn apply_theme(&self) {
        let dark = BOOL::from(environment::prefers_dark());
        // No line around the window: its shadow is enough.
        let no_border = 0xFFFF_FFFEu32;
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
                (&raw const no_border).cast(),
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

/// Last resort when the interface cannot be shown. Also keeps the error in `error.log`.
pub fn show_fatal_error(error: &webview2_com::Error) {
    let data = gf_runtime::data_folder();
    let _ = std::fs::create_dir_all(&data);
    let _ = std::fs::write(data.join("error.log"), error.to_string());
    let chinese = environment::info().locale.starts_with("zh");
    let missing = webview::runtime_version().is_none();
    let text = match (chinese, missing) {
        (true, true) => {
            "未安装 Microsoft Edge WebView2 运行时，无法显示界面。\n请从 Microsoft 网站安装后，重新启动 GoodFiles。".to_owned()
        }
        (true, false) => format!("GoodFiles 无法启动。\n请重新启动应用；如果问题仍然存在，请重新安装。\n\n{error}"),
        (false, true) => {
            "Microsoft Edge WebView2 Runtime isn’t installed, so the window can’t be shown.\nInstall it from the Microsoft website, then start GoodFiles again.".to_owned()
        }
        (false, false) => format!("GoodFiles can’t start.\nStart it again. If the problem continues, reinstall it.\n\n{error}"),
    };
    // SAFETY: the texts live until the call returns.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("GoodFiles"),
            MB_OK | MB_ICONERROR,
        );
    }
}
