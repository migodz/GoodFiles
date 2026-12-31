//! Where windows are, so that they come back there.

use super::frame::scaled;
use super::{Window, monitor_info, monitor_of};
use crate::state::Placement;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MonitorFromPoint, MonitorFromRect, PtInRect,
};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Distance between a window and the next one, at 100% scaling.
const STEP: i32 = 32;
/// Smallest size of the interface at 100% scaling, see `docs/design/layout.md`.
const MIN_SIZE: (i32, i32) = (720, 480);

impl Window {
    pub fn window_placement(&self) -> Option<WINDOWPLACEMENT> {
        let mut now = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        // SAFETY: the structure has its size set and lives until the call returns.
        unsafe { GetWindowPlacement(self.handle, &mut now) }.ok()?;
        Some(now)
    }

    pub fn placement(&self) -> Option<Placement> {
        let full_screen = *self.before_fullscreen.borrow();
        let now = full_screen.or_else(|| self.window_placement())?;
        let area = now.rcNormalPosition;
        let maximized = now.showCmd == SW_SHOWMAXIMIZED.0 as u32
            || (now.showCmd == SW_SHOWMINIMIZED.0 as u32
                && now.flags.contains(WPF_RESTORETOMAXIMIZED));
        Some(Placement {
            left: area.left,
            top: area.top,
            width: area.right - area.left,
            height: area.bottom - area.top,
            dpi: self.dpi(),
            maximized: maximized || self.will_be_maximized(),
        })
    }

    /// Puts a window that is not visible yet where it was. Answers `false` when it was on a
    /// monitor that is not there any more.
    pub fn place(&self, place: Placement) -> bool {
        let area = |place: Placement| RECT {
            left: place.left,
            top: place.top,
            right: place.left.saturating_add(place.width.max(1)),
            bottom: place.top.saturating_add(place.height.max(1)),
        };
        // SAFETY: plain calls on a live window; the structures live until the calls return.
        unsafe {
            if MonitorFromRect(&area(place), MONITOR_DEFAULTTONULL).is_invalid() {
                return false;
            }
            // The first time moves it to its monitor, whose scaling then decides the size.
            for _ in 0..2 {
                let placement = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    showCmd: SW_HIDE.0 as u32,
                    rcNormalPosition: area(place.at(self.dpi())),
                    ..Default::default()
                };
                if SetWindowPlacement(self.handle, &placement).is_err() {
                    return false;
                }
            }
        }
        // Without this the title bar would stay.
        self.recalculate_frame();
        self.keep_in_view();
        true
    }

    /// Moves a window that is not visible yet to where all of it can be seen.
    pub fn keep_in_view(&self) {
        let mut now = RECT::default();
        // SAFETY: a plain call; the rectangle lives until it returns.
        if unsafe { GetWindowRect(self.handle, &mut now) }.is_err() {
            return;
        }
        let area = in_view(now, self.dpi());
        if area != now {
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            // SAFETY: a plain call on a live window.
            let _ = unsafe {
                SetWindowPos(self.handle, None, area.left, area.top, width, height, flags)
            };
        }
    }

    /// Place for one more window beside this one.
    pub fn next_place(&self) -> Option<Placement> {
        let mut place = self.placement()?;
        let step = scaled(STEP, self.dpi());
        place.left += step;
        place.top += step;
        place.maximized = false;
        let work = monitor_of(self.handle).rcWork;
        if place.left + place.width > work.right || place.top + place.height > work.bottom {
            let was_at_the_start = place.left - step <= work.left && place.top - step <= work.top;
            if was_at_the_start {
                // On a small screen a window can fill all of it. The next one must not cover it
                // exactly, or it would look as if nothing had opened.
                place.width = place.width.min(work.right - place.left);
                place.height = place.height.min(work.bottom - place.top);
            } else {
                place.left = work.left;
                place.top = work.top;
            }
        }
        Some(place)
    }
}

