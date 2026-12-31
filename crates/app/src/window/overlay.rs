//! Invisible windows over the page. Windows shows its layouts and resizes from an edge only
//! where a window answers for that place, and the page covers everything with one of its own.
//! They never paint, so the page shows through.

use super::frame::{self, Side};
use super::{Window, windows};
use gf_contracts::app::MaximizeButtonState;
use gf_runtime::NativeWindow;
use std::rc::Rc;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{PtInRect, ScreenToClient};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
    TRACKMOUSEEVENT_FLAGS, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    MaximizeButton,
    TopEdge,
}

/// Creates a hidden overlay. It ends with its parent.
pub fn create(instance: HINSTANCE, parent: HWND, kind: Kind) -> Result<HWND> {
    let (name, procedure): (PCWSTR, WNDPROC) = match kind {
        Kind::MaximizeButton => (w!("GoodFiles.MaximizeButton"), Some(button_procedure)),
        Kind::TopEdge => (w!("GoodFiles.TopEdge"), Some(edge_procedure)),
    };
    // SAFETY: plain calls; the class and its strings live until they return.
    unsafe {
        // Fails when an earlier window has registered it.
        RegisterClassW(&WNDCLASSW {
            hInstance: instance,
            lpszClassName: name,
            lpfnWndProc: procedure,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            name,
            None,
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(instance),
            None,
        )
    }
}

/// Shows an overlay above the page and above the overlays placed before it, or hides it.
pub fn place(overlay: HWND, area: Option<RECT>) {
    // SAFETY: plain calls on a window of this thread.
    unsafe {
        let Some(area) = area else {
            if GetCapture() == overlay {
                let _ = ReleaseCapture();
            }
            let _ = ShowWindow(overlay, SW_HIDE);
            return;
        };
        let _ = SetWindowPos(
            overlay,
            Some(HWND_TOP),
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

/// The window of the application below an overlay.
fn owner(overlay: HWND) -> Option<Rc<Window>> {
    // SAFETY: a plain call.
    let parent = unsafe { GetParent(overlay) }.ok()?;
    windows()?.of_handle(parent.0 as NativeWindow)
}

fn point(l: LPARAM) -> POINT {
    POINT {
        x: i32::from(l.0 as i16),
        y: i32::from((l.0 >> 16) as i16),
    }
}

fn holds(overlay: HWND, point: POINT) -> bool {
    let mut area = RECT::default();
    // SAFETY: `area` lives until the call returns. A failure leaves it empty.
    unsafe {
        let _ = GetClientRect(overlay, &mut area);
        PtInRect(&area, point).as_bool()
    }
}

fn report(overlay: HWND, hovered: bool, pressed: bool) {
    if let Some(window) = owner(overlay) {
        window.button_changed(MaximizeButtonState { hovered, pressed });
    }
}

/// Asks for a message when the pointer leaves the button.
fn track(overlay: HWND) {
    let mut request = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TRACKMOUSEEVENT_FLAGS(TME_LEAVE.0 | TME_NONCLIENT.0),
        hwndTrack: overlay,
        dwHoverTime: 0,
    };
    // SAFETY: the structure has its size set and lives until the call returns.
    let _ = unsafe { TrackMouseEvent(&mut request) };
}

/// Behaves like the button of Windows: it acts when it is released over the button, and does
/// nothing when the pointer has left it before that.
unsafe extern "system" fn button_procedure(
    overlay: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    // SAFETY: plain calls on the window that receives the message, with the arguments of
    // Windows.
    unsafe {
        let held = GetCapture() == overlay;
        match message {
            // This makes Windows 11 show its layouts.
            WM_NCHITTEST => return LRESULT(HTMAXBUTTON as isize),
            WM_NCMOUSEMOVE => {
                track(overlay);
                report(overlay, true, false);
            }
            WM_NCMOUSELEAVE | WM_MOUSELEAVE => {
                if !held {
                    report(overlay, false, false);
                }
            }
            // The default would draw a button of its own while it waits for the release.
            // The second click of a double click counts like the first.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
                SetCapture(overlay);
                report(overlay, true, true);
            }
            WM_MOUSEMOVE if held => {
                let over = holds(overlay, point(l));
                report(overlay, over, over);
            }
            WM_LBUTTONUP if held => {
                let over = holds(overlay, point(l));
                report(overlay, over, false);
                let _ = ReleaseCapture();
                if let Some(window) = owner(overlay).filter(|_| over) {
                    window.toggle_maximized();
                }
            }
            // Released, or taken away, for example by a dialog.
            WM_CAPTURECHANGED => {
                if let Some(window) = owner(overlay) {
                    window.button_released();
                }
                // Messages about leaving do not come during the capture.
                track(overlay);
            }
            WM_ERASEBKGND | WM_SETCURSOR => {
                if message == WM_SETCURSOR
                    && let Ok(arrow) = LoadCursorW(None, IDC_ARROW)
                {
                    SetCursor(Some(arrow));
                }
                return LRESULT(1);
            }
            // The buttons of Windows do nothing for the others.
            WM_NCLBUTTONUP | WM_NCRBUTTONDOWN | WM_NCRBUTTONUP | WM_NCRBUTTONDBLCLK
            | WM_NCMBUTTONDOWN | WM_NCMBUTTONUP | WM_NCMBUTTONDBLCLK => {}
            _ => return DefWindowProcW(overlay, message, w, l),
        }
        LRESULT(0)
    }
}

/// Resizes the window like the invisible borders at its other sides.
unsafe extern "system" fn edge_procedure(
    overlay: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    // SAFETY: as above.
    unsafe {
        match message {
            WM_NCHITTEST => {
                let mut place = point(l);
                let _ = ScreenToClient(overlay, &mut place);
                let mut area = RECT::default();
                let _ = GetClientRect(overlay, &mut area);
                let dpi = owner(overlay).map_or(96, |window| window.dpi());
                LRESULT(match frame::side(place.x, area.right, dpi) {
                    Side::Left => HTTOPLEFT,
                    Side::Middle => HTTOP,
                    Side::Right => HTTOPRIGHT,
                } as isize)
            }
            WM_SETCURSOR => {
                let shape = match (l.0 & 0xFFFF) as u32 {
                    HTTOPLEFT => IDC_SIZENWSE,
                    HTTOPRIGHT => IDC_SIZENESW,
                    _ => IDC_SIZENS,
                };
                if let Ok(cursor) = LoadCursorW(None, shape) {
                    SetCursor(Some(cursor));
                }
                LRESULT(1)
            }
            // A double click makes the window as high as the screen.
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => match GetParent(overlay) {
                Ok(parent) => SendMessageW(parent, message, Some(w), Some(l)),
                Err(_) => LRESULT(0),
            },
            WM_NCRBUTTONDOWN | WM_NCRBUTTONUP => LRESULT(0),
            WM_ERASEBKGND => LRESULT(1),
            _ => DefWindowProcW(overlay, message, w, l),
        }
    }
}
