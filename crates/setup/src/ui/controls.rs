//! The controls of Windows on the window. They bring the keyboard, screen readers and other
//! tools that Windows has for its own controls; what they show comes from the scene.

use super::model::Action;
use super::window;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, HDC, PAINTSTRUCT};
use windows::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, PBM_SETPOS, PROGRESS_CLASSW, WC_BUTTONW, WC_STATICW, WM_MOUSELEAVE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Title,
    Text,
    Notice,
    /// The folder of the installation, in full.
    Folder,
    Control(Action),
    /// What deleting the data means.
    DataText,
    Progress,
    /// The code of a failure.
    Note,
}

/// In the order in which Tab and screen readers go through them.
pub const PARTS: [Part; 17] = [
    Part::Title,
    Part::Text,
    Part::Notice,
    Part::Folder,
    Part::Control(Action::ChangeFolder),
    Part::Control(Action::DesktopShortcut),
    Part::Control(Action::DeleteData),
    Part::DataText,
    Part::Progress,
    Part::Control(Action::Cancel),
    Part::Control(Action::OpenFolder),
    Part::Control(Action::Close),
    Part::Control(Action::Begin),
    Part::Control(Action::Open),
    Part::Note,
    Part::Control(Action::CopyDetails),
    Part::Control(Action::License),
];

/// Leaves `&` in a path alone. The crate has it only among kernel definitions.
const SS_NOPREFIX: i32 = 0x80;

/// What a control has to show. `None` when it is not on the current page.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub place: RECT,
    pub name: String,
    pub enabled: bool,
    pub checked: bool,
    pub percent: usize,
}

pub struct Control {
    pub part: Part,
    pub handle: HWND,
    shown: Option<Shown>,
}

pub fn is_check_box(action: Action) -> bool {
    matches!(action, Action::DesktopShortcut | Action::DeleteData)
}

impl Control {
    pub fn new(window: HWND, instance: HINSTANCE, index: usize) -> Result<Self> {
        let part = PARTS[index];
        let (class, style): (PCWSTR, i32) = match part {
            Part::Control(action) if is_check_box(action) => {
                (WC_BUTTONW, BS_CHECKBOX | WS_TABSTOP.0 as i32)
            }
            Part::Control(_) => (WC_BUTTONW, BS_PUSHBUTTON | WS_TABSTOP.0 as i32),
            Part::Progress => (PROGRESS_CLASSW, 0),
            Part::Title
            | Part::Text
            | Part::Notice
            | Part::Folder
            | Part::DataText
            | Part::Note => (WC_STATICW, SS_NOPREFIX),
        };
        // SAFETY: plain calls; the classes belong to Windows. The number of a control travels
        // in place of a menu.
        unsafe {
            let handle = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                None,
                WS_CHILD | WINDOW_STYLE(style as u32),
                0,
                0,
                0,
                0,
                Some(window),
                Some(HMENU((index + 1) as *mut _)),
                Some(instance),
                None,
            )?;
            // The procedure of the class, for everything that this one leaves alone.
            let before = GetWindowLongPtrW(handle, GWLP_WNDPROC);
            SetWindowLongPtrW(handle, GWLP_USERDATA, before);
            SetWindowLongPtrW(handle, GWLP_WNDPROC, procedure as *const () as isize);
            Ok(Self {
                part,
                handle,
                shown: None,
            })
        }
    }

    /// Changes only what is different, because screen readers hear about every change. Tells
    /// whether the name is a new one.
    pub fn show(&mut self, shown: Option<Shown>) -> bool {
        if self.shown == shown {
            return false;
        }
        let before = std::mem::replace(&mut self.shown, shown);
        let handle = self.handle;
        // SAFETY: plain calls on a control of this thread.
        unsafe {
            let Some(now) = &self.shown else {
                let _ = ShowWindow(handle, SW_HIDE);
                return false;
            };
            let before = before.as_ref();
            let renamed = before.is_none_or(|before| before.name != now.name);
            if renamed {
                let _ = SetWindowTextW(handle, &HSTRING::from(&now.name));
            }
            if before.is_none_or(|before| before.enabled != now.enabled) {
                let _ = EnableWindow(handle, now.enabled);
            }
            if matches!(self.part, Part::Control(action) if is_check_box(action)) {
                let state = if now.checked {
                    BST_CHECKED
                } else {
                    BST_UNCHECKED
                };
                SendMessageW(handle, BM_SETCHECK, Some(WPARAM(state.0 as usize)), None);
            }
            if self.part == Part::Progress {
                SendMessageW(handle, PBM_SETPOS, Some(WPARAM(now.percent)), None);
            }
            let RECT {
                left,
                top,
                right,
                bottom,
            } = now.place;
            let _ = SetWindowPos(
                handle,
                None,
                left,
                top,
                right - left,
                bottom - top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | SWP_SHOWWINDOW,
            );
            renamed
        }
    }
}

unsafe extern "system" fn procedure(handle: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: plain calls on the control that receives the message, whose user data holds the
    // procedure that its class came with.
    unsafe {
        let before = GetWindowLongPtrW(handle, GWLP_USERDATA);
        let before = std::mem::transmute::<isize, WNDPROC>(before);
        let pass_on = || CallWindowProcW(before, handle, message, w, l);
        let index = GetWindowLongPtrW(handle, GWLP_ID) as usize;
        let part = PARTS.get(index.wrapping_sub(1)).copied();
        let (Some(window), Some(part)) = (window::current(), part) else {
            return pass_on();
        };
        match message {
            // The picture has everything, so no frame either; Windows gives one to the bar.
            WM_NCCALCSIZE | WM_NCPAINT => LRESULT(0),
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let context = BeginPaint(handle, &mut paint);
                window.paint(handle, context);
                let _ = EndPaint(handle, &paint);
                LRESULT(0)
            }
            WM_PRINTCLIENT => {
                window.paint(handle, HDC(w.0 as *mut _));
                LRESULT(0)
            }
            // With these, controls draw themselves at once and not in `WM_PAINT`. While the
            // window counts as hidden, that has no effect.
            BM_SETSTATE | BM_SETCHECK | BM_SETSTYLE | WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE
            | WM_SETTEXT | WM_UPDATEUISTATE => {
                let style = GetWindowLongPtrW(handle, GWL_STYLE);
                let visible = style & WS_VISIBLE.0 as isize;
                SetWindowLongPtrW(handle, GWL_STYLE, style & !(WS_VISIBLE.0 as isize));
                let result = pass_on();
                // The message may have changed other parts of the style.
                let style = GetWindowLongPtrW(handle, GWL_STYLE);
                SetWindowLongPtrW(handle, GWL_STYLE, style | visible);
                if let (BM_SETSTATE, Part::Control(action)) = (message, part) {
                    window.press(action, w.0 != 0);
                }
                window.redraw();
                result
            }
            WM_MOUSEMOVE => {
                if let Part::Control(action) = part {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: handle,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                    window.hover(super::scene::Spot::Control(action), true);
                }
                pass_on()
            }
            WM_MOUSELEAVE => {
                if let Part::Control(action) = part {
                    window.hover(super::scene::Spot::Control(action), false);
                }
                pass_on()
            }
            WM_SETCURSOR if part == Part::Control(Action::License) => {
                // The hand belongs to links alone.
                if let Ok(hand) = LoadCursorW(None, IDC_HAND) {
                    SetCursor(Some(hand));
                }
                LRESULT(1)
            }
            _ => pass_on(),
        }
    }
}
