//! What the frame of a window does although the interface draws the title bar: resizing from the
//! top edge, the layouts of Windows, full screen, and room for a taskbar that hides itself.

use super::overlay::{self, Kind};
use super::placement::{borders, in_view};
use super::{Window, monitor_of, windows};
use crate::outbox::Outgoing;
use gf_contracts::app::{MaximizeButton, MaximizeButtonState};
use gf_runtime::NativeWindow;
use std::cell::Cell;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Height of the edge that resizes, and width of its corners, at 100% scaling. Chromium uses the
/// same; more would take away too much of the tabs and the buttons.
const EDGE: i32 = 5;
const CORNER: i32 = 16;
/// Pixels that a maximised window leaves free for the pointer to call a hidden taskbar. The
/// same as in Chromium and in Windows Terminal.
const TASKBAR: i32 = 2;

/// Sides of a monitor at which a taskbar hides.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HiddenBars {
    left: bool,
    top: bool,
    right: bool,
    bottom: bool,
}

thread_local! {
    /// The last answer, so that the next window is right from the start.
    static HIDDEN_BARS: Cell<HiddenBars> = const { Cell::new(HiddenBars {
        left: false, top: false, right: false, bottom: false,
    }) };
}

pub struct Frame {
    hidden_bars: Cell<HiddenBars>,
    /// The monitor for which that was asked.
    monitor: Cell<RECT>,
    /// `None` until the interface has said where it is.
    button: Cell<Option<MaximizeButton>>,
    button_state: Cell<MaximizeButtonState>,
    button_overlay: Cell<Option<HWND>>,
    edge_overlay: Cell<Option<HWND>>,
    /// Scaling for which the placement before full screen is right.
    fullscreen_dpi: Cell<u32>,
    /// The monitors changed during full screen, so the place before it may be gone.
    display_changed: Cell<bool>,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            hidden_bars: Cell::new(HIDDEN_BARS.get()),
            monitor: Cell::default(),
            button: Cell::new(None),
            button_state: Cell::new(RELEASED),
            button_overlay: Cell::new(None),
            edge_overlay: Cell::new(None),
            fullscreen_dpi: Cell::new(96),
            display_changed: Cell::new(false),
        }
    }
}

impl Frame {
    /// The part of the work area that a maximised window covers.
    pub fn maximized(&self, mut work: RECT) -> RECT {
        self.hidden_bars.get().spare(&mut work);
        work
    }
}

const RELEASED: MaximizeButtonState = MaximizeButtonState {
    hovered: false,
    pressed: false,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Middle,
    Right,
}

/// Part of the top edge at `x`, for an edge of this width.
pub fn side(x: i32, width: i32, dpi: u32) -> Side {
    let corner = scaled(CORNER, dpi);
    if x < corner {
        Side::Left
    } else if x >= width - corner {
        Side::Right
    } else {
        Side::Middle
    }
}

/// Pixels of a size at 100% scaling.
pub fn scaled(size: i32, dpi: u32) -> i32 {
    size * dpi as i32 / 96
}

/// Pixels of the button inside the window. In a maximised window it reaches the top of the
/// screen, where the pointer stops by itself.
fn button_area(button: MaximizeButton, dpi: u32, maximized: bool, client: RECT) -> Option<RECT> {
    let scale = f64::from(dpi) / 96.0;
    let area = RECT {
        left: ((button.x * scale).floor() as i32).max(0),
        top: if maximized {
            0
        } else {
            ((button.y * scale).floor() as i32).max(0)
        },
        right: (((button.x + button.width) * scale).ceil() as i32).min(client.right),
        bottom: (((button.y + button.height) * scale).ceil() as i32).min(client.bottom),
    };
    let shown = button.width > 0.0 && button.height > 0.0;
    (shown && area.left < area.right && area.top < area.bottom).then_some(area)
}

impl HiddenBars {
    /// Asks the shell, which may not answer for a while: not for the window thread.
    fn of(monitor: RECT) -> Self {
        let hides = |edge: u32| {
            let mut data = APPBARDATA {
                cbSize: size_of::<APPBARDATA>() as u32,
                uEdge: edge,
                rc: monitor,
                ..Default::default()
            };
            // SAFETY: the structure has its size set and lives until the call returns.
            unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut data) != 0 }
        };
        Self {
            left: hides(ABE_LEFT),
            top: hides(ABE_TOP),
            right: hides(ABE_RIGHT),
            bottom: hides(ABE_BOTTOM),
        }
    }

    /// Keeps some pixels free where a maximised window would lie over a hidden taskbar.
    fn spare(self, area: &mut RECT) {
        area.left += if self.left { TASKBAR } else { 0 };
        area.top += if self.top { TASKBAR } else { 0 };
        area.right -= if self.right { TASKBAR } else { 0 };
        area.bottom -= if self.bottom { TASKBAR } else { 0 };
    }
}