/// Width of the invisible borders at the sides, and height of the one at the bottom.
pub fn borders(dpi: u32) -> (i32, i32) {
    // SAFETY: plain calls.
    let edge = |metric| unsafe {
        GetSystemMetricsForDpi(metric, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    };
    (edge(SM_CXSIZEFRAME), edge(SM_CYSIZEFRAME))
}

/// The smallest size of a window, borders included: what the design allows, but never more than
/// the screen has.
pub fn smallest(dpi: u32, work: RECT) -> POINT {
    let (side, below) = borders(dpi);
    POINT {
        x: scaled(MIN_SIZE.0, dpi).min(work.right - work.left) + 2 * side,
        y: scaled(MIN_SIZE.1, dpi).min(work.bottom - work.top) + below,
    }
}

/// The same area for a window that can be seen as a whole. Otherwise one inside the nearest work
/// area, because the monitor has become smaller, has gone or has another scaling. A window that
/// lies across two monitors stays.
pub fn in_view(area: RECT, dpi: u32) -> RECT {
    let (side, below) = borders(dpi);
    let seen = [area.left + side, area.right - side - 1];
    let is_seen = |y| seen.iter().all(|&x| in_work_area(x, y));
    if is_seen(area.top) && is_seen(area.bottom - below - 1) {
        return area;
    }
    // SAFETY: a plain call; the area lives until it returns.
    let work = monitor_info(unsafe { MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST) }).rcWork;
    let inside = RECT {
        left: work.left - side,
        top: work.top,
        right: work.right + side,
        bottom: work.bottom + below,
    };
    fit(area, inside)
}

