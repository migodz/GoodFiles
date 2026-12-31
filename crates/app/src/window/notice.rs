//! Says that the application is still opening when that takes long. Windows draws the notice,
//! because the interface is what has not appeared yet. It has a thread of its own: the first
//! start of WebView2 keeps the window thread busy for seconds.

use super::{icon, monitor_of};
use crate::{colors, environment};
use gf_runtime::perf;
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    COLOR_WINDOW, COLOR_WINDOWTEXT, CreateFontIndirectW, CreateSolidBrush, DT_CALCRECT,
    DT_NOPREFIX, DeleteObject, DrawTextW, FillRect, GetDC, GetSysColor, HBRUSH, HDC, HFONT,
    RDW_ALLCHILDREN, RDW_UPDATENOW, RedrawWindow, ReleaseDC, SelectObject, SetBkColor,
    SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SystemParametersInfoForDpi,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("GoodFiles.Notice");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0);
/// Space around the text, at 100% scaling.
const SPACE: i32 = 28;

/// Something in the wait has changed.
const WM_CHANGED: u32 = WM_APP;

/// What a wait does while it lasts. Both run on its own thread.
pub struct Reactions {
    /// Gets each step that is waited for, once the notice is there.
    pub log: Box<dyn Fn(&'static str) + Send>,
    /// The person closed the notice.
    pub give_up: Box<dyn FnOnce() + Send>,
}

/// The time until a window appears. Drop it when that has happened or will not happen.
pub struct Wait(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    over: bool,
    step: &'static str,
    /// Handle of the notice when there is one.
    notice: Option<usize>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state();
        change(&mut state);
        self.changed.notify_all();
        if let Some(notice) = state.notice {
            let notice = HWND(notice as *mut c_void);
            // SAFETY: a plain call. It fails when the notice has just closed.
            let _ = unsafe { PostMessageW(Some(notice), WM_CHANGED, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Wait {
    /// The notice appears after `patience`. `starting` when no window has appeared yet; closing
    /// the notice then ends the application.
    pub fn start(patience: Duration, starting: bool, reactions: Reactions) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                over: false,
                step: "WebView2",
                notice: None,
            }),
            changed: Condvar::new(),
        });
        let kept = shared.clone();
        std::thread::spawn(move || {
            let state = kept
                .changed
                .wait_timeout_while(kept.state(), patience, |state| !state.over);
            let over = state.unwrap_or_else(|e| e.into_inner()).0.over;
            if !over {
                notify(&kept, starting, reactions);
            }
        });
        Self(shared)
    }

    /// What comes next on the way to the first drawing.
    pub fn reaches(&self, step: &'static str) {
        self.0.change(|state| state.step = step);
    }

    /// The window appears now. The notice stays until the wait is dropped, so that the window
    /// takes the foreground over from it, but closing it no longer gives up.
    pub fn settle(&self) {
        self.0.state().over = true;
    }

    #[cfg(test)]
    pub fn notice(&self) -> Option<HWND> {
        let notice = self.0.state().notice?;
        Some(HWND(notice as *mut c_void))
    }
}

impl Drop for Wait {
    fn drop(&mut self) {
        self.0.change(|state| state.over = true);
    }
}