/// Gives the title bar's space to the interface. The invisible borders at the sides stay, so
/// that Windows keeps the shadow, the rounded corners and resizing.
///
/// # Safety
/// `handle` must be a live window, and `size` the data of its `WM_NCCALCSIZE` message.
pub unsafe fn remove_title_bar(
    handle: HWND,
    window: Option<&Window>,
    size: &mut NCCALCSIZE_PARAMS,
) {
    // SAFETY: plain calls on a live window.
    unsafe {
        let style = GetWindowLongPtrW(handle, GWL_STYLE) as u32;
        if style & WS_THICKFRAME.0 == 0 {
            return;
        }
        let (side, below) = borders(GetDpiForWindow(handle));
        let area = &mut size.rgrc[0];
        area.left += side;
        area.right -= side;
        area.bottom -= below;
        if IsZoomed(handle).as_bool() {
            // A maximised window reaches past the monitor by the width of its frame.
            area.top += below;
            if let Some(window) = window {
                window.frame.hidden_bars.get().spare(area);
            }
        }
    }
}

/// Takes the place of the button from the interface. Call on the window thread.
pub fn set_maximize_button(window: NativeWindow, button: MaximizeButton) {
    if let Some(window) = windows().and_then(|all| all.of_handle(window)) {
        window.frame.button.set(Some(button));
        window.place_overlays();
    }
}

impl Window {
    pub(super) fn dpi(&self) -> u32 {
        // SAFETY: a plain call on a live window.
        unsafe { GetDpiForWindow(self.handle) }
    }

    /// Call when the size, the state or the scaling of the window has changed, and when its page
    /// was created, which then lies above everything else.
    pub(super) fn place_overlays(&self) {
        let Some(windows) = windows() else { return };
        // SAFETY: plain calls on a live window.
        let (maximized, minimized) = unsafe {
            (
                IsZoomed(self.handle).as_bool(),
                IsIconic(self.handle).as_bool(),
            )
        };
        let full_screen = self.before_fullscreen.borrow().is_some();
        let (dpi, client) = (self.dpi(), self.client());
        let hidden = full_screen || minimized;

        let edge = (!hidden && !maximized).then(|| RECT {
            bottom: scaled(EDGE, dpi),
            ..client
        });
        let button = self.frame.button.get();
        let button = button.filter(|_| !hidden);
        let button = button.and_then(|it| button_area(it, dpi, maximized, client));
        // The button comes last, so it lies above the edge.
        for (kind, area, kept) in [
            (Kind::TopEdge, edge, &self.frame.edge_overlay),
            (Kind::MaximizeButton, button, &self.frame.button_overlay),
        ] {
            if kept.get().is_none() && area.is_some() {
                // Without it only resizing or the layouts are missing.
                kept.set(overlay::create(windows.instance, self.handle, kind).ok());
            }
            if let Some(handle) = kept.get() {
                overlay::place(handle, area);
            }
        }
        if button.is_none() {
            self.button_changed(RELEASED);
        }
    }

    /// Tells the interface how to draw the button.
    pub(super) fn button_changed(&self, state: MaximizeButtonState) {
        if self.frame.button_state.replace(state) == state {
            return;
        }
        if let Some(runtime) = windows().and_then(|w| w.runtime.get().cloned()) {
            runtime.context().for_window(self.id).emit_to_window(state);
        }
    }

    pub(super) fn button_released(&self) {
        let state = self.frame.button_state.get();
        self.button_changed(MaximizeButtonState {
            pressed: false,
            ..state
        });
    }

    /// As with the button of Windows. Posted, because the change of size moves the overlay whose
    /// message is being handled.
    pub(super) fn toggle_maximized(&self) {
        // SAFETY: plain calls on a live window.
        unsafe {
            let zoomed = IsZoomed(self.handle).as_bool();
            let command = if zoomed { SC_RESTORE } else { SC_MAXIMIZE };
            let command = WPARAM(command as usize);
            let _ = PostMessageW(Some(self.handle), WM_SYSCOMMAND, command, LPARAM(0));
        }
    }