/// Moves an area inside another one, and makes it smaller if it does not fit.
fn fit(area: RECT, inside: RECT) -> RECT {
    let width = (area.right - area.left).min(inside.right - inside.left);
    let height = (area.bottom - area.top).min(inside.bottom - inside.top);
    let left = area.left.clamp(inside.left, inside.right - width);
    let top = area.top.clamp(inside.top, inside.bottom - height);
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

fn in_work_area(x: i32, y: i32) -> bool {
    let point = POINT { x, y };
    // SAFETY: plain calls; the area lives until they return.
    unsafe {
        let work = monitor_info(MonitorFromPoint(point, MONITOR_DEFAULTTONULL)).rcWork;
        PtInRect(&work, point).as_bool()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;
    use crate::state::SavedWindow;
    use crate::window::opening::Opening;
    use crate::window::tests::{TestWindows, visible};
    use windows::Win32::Foundation::LPARAM;

    const PLACE: Placement = Placement {
        left: 60,
        top: 40,
        width: 900,
        height: 620,
        dpi: 96,
        maximized: false,
    };

    fn area(window: &Window) -> RECT {
        let mut area = RECT::default();
        // SAFETY: a plain call; the rectangle lives until it returns.
        unsafe { GetWindowRect(window.handle, &mut area) }.unwrap();
        area
    }

    #[test]
    fn a_window_returns_to_its_place_unless_the_monitor_is_gone() {
        let test = TestWindows::new("place", Prefs::default());
        let window = test.open(None);
        let away = Placement {
            left: 90_000,
            ..PLACE
        };
        assert!(window.place(PLACE));
        assert_eq!(window.placement(), Some(PLACE));
        assert!(!window.place(away));
        assert_eq!(window.placement(), Some(PLACE));
        let next = window.next_place().unwrap();
        assert_eq!((next.left, next.top), (60 + STEP, 40 + STEP));

        // The application then takes the size and place of a first start, in the middle.
        let first = area(&test.open(None));
        let work = monitor_of(window.handle).rcWork;
        let beside = (first.left - work.left) - (work.right - first.right);
        let above = (first.top - work.top) - (work.bottom - first.bottom);
        assert!(
            beside.abs() <= 1 && above.abs() <= 1,
            "{first:?} in {work:?}"
        );
        let opening = Opening {
            saved: SavedWindow {
                placement: Some(away),
                session: None,
            },
            ..Opening::default()
        };
        assert_eq!(area(&test.windows.open(opening).unwrap()), first);
    }

    #[test]
    fn a_window_beside_one_that_fills_the_screen_leaves_part_of_it_in_view() {
        let test = TestWindows::new("beside", Prefs::default());
        let window = test.open(None);
        let work = monitor_of(window.handle).rcWork;
        let all = Placement {
            left: work.left,
            top: work.top,
            width: work.right - work.left,
            height: work.bottom - work.top,
            ..PLACE
        };
        assert!(window.place(all));
        let next = window.next_place().unwrap();
        let expected = Placement {
            left: work.left + STEP,
            top: work.top + STEP,
            width: all.width - STEP,
            height: all.height - STEP,
            ..PLACE
        };
        assert_eq!(next, expected);

        // The one after that starts from the corner again.
        assert!(window.place(next));
        let after = window.next_place().unwrap();
        assert_eq!((after.left, after.top), (work.left, work.top));
        assert_eq!((after.width, after.height), (next.width, next.height));
    }

    /// The part of a window that can be seen.
    fn seen(window: &Window) -> RECT {
        let (side, below) = borders(window.dpi());
        let area = area(window);
        RECT {
            left: area.left + side,
            top: area.top,
            right: area.right - side,
            bottom: area.bottom - below,
        }
    }

    #[test]
    fn a_window_from_other_monitors_can_be_seen_as_a_whole() {
        let test = TestWindows::new("view", Prefs::default());
        let window = test.open(None);
        let work = monitor_of(window.handle).rcWork;
        for (left, top, width, height, dpi) in [
            (80, 40, work.right + 640, work.bottom + 400, 96),
            (100, -600, 900, 620, 96),
            (work.right - 10, 100, 900, 620, 96),
            (-880, 100, 900, 620, 96),
            // Only the lower part is outside.
            (100, work.bottom / 2, 900, work.bottom - 60, 96),
            // It becomes larger here.
            (work.right / 2, work.bottom / 2, 900, 620, 64),
        ] {
            let place = Placement {
                left,
                top,
                width,
                height,
                dpi,
                ..PLACE
            };
            assert!(window.place(place));
            let seen = seen(&window);
            assert!(
                seen.left >= work.left && seen.right <= work.right,
                "{seen:?}"
            );
            assert!(
                seen.top >= work.top && seen.bottom <= work.bottom,
                "{seen:?}"
            );
        }
        // The monitor can also go while the window waits in the background.
        // SAFETY: a plain call on a live window.
        unsafe { SetWindowPos(window.handle, None, 20_000, 100, 0, 0, SWP_NOSIZE) }.unwrap();
        window.contents.background.set(true);
        test.windows.show(Vec::new(), false);
        assert!(visible(&window));
        assert!(seen(&window).right <= work.right);

        // At the edges only the invisible borders are outside.
        let (side, below) = borders(96);
        let snapped = Placement {
            left: work.left - side,
            top: work.top,
            width: 900 + side,
            height: work.bottom - work.top + below,
            ..PLACE
        };
        assert!(window.place(snapped));
        assert_eq!(window.placement(), Some(snapped));
    }

    #[test]
    fn a_window_is_not_smaller_than_the_design_allows_nor_larger_than_the_screen() {
        let test = TestWindows::new("smallest", Prefs::default());
        let window = test.open(None);
        assert!(window.place(Placement {
            width: 100,
            height: 100,
            ..PLACE
        }));
        let client = window.client();
        assert_eq!((client.right, client.bottom), (720, 480));

        let work = monitor_of(window.handle).rcWork;
        let mut limits = MINMAXINFO::default();
        // SAFETY: the structure lives until the call returns.
        unsafe {
            let limits = LPARAM(&raw mut limits as isize);
            SendMessageW(window.handle, WM_GETMINMAXINFO, None, Some(limits));
        }
        let (side, below) = borders(96);
        assert_eq!(limits.ptMinTrackSize.x, 720 + 2 * side);
        // As on a small screen with a large scaling.
        let limit = smallest(960, work);
        assert_eq!(
            limit,
            POINT {
                x: work.right - work.left + 2 * borders(960).0,
                y: work.bottom - work.top + borders(960).1,
            }
        );
        assert_eq!(limits.ptMinTrackSize.y, 480 + below);
    }

    /// The page would otherwise be laid out twice, and the second time in view.
    #[test]
    fn a_window_that_will_be_maximised_has_that_size_before_it_appears() {
        let test = TestWindows::new("maximised", Prefs::default());
        let window = test.loading(Opening {
            saved: SavedWindow {
                placement: Some(Placement {
                    maximized: true,
                    ..PLACE
                }),
                session: None,
            },
            ..Opening::default()
        });
        let before = window.client();
        test.ready(&window);
        // SAFETY: a plain call.
        assert!(unsafe { IsZoomed(window.handle) }.as_bool());
        assert_eq!(window.client(), before);
        assert!(before.right > PLACE.width);
    }

    #[test]
    fn a_window_in_full_screen_keeps_its_place_from_before() {
        let test = TestWindows::new("full", Prefs::default());
        let window = test.open(None);
        assert!(window.place(PLACE));
        window.toggle_fullscreen();
        assert_ne!(area(&window).left, PLACE.left);
        assert_eq!(window.placement(), Some(PLACE));
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_place_that_is_gone_moves_into_view() {
        let work = rect(0, 0, 1280, 680);
        assert_eq!(fit(rect(100, 80, 900, 600), work), rect(100, 80, 900, 600));
        assert_eq!(
            fit(rect(2000, 80, 2800, 600), work),
            rect(480, 80, 1280, 600)
        );
        assert_eq!(fit(rect(-900, -50, 1500, 1200), work), work);
    }
}