/// Shows the notice until the wait is over or the person closes it.
fn notify(wait: &Arc<Shared>, starting: bool, reactions: Reactions) {
    // Without a notice the window still appears when it is ready.
    let Ok(notice) = Notice::new(starting) else {
        let step = wait.state().step;
        (reactions.log)(step);
        return;
    };
    let shown = Shown {
        wait: wait.clone(),
        colors: notice.colors,
        log: reactions.log,
        logged: Cell::new(""),
        given_up: Cell::new(false),
    };
    let mut message = MSG::default();
    // SAFETY: the window uses `shown` only while it is handled here, within its life; the drop
    // of `notice` takes the pointer away. The rest is the usual message loop.
    unsafe {
        SetWindowLongPtrW(notice.handle, GWLP_USERDATA, (&raw const shown) as isize);
        {
            let mut state = wait.state();
            if state.over {
                return;
            }
            state.notice = Some(notice.handle.0 as usize);
        }
        let _ = ShowWindow(notice.handle, SW_SHOW);
        // Drawn before the log is written: that can take long on a busy disk.
        let _ = RedrawWindow(
            Some(notice.handle),
            None,
            None,
            RDW_UPDATENOW | RDW_ALLCHILDREN,
        );
        perf::mark("notice:shown");
        // What has changed until now sent no message, because there was no notice yet.
        SendMessageW(notice.handle, WM_CHANGED, None, None);
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    wait.state().notice = None;
    drop(notice);
    if shown.given_up.get() {
        (reactions.give_up)();
    }
}

/// What the window procedure needs.
struct Shown {
    wait: Arc<Shared>,
    colors: Colors,
    log: Box<dyn Fn(&'static str) + Send>,
    logged: Cell<&'static str>,
    given_up: Cell<bool>,
}

struct Notice {
    /// Invisible. Tools do not take a window that has an owner for the main one.
    owner: HWND,
    handle: HWND,
    font: HFONT,
    colors: Colors,
}

/// Chosen when the notice appears, so that it stays in one piece when the theme changes.
#[derive(Clone, Copy)]
struct Colors {
    background: COLORREF,
    text: COLORREF,
    brush: HBRUSH,
}

impl Colors {
    fn now(dark: bool, high_contrast: bool) -> Self {
        let (background, text) = if high_contrast {
            // SAFETY: plain calls.
            let color = |index| COLORREF(unsafe { GetSysColor(index) });
            (color(COLOR_WINDOW), color(COLOR_WINDOWTEXT))
        } else {
            let color = |[r, g, b]: [u8; 3]| COLORREF(u32::from_le_bytes([r, g, b, 0]));
            (color(colors::background(dark)), color(colors::text(dark)))
        };
        Self {
            background,
            text,
            // SAFETY: a plain call; the notice deletes it.
            brush: unsafe { CreateSolidBrush(background) },
        }
    }
}

fn text(chinese: bool, starting: bool) -> &'static str {
    match (chinese, starting) {
        (true, true) => {
            "GoodFiles 正在启动，所需时间较长。\n启动完成后，此窗口将自动关闭。如需取消启动，请关闭此窗口。"
        }
        (true, false) => {
            "正在打开新窗口，所需时间较长。\n打开完成后，此窗口将自动关闭。如需取消，请关闭此窗口。"
        }
        (false, true) => {
            "GoodFiles is still starting. This can take a while.\nThis window closes when GoodFiles is ready. To cancel, close it now."
        }
        (false, false) => {
            "The new window is still opening. This can take a while.\nThis message closes when the window is ready. To cancel, close it now."
        }
    }
}

impl Notice {
    /// Not visible yet; on the monitor where the pointer is.
    fn new(starting: bool) -> Result<Self> {
        let info = environment::info();
        let text = text(info.locale.starts_with("zh"), starting);
        // SAFETY: plain calls; everything they point at lives until they return.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            // Fails when an earlier notice has registered it.
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: CLASS,
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            });
            let mut pointer = POINT::default();
            let _ = GetCursorPos(&mut pointer);
            let owner = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WS_POPUP,
                pointer.x,
                pointer.y,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )?;
            let dpi = GetDpiForWindow(owner);
            let space = SPACE * dpi as i32 / 96;
            let font = message_font(dpi)?;
            let size = measure(text, font);
            let mut outer = RECT {
                right: size.cx + 2 * space,
                bottom: size.cy + 2 * space,
                ..Default::default()
            };
            AdjustWindowRectExForDpi(&mut outer, STYLE, false, WS_EX_APPWINDOW, dpi)?;
            let (width, height) = (outer.right - outer.left, outer.bottom - outer.top);
            let work = monitor_of(owner).rcWork;
            let handle = CreateWindowExW(
                WS_EX_APPWINDOW,
                CLASS,
                w!("GoodFiles"),
                STYLE,
                work.left + (work.right - work.left - width) / 2,
                work.top + (work.bottom - work.top - height) / 2,
                width,
                height,
                Some(owner),
                None,
                Some(instance),
                None,
            )?;
            icon::apply(handle);
            let dark = environment::prefers_dark();
            let notice = Self {
                owner,
                handle,
                font,
                colors: Colors::now(dark, info.accessibility.high_contrast),
            };
            let title = BOOL::from(dark);
            let _ = DwmSetWindowAttribute(
                handle,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const title).cast(),
                size_of::<BOOL>() as u32,
            );
            // A control of Windows, so that screen readers find the text.
            let label = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE,
                space,
                space,
                size.cx,
                size.cy,
                Some(handle),
                None,
                Some(instance),
                None,
            )?;
            SendMessageW(
                label,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(0)),
            );
            Ok(notice)
        }
    }
}

impl Drop for Notice {
    fn drop(&mut self) {
        // SAFETY: our own window and objects, which nothing uses after this.
        unsafe {
            SetWindowLongPtrW(self.handle, GWLP_USERDATA, 0);
            // The notice goes with its owner.
            let _ = DestroyWindow(self.owner);
            let _ = DeleteObject(self.font.into());
            let _ = DeleteObject(self.colors.brush.into());
        }
    }
}

/// The font of messages in Windows. It follows the text size of the person.
fn message_font(dpi: u32) -> Result<HFONT> {
    let size = size_of::<NONCLIENTMETRICSW>() as u32;
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: the structure has its size set and lives until the calls return.
    unsafe {
        let target = Some((&raw mut metrics).cast());
        SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, size, target, 0, dpi)?;
        Ok(CreateFontIndirectW(&metrics.lfMessageFont))
    }
}

fn measure(text: &str, font: HFONT) -> SIZE {
    let mut text: Vec<u16> = text.encode_utf16().collect();
    let mut area = RECT::default();
    // SAFETY: plain calls; the context is released with its first font selected again.
    unsafe {
        let context = GetDC(None);
        let before = SelectObject(context, font.into());
        DrawTextW(context, &mut text, &mut area, DT_CALCRECT | DT_NOPREFIX);
        SelectObject(context, before);
        ReleaseDC(None, context);
    }
    SIZE {
        // The control needs a little more than the text, or it breaks the longest line.
        cx: area.right + area.bottom / 4,
        cy: area.bottom,
    }
}

