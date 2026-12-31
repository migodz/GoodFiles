//! How a window begins, and when it appears.

use super::{Window, windows};
use crate::environment;
use crate::state::SavedWindow;
use crate::webview::WebView;
use gf_contracts::Event;
use gf_contracts::app::{EnvironmentChanged, WindowStateChanged};
use gf_runtime::perf;
use std::cell::Cell;
use std::path::PathBuf;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Default)]
pub struct Opening {
    pub saved: SavedWindow,
    pub folder: Option<PathBuf>,
    /// Appear without taking the keyboard from another window.
    pub quiet: bool,
}

/// Part of a window that follows its page.
#[derive(Default)]
pub struct Contents {
    pub folder: Option<PathBuf>,
    pub shown: Cell<bool>,
    pub quiet: Cell<bool>,
    maximized: Cell<bool>,
    /// The person moves the window or changes its size right now.
    pub moving: Cell<bool>,
    /// Counts up; the largest number is the window that was used last.
    pub used: Cell<u32>,
}

impl Contents {
    pub fn new(opening: Opening) -> Self {
        Self {
            folder: opening.folder,
            quiet: Cell::new(opening.quiet),
            maximized: Cell::new(opening.saved.placement.is_some_and(|p| p.maximized)),
            ..Self::default()
        }
    }
}

impl Window {
    /// The page has drawn itself, so its window appears.
    pub fn page_ready(&self) {
        if !self.contents.shown.get() {
            self.appear();
        }
    }

    pub fn appear(&self) {
        self.contents.shown.set(true);
        let quiet = self.contents.quiet.get();
        let how = match (self.contents.maximized.get(), quiet) {
            (true, _) => SW_SHOWMAXIMIZED,
            (false, true) => SW_SHOWNOACTIVATE,
            (false, false) => SW_SHOWNORMAL,
        };
        let windows = windows();
        let front = windows.as_ref().and_then(|windows| windows.last_used());
        let front = front.filter(|front| quiet && front.contents.shown.get());
        if let Some(wait) = &*self.wait.borrow() {
            wait.settle();
        }
        // SAFETY: plain calls on live windows.
        unsafe {
            let _ = ShowWindow(self.handle, how);
            if let Some(front) = front {
                // Behind the window in use. Windows activates a maximised one, so give it back.
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                let _ = SetWindowPos(self.handle, Some(front.handle), 0, 0, 0, 0, flags);
                if GetForegroundWindow() == self.handle {
                    let _ = SetForegroundWindow(front.handle);
                }
            } else {
                let _ = SetForegroundWindow(self.handle);
                self.with_view(WebView::focus);
            }
        }
        self.wait.take();
        perf::mark("window:shown");
        // They must not compete with this one while it starts.
        if let Some(windows) = windows {
            windows.open_rest();
        }
    }

    pub fn will_be_maximized(&self) -> bool {
        !self.contents.shown.get() && self.contents.maximized.get()
    }

    pub fn state(&self) -> WindowStateChanged {
        // SAFETY: plain calls on a live window.
        let (maximized, focused) = unsafe {
            (
                IsZoomed(self.handle).as_bool(),
                GetForegroundWindow() == self.handle,
            )
        };
        WindowStateChanged {
            maximized: maximized || self.will_be_maximized(),
            focused,
            fullscreen: self.before_fullscreen.borrow().is_some(),
        }
    }

    pub fn report_state(&self) {
        self.report(self.state());
    }

    pub fn report_environment(&self) {
        self.report(EnvironmentChanged {
            info: environment::info(),
        });
    }

    fn report(&self, event: impl Event) {
        if let Some(runtime) = windows().and_then(|windows| windows.runtime.get().cloned()) {
            let context = runtime.context().for_window(self.id);
            context.emit_to_window(event);
        }
    }
}
