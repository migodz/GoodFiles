//! A small window that says that the application is still opening. It is drawn by Windows,
//! because the interface is what has not appeared yet.

use super::{monitor_of, windows};
use crate::{colors, environment};
use gf_runtime::WindowId;
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    COLOR_WINDOW, COLOR_WINDOWTEXT, CreateFontIndirectW, CreateSolidBrush, DT_CALCRECT,
    DT_NOPREFIX, DeleteObject, DrawTextW, FillRect, GetDC, GetSysColor, HBRUSH, HDC, HFONT,
    ReleaseDC, SelectObject, SetBkColor, SetTextColor,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SystemParametersInfoForDpi,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

const CLASS: PCWSTR = w!("GoodFiles.Notice");
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_POPUP.0 | WS_CAPTION.0 | WS_SYSMENU.0);
/// Space around the text, at 100% scaling.
const SPACE: i32 = 28;

pub struct Notice {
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

/// `starting` when no window has appeared yet; closing the notice then ends the application.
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
    /// Appears on the monitor of the window that is awaited. Closing it gives that one up.
    pub fn new(instance: HINSTANCE, awaited: HWND, id: WindowId, starting: bool) -> Result<Self> {
        let info = environment::info();
        let text = text(info.locale.starts_with("zh"), starting);
        // SAFETY: plain calls; everything they point at lives until they return.
        unsafe {
            // Fails when an earlier notice has registered it.
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: CLASS,
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            });
            let dpi = GetDpiForWindow(awaited);
            let space = SPACE * dpi as i32 / 96;
            let font = message_font(dpi)?;
            let size = measure(text, font);
            let mut outer = RECT {
                right: size.cx + 2 * space,
                bottom: size.cy + 2 * space,
                ..Default::default()
            };
            AdjustWindowRectExForDpi(&mut outer, STYLE, false, WS_EX_DLGMODALFRAME, dpi)?;
            let (width, height) = (outer.right - outer.left, outer.bottom - outer.top);
            let work = monitor_of(awaited).rcWork;
            let handle = CreateWindowExW(
                // It belongs to the window that is awaited, so tools take that one for the main
                // window. Without an icon as long as the application has none.
                WS_EX_APPWINDOW | WS_EX_DLGMODALFRAME,
                CLASS,
                w!("GoodFiles"),
                STYLE,
                work.left + (work.right - work.left - width) / 2,
                work.top + (work.bottom - work.top - height) / 2,
                width,
                height,
                Some(awaited),
                None,
                Some(instance),
                Some(id.0 as usize as *const c_void),
            )?;
            let dark = environment::prefers_dark();
            let notice = Self {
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

    #[cfg(test)]
    pub fn handle(&self) -> HWND {
        self.handle
    }

    /// Call when the notice is kept by its window, which is asked for the colours.
    pub fn appear(&self) {
        // SAFETY: a plain call on our own window.
        let _ = unsafe { ShowWindow(self.handle, SW_SHOW) };
    }
}

impl Drop for Notice {
    fn drop(&mut self) {
        // SAFETY: our own window and objects, which nothing uses after this.
        unsafe {
            let _ = DestroyWindow(self.handle);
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
    // Windows. `l` is used as a pointer only for the message that documents it as one.
    unsafe {
        let id = WindowId(GetWindowLongPtrW(handle, GWLP_USERDATA) as u32);
        let colors = || {
            let window = windows().and_then(|all| all.get(id));
            window.and_then(|window| Some(window.notice.borrow().as_ref()?.colors))
        };
        match message {
            WM_CREATE => {
                let id = (*(l.0 as *const CREATESTRUCTW)).lpCreateParams;
                SetWindowLongPtrW(handle, GWLP_USERDATA, id as isize);
            }
            WM_ERASEBKGND => {
                let mut area = RECT::default();
                let _ = GetClientRect(handle, &mut area);
                if let Some(colors) = colors() {
                    FillRect(HDC(w.0 as *mut c_void), &area, colors.brush);
                    return LRESULT(1);
                }
            }
            WM_CTLCOLORSTATIC => {
                if let Some(colors) = colors() {
                    let context = HDC(w.0 as *mut c_void);
                    SetTextColor(context, colors.text);
                    SetBkColor(context, colors.background);
                    return LRESULT(colors.brush.0 as isize);
                }
            }
            WM_CLOSE => {
                if let Some(windows) = windows() {
                    windows.give_up(id);
                }
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(handle, message, w, l)
    }
}