unsafe extern "system" fn procedure(handle: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: plain calls on the window that receives the message, with the arguments of
    // Windows. `notify` stores a pointer to what outlives the window; it is null before that.
    unsafe {
        let shown = (GetWindowLongPtrW(handle, GWLP_USERDATA) as *const Shown).as_ref();
        let Some(shown) = shown else {
            return DefWindowProcW(handle, message, w, l);
        };
        match message {
            WM_ERASEBKGND => {
                let mut area = RECT::default();
                let _ = GetClientRect(handle, &mut area);
                FillRect(HDC(w.0 as *mut c_void), &area, shown.colors.brush);
                return LRESULT(1);
            }
            WM_CTLCOLORSTATIC => {
                let context = HDC(w.0 as *mut c_void);
                SetTextColor(context, shown.colors.text);
                SetBkColor(context, shown.colors.background);
                return LRESULT(shown.colors.brush.0 as isize);
            }
            WM_CHANGED => {
                let (over, step) = {
                    let state = shown.wait.state();
                    (state.over, state.step)
                };
                if over {
                    let _ = DestroyWindow(handle);
                } else if shown.logged.replace(step) != step {
                    (shown.log)(step);
                }
                return LRESULT(0);
            }
            WM_CLOSE => {
                // The window may have appeared at this moment.
                let over = std::mem::replace(&mut shown.wait.state().over, true);
                shown.given_up.set(!over);
                let _ = DestroyWindow(handle);
                return LRESULT(0);
            }
            WM_DPICHANGED => icon::apply(handle),
            WM_DESTROY => PostQuitMessage(0),
            _ => {}
        }
        DefWindowProcW(handle, message, w, l)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::mpsc::RecvTimeoutError::Disconnected;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Instant;

    const LONG: Duration = Duration::from_secs(10);

    /// Tells what the wait reports; closing the notice is reported as well.
    pub fn wait(patience: Duration) -> (Wait, Receiver<&'static str>) {
        let (log, reports) = channel();
        let given_up = log.clone();
        let reactions = Reactions {
            log: Box::new(move |step| log.send(step).unwrap_or_default()),
            give_up: Box::new(move || given_up.send("given up").unwrap_or_default()),
        };
        (Wait::start(patience, false, reactions), reports)
    }

    pub fn notice(wait: &Wait) -> HWND {
        until(|| wait.notice())
    }

    pub fn until<T>(mut value: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(value) = value() {
                return value;
            }
            assert!(start.elapsed() < LONG, "nothing happened");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn gone(notice: HWND) {
        // SAFETY: a plain call.
        until(|| (!unsafe { IsWindow(Some(notice)) }.as_bool()).then_some(()));
    }

    #[test]
    fn a_quick_window_needs_no_notice() {
        let (wait, reports) = wait(LONG);
        wait.reaches("the page");
        drop(wait);
        // The thread ends without a report.
        assert_eq!(reports.recv_timeout(LONG), Err(Disconnected));
    }

    #[test]
    fn the_notice_appears_while_the_window_thread_is_busy_and_names_each_step() {
        let (wait, reports) = wait(Duration::from_millis(20));
        // This thread handles no messages, like one that waits for WebView2.
        assert_eq!(reports.recv_timeout(LONG), Ok("WebView2"));
        let shown = notice(&wait);
        // SAFETY: a plain call.
        until(|| unsafe { IsWindowVisible(shown) }.as_bool().then_some(()));
        assert!(icon::tests::shown(shown, ICON_SMALL) >= 16);
        icon::tests::follow_scaling(shown);
        wait.reaches("the page");
        assert_eq!(reports.recv_timeout(LONG), Ok("the page"));
        drop(wait);
        gone(shown);
        // Ending is not giving up.
        assert_eq!(reports.recv_timeout(LONG), Err(Disconnected));
    }

    #[test]
    fn closing_the_notice_of_a_window_that_appears_does_not_give_up() {
        let (wait, reports) = wait(Duration::ZERO);
        let shown = notice(&wait);
        // From now on only a message can close the notice.
        assert_eq!(reports.recv_timeout(LONG), Ok("WebView2"));
        wait.settle();
        // SAFETY: a plain call.
        unsafe { PostMessageW(Some(shown), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        gone(shown);
        assert!(reports.iter().all(|report| report != "given up"));
    }

    #[test]
    fn a_step_that_is_reached_while_the_notice_is_created_is_reported() {
        for _ in 0..20 {
            let (wait, reports) = wait(Duration::ZERO);
            wait.reaches("the page");
            until(|| (reports.recv_timeout(LONG) == Ok("the page")).then_some(()));
        }
    }

    #[test]
    fn closing_the_notice_gives_up() {
        let (wait, reports) = wait(Duration::ZERO);
        let shown = notice(&wait);
        // SAFETY: a plain call.
        unsafe { PostMessageW(Some(shown), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
        let reports: Vec<_> = reports.iter().collect();
        assert_eq!(reports, ["WebView2", "given up"]);
        gone(shown);
    }
}