    /// Call when the window has moved or changed its size.
    pub(super) fn follow_monitor(&self) {
        let monitor = monitor_of(self.handle).rcMonitor;
        if self.frame.monitor.get() != monitor {
            self.look_for_hidden_bars();
        }
    }

    /// Asks at which sides a taskbar hides, when it matters. The answer changes the frame.
    pub(super) fn look_for_hidden_bars(&self) {
        // SAFETY: a plain call on a live window.
        if !unsafe { IsZoomed(self.handle) }.as_bool() {
            return;
        }
        let Some(windows) = windows() else { return };
        let (id, monitor) = (self.id, monitor_of(self.handle).rcMonitor);
        self.frame.monitor.set(monitor);
        let outbox = windows.outbox.clone();
        std::thread::spawn(move || {
            let bars = HiddenBars::of(monitor);
            outbox.push(Outgoing::Do(Box::new(move || {
                if let Some(window) = super::windows().and_then(|all| all.get(id)) {
                    window.hidden_bars_found(bars);
                }
            })));
        });
    }

    fn hidden_bars_found(&self, bars: HiddenBars) {
        HIDDEN_BARS.set(bars);
        if self.frame.hidden_bars.replace(bars) != bars {
            self.recalculate_frame();
        }
    }

    pub(super) fn recalculate_frame(&self) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        // SAFETY: a plain call on a live window.
        let _ = unsafe { SetWindowPos(self.handle, None, 0, 0, 0, 0, flags) };
    }

    pub(super) fn toggle_fullscreen(&self) {
        let before = self.before_fullscreen.borrow_mut().take();
        // SAFETY: plain calls on a live window; the structures live until the calls return.
        unsafe {
            let style = GetWindowLongPtrW(self.handle, GWL_STYLE);
            let frame = WS_OVERLAPPEDWINDOW.0 as isize;
            if let Some(mut before) = before {
                if self.frame.display_changed.take() {
                    let area = &mut before.rcNormalPosition;
                    *area = in_view(*area, self.dpi());
                }
                SetWindowLongPtrW(self.handle, GWL_STYLE, style | frame);
                let _ = SetWindowPlacement(self.handle, &before);
                self.recalculate_frame();
            } else {
                let Some(placement) = self.window_placement() else {
                    return;
                };
                *self.before_fullscreen.borrow_mut() = Some(placement);
                self.frame.fullscreen_dpi.set(self.dpi());
                self.frame.display_changed.set(false);
                SetWindowLongPtrW(self.handle, GWL_STYLE, style & !frame);
                self.cover_monitor();
            }
        }
        self.place_overlays();
    }

    fn cover_monitor(&self) {
        let area = monitor_of(self.handle).rcMonitor;
        // SAFETY: a plain call on a live window.
        let _ = unsafe {
            SetWindowPos(
                self.handle,
                Some(HWND_TOP),
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                SWP_FRAMECHANGED | SWP_NOACTIVATE,
            )
        };
    }

    /// Resolution, scaling or arrangement of the monitors has changed. Windows moves and resizes
    /// ordinary and maximised windows itself.
    pub(super) fn display_changed(&self) {
        if self.before_fullscreen.borrow().is_some() {
            self.frame.display_changed.set(true);
            self.cover_monitor();
        }
        self.look_for_hidden_bars();
    }

    /// Handles a new scaling in full screen, where the size that Windows suggests is wrong.
    pub(super) fn fullscreen_scaling_changed(&self, dpi: u32) -> bool {
        if let Some(before) = self.before_fullscreen.borrow_mut().as_mut() {
            let old = self.frame.fullscreen_dpi.replace(dpi).max(1) as i32;
            let area = &mut before.rcNormalPosition;
            area.right = area.left + (area.right - area.left) * dpi as i32 / old;
            area.bottom = area.top + (area.bottom - area.top) * dpi as i32 / old;
        } else {
            return false;
        }
        self.display_changed();
        self.place_overlays();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::opening::Opening;
    use super::super::tests::{TestWindows, window, windows_with};
    use super::*;
    use crate::prefs::Prefs;
    use crate::state::{Placement, SavedWindow};
    use std::rc::Rc;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{ClientToScreen, PtInRect};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture};

    const BUTTON: MaximizeButton = MaximizeButton {
        x: 600.0,
        y: 6.0,
        width: 40.0,
        height: 32.0,
    };
    const HOVERED: MaximizeButtonState = MaximizeButtonState {
        hovered: true,
        pressed: false,
    };
    const PRESSED: MaximizeButtonState = MaximizeButtonState {
        hovered: true,
        pressed: true,
    };

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    /// A visible window of 900 x 620 whose interface has said where the button is.
    fn shown() -> Rc<Window> {
        let window = Rc::new(window());
        windows_with(&window, true);
        // SAFETY: a plain call on a window of this thread.
        unsafe {
            let flags = SWP_FRAMECHANGED | SWP_SHOWWINDOW;
            SetWindowPos(window.handle, None, 60, 40, 900, 620, flags).unwrap();
        }
        set_maximize_button(window.handle.0 as NativeWindow, BUTTON);
        window
    }

    fn visible(overlay: &Cell<Option<HWND>>) -> bool {
        // SAFETY: a plain call.
        overlay
            .get()
            .is_some_and(|handle| unsafe { IsWindowVisible(handle) }.as_bool())
    }

    fn send(handle: HWND, message: u32, w: u32, (x, y): (i32, i32)) -> u32 {
        let l = LPARAM(((y as isize) << 16) | (x as isize & 0xFFFF));
        // SAFETY: a plain call.
        unsafe { SendMessageW(handle, message, Some(WPARAM(w as usize)), Some(l)) }.0 as u32
    }

    /// Handles what was posted, such as the command to maximise.
    fn settle() {
        let mut message = MSG::default();
        // SAFETY: plain calls; `message` outlives them.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }

    fn on_screen(window: &Window, x: i32, y: i32) -> (i32, i32) {
        let mut point = POINT { x, y };
        // SAFETY: `point` lives until the call returns.
        let _ = unsafe { ClientToScreen(window.handle, &mut point) };
        (point.x, point.y)
    }

    fn outer(window: &Window) -> RECT {
        let mut area = RECT::default();
        // SAFETY: `area` lives until the call returns.
        unsafe { GetWindowRect(window.handle, &mut area) }.unwrap();
        area
    }

    #[test]
    fn the_button_covers_whole_pixels_at_every_scaling() {
        let client = rect(0, 0, 2000, 1000);
        let area = |dpi, maximized| button_area(BUTTON, dpi, maximized, client);
        assert_eq!(area(96, false), Some(rect(600, 6, 640, 38)));
        assert_eq!(area(144, false), Some(rect(900, 9, 960, 57)));
        assert_eq!(area(120, false), Some(rect(750, 7, 800, 48)));
        // It then reaches the edge of the screen.
        assert_eq!(area(144, true), Some(rect(900, 0, 960, 57)));
    }

    #[test]
    fn a_button_without_size_or_outside_the_window_is_not_covered() {
        let client = rect(0, 0, 620, 400);
        let area = |button| button_area(button, 96, false, client);
        assert_eq!(
            area(MaximizeButton {
                width: 0.0,
                ..BUTTON
            }),
            None
        );
        assert_eq!(area(MaximizeButton { x: 700.0, ..BUTTON }), None);
        assert_eq!(area(BUTTON), Some(rect(600, 6, 620, 38)));
    }

    #[test]
    fn the_ends_of_the_edge_resize_in_two_directions() {
        for (dpi, corner) in [(96, 16), (144, 24)] {
            assert_eq!(side(corner - 1, 900, dpi), Side::Left);
            assert_eq!(side(corner, 900, dpi), Side::Middle);
            assert_eq!(side(899 - corner, 900, dpi), Side::Middle);
            assert_eq!(side(900 - corner, 900, dpi), Side::Right);
        }
    }

    #[test]
    fn a_hidden_taskbar_keeps_its_side_free() {
        let spare = |bars: HiddenBars| {
            let mut area = rect(0, 0, 1920, 1080);
            bars.spare(&mut area);
            area
        };
        let none = HiddenBars::default();
        assert_eq!(spare(none), rect(0, 0, 1920, 1080));
        assert_eq!(
            spare(HiddenBars { left: true, ..none }),
            rect(2, 0, 1920, 1080)
        );
        assert_eq!(
            spare(HiddenBars { top: true, ..none }),
            rect(0, 2, 1920, 1080)
        );
        assert_eq!(
            spare(HiddenBars {
                right: true,
                ..none
            }),
            rect(0, 0, 1918, 1080)
        );
        assert_eq!(
            spare(HiddenBars {
                bottom: true,
                ..none
            }),
            rect(0, 0, 1920, 1078)
        );
    }

    #[test]
    fn windows_finds_the_button_and_the_edge_above_the_page() {
        let window = shown();
        let client = window.client();
        let edge = window.frame.edge_overlay.get().unwrap();
        let button = window.frame.button_overlay.get().unwrap();
        assert_eq!(
            send(button, WM_NCHITTEST, 0, on_screen(&window, 610, 20)),
            HTMAXBUTTON
        );
        for (x, expected) in [(2, HTTOPLEFT), (300, HTTOP), (client.right - 2, HTTOPRIGHT)] {
            assert_eq!(
                send(edge, WM_NCHITTEST, 0, on_screen(&window, x, 2)),
                expected
            );
        }
        let below = |x, y| {
            // SAFETY: a plain call.
            unsafe { ChildWindowFromPointEx(window.handle, POINT { x, y }, CWP_SKIPINVISIBLE) }
        };
        assert_eq!(below(300, 2), edge);
        assert_eq!(below(300, 20), window.handle);
        assert_eq!(below(610, 20), button);
        // A button that begins at the top lies above the edge.
        set_maximize_button(
            window.handle.0 as NativeWindow,
            MaximizeButton { y: 0.0, ..BUTTON },
        );
        assert_eq!(below(610, 2), button);
    }

    #[test]
    fn nothing_covers_a_page_that_has_not_said_where_its_button_is() {
        let window = Rc::new(window());
        windows_with(&window, true);
        window.place_overlays();
        assert!(window.frame.button_overlay.get().is_none());
    }

    #[test]
    fn the_button_acts_when_it_is_released_over_it() {
        let window = shown();
        let button = window.frame.button_overlay.get().unwrap();
        let state = || window.frame.button_state.get();
        let place = on_screen(&window, 610, 20);
        // SAFETY: a plain call.
        let maximized = || unsafe { IsZoomed(window.handle) }.as_bool();

        send(button, WM_NCMOUSEMOVE, HTMAXBUTTON, place);
        assert_eq!(state(), HOVERED);
        send(button, WM_NCMOUSELEAVE, 0, (0, 0));
        assert_eq!(state(), RELEASED);

        // Leaving with the button held cancels, and coming back continues.
        send(button, WM_NCLBUTTONDOWN, HTMAXBUTTON, place);
        assert_eq!(state(), PRESSED);
        send(button, WM_MOUSEMOVE, 1, (-30, 90));
        assert_eq!(state(), RELEASED);
        send(button, WM_MOUSEMOVE, 1, (10, 10));
        assert_eq!(state(), PRESSED);
        send(button, WM_LBUTTONUP, 0, (-30, 90));
        assert_eq!(state(), RELEASED);
        settle();
        assert!(!maximized());

        send(button, WM_NCRBUTTONDOWN, HTMAXBUTTON, place);
        send(button, WM_NCRBUTTONUP, HTMAXBUTTON, place);
        settle();
        assert!(!maximized());

        for (press, expected) in [(WM_NCLBUTTONDOWN, true), (WM_NCLBUTTONDBLCLK, false)] {
            send(button, press, HTMAXBUTTON, place);
            send(button, WM_LBUTTONUP, 0, (10, 10));
            assert!(!state().pressed);
            settle();
            assert_eq!(maximized(), expected);
        }
    }

    #[test]
    fn a_press_that_is_taken_away_does_nothing() {
        let window = shown();
        let button = window.frame.button_overlay.get().unwrap();
        send(
            button,
            WM_NCLBUTTONDOWN,
            HTMAXBUTTON,
            on_screen(&window, 610, 20),
        );
        // SAFETY: plain calls.
        unsafe {
            assert_eq!(GetCapture(), button);
            ReleaseCapture().unwrap();
        }
        assert!(!window.frame.button_state.get().pressed);
        send(button, WM_LBUTTONUP, 0, (10, 10));
        settle();
        // SAFETY: a plain call.
        assert!(!unsafe { IsZoomed(window.handle) }.as_bool());
    }

    #[test]
    fn a_maximised_window_fills_the_screen_and_its_button_reaches_the_top() {
        let window = shown();
        let work = monitor_of(window.handle).rcWork;
        // SAFETY: plain calls on windows of this thread.
        unsafe {
            let _ = ShowWindow(window.handle, SW_MAXIMIZE);
            let (left, top) = on_screen(&window, 0, 0);
            let client = window.client();
            assert_eq!(
                rect(left, top, left + client.right, top + client.bottom),
                work
            );
            assert!(!visible(&window.frame.edge_overlay));
            let button = window.frame.button_overlay.get().unwrap();
            let mut area = RECT::default();
            GetWindowRect(button, &mut area).unwrap();
            let scale = |size: i32| scaled(size, window.dpi());
            let place = POINT {
                x: work.left + scale(610),
                y: work.top,
            };
            assert!(PtInRect(&area, place).as_bool());

            // A taskbar that hides at the bottom.
            window.hidden_bars_found(HiddenBars {
                bottom: true,
                ..HiddenBars::default()
            });
            assert_eq!(window.client().bottom, client.bottom - TASKBAR);

            let _ = ShowWindow(window.handle, SW_RESTORE);
            assert!(visible(&window.frame.edge_overlay));
        }
    }

    #[test]
    fn full_screen_covers_the_monitor_and_returns_to_the_same_place() {
        let window = shown();
        let before = outer(&window);
        window.toggle_fullscreen();
        assert_eq!(outer(&window), monitor_of(window.handle).rcMonitor);
        assert!(!visible(&window.frame.edge_overlay));
        assert!(!visible(&window.frame.button_overlay));

        // Something else has moved it while the monitors changed.
        // SAFETY: plain calls on a window of this thread.
        unsafe {
            SetWindowPos(window.handle, None, 10, 10, 800, 600, SWP_NOZORDER).unwrap();
            SendMessageW(window.handle, WM_DISPLAYCHANGE, None, None);
        }
        assert_eq!(outer(&window), monitor_of(window.handle).rcMonitor);

        window.toggle_fullscreen();
        assert_eq!(outer(&window), before);
        assert!(visible(&window.frame.edge_overlay));
        assert!(visible(&window.frame.button_overlay));
    }

    #[test]
    fn full_screen_returns_to_a_place_that_lies_partly_outside() {
        let window = shown();
        let right = monitor_of(window.handle).rcWork.right;
        // SAFETY: a plain call on a window of this thread.
        unsafe {
            SetWindowPos(window.handle, None, right - 300, 40, 900, 620, SWP_NOZORDER).unwrap();
        }
        let before = outer(&window);
        window.toggle_fullscreen();
        window.toggle_fullscreen();
        assert_eq!(outer(&window), before);
    }

    #[test]
    fn a_window_that_will_be_maximised_leaves_room_for_a_hidden_taskbar() {
        HIDDEN_BARS.set(HiddenBars {
            bottom: true,
            ..HiddenBars::default()
        });
        let test = TestWindows::new("bars", Prefs::default());
        let window = test.loading(Opening {
            saved: SavedWindow {
                placement: Some(Placement {
                    left: 60,
                    top: 40,
                    width: 900,
                    height: 620,
                    dpi: 96,
                    maximized: true,
                }),
                session: None,
            },
            ..Opening::default()
        });
        let work = monitor_of(window.handle).rcWork;
        let before = window.client();
        assert_eq!(before.bottom, work.bottom - work.top - TASKBAR);
        test.ready(&window);
        assert_eq!(window.client(), before);
    }

    #[test]
    fn full_screen_ends_in_view_when_the_monitor_or_its_scaling_is_another() {
        let window = shown();
        window.toggle_fullscreen();
        let dpi = window.dpi();
        {
            let mut before = window.before_fullscreen.borrow_mut();
            before.as_mut().unwrap().rcNormalPosition = rect(20_000, 40, 20_900, 660);
        }
        // Windows suggests a smaller size, which would uncover part of the monitor.
        let suggested = rect(0, 0, 900, 600);
        let w = WPARAM((dpi * 3 / 2) as usize);
        // SAFETY: the area lives until the call returns.
        unsafe {
            let l = LPARAM((&raw const suggested) as isize);
            SendMessageW(window.handle, WM_DPICHANGED, Some(w), Some(l));
        }
        assert_eq!(outer(&window), monitor_of(window.handle).rcMonitor);
        window.toggle_fullscreen();
        let work = monitor_of(window.handle).rcWork;
        let after = outer(&window);
        // Only the invisible border is outside.
        assert_eq!(after.right, work.right + borders(dpi).0);
        // Larger by the scaling, as far as the screen has room for it.
        let (side, below) = borders(dpi);
        let room = (
            work.right - work.left + 2 * side,
            work.bottom - work.top + below,
        );
        assert_eq!(after.right - after.left, room.0.min(1350));
        assert_eq!(after.bottom - after.top, room.1.min(930));
    }
}
