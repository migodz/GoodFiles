//! How other threads tell the window something. They never touch the window itself.

use super::folder::Layers;
use super::work::{Problem, Start, Step};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// There is something in the inbox.
pub const WM_NEWS: u32 = WM_APP + 1;

/// What other threads tell the window.
#[derive(Default)]
pub struct Inbox {
    pub progress: Option<(Step, Option<f32>)>,
    /// What this program would do.
    pub started: Option<std::result::Result<Start, Problem>>,
    pub layers: Option<Layers>,
    pub result: Option<std::result::Result<(), Problem>>,
    /// Where the application goes after the person has chosen a folder.
    pub folder: Option<PathBuf>,
    pub opened: Option<std::io::Result<()>>,
    /// A message is on its way.
    posted: bool,
    /// The last report that the window heard of.
    told: Option<(Step, Instant)>,
}

/// The window as other threads may use it: only for posting.
#[derive(Clone)]
pub struct Mailbox {
    inbox: Arc<Mutex<Inbox>>,
    window: isize,
}

impl Mailbox {
    pub fn new(window: HWND) -> Self {
        Self {
            inbox: Arc::default(),
            window: window.0 as isize,
        }
    }

    /// For the work, however often it reports.
    pub fn report(&self, step: Step, done: Option<f32>) {
        // The bar takes longer than this to follow, so more would only cost time.
        const PAUSE: Duration = Duration::from_millis(50);
        let mut inbox = lock(&self.inbox);
        inbox.progress = Some((step, done));
        let ends = done.is_some_and(|done| done >= 1.0);
        let soon = |(told, at): (Step, Instant)| told == step && !ends && at.elapsed() < PAUSE;
        if !inbox.told.is_some_and(soon) {
            inbox.told = Some((step, Instant::now()));
            self.post(&mut inbox);
        }
    }

    pub fn put(&self, change: impl FnOnce(&mut Inbox)) {
        let mut inbox = lock(&self.inbox);
        change(&mut inbox);
        self.post(&mut inbox);
    }

    /// Takes everything out.
    pub fn take(&self) -> Inbox {
        let mut inbox = lock(&self.inbox);
        let told = inbox.told;
        std::mem::replace(
            &mut *inbox,
            Inbox {
                told,
                ..Inbox::default()
            },
        )
    }

    fn post(&self, inbox: &mut Inbox) {
        if !inbox.posted {
            // SAFETY: posts a message; a window that is gone makes it fail.
            let posted = unsafe {
                PostMessageW(
                    Some(HWND(self.window as *mut _)),
                    WM_NEWS,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
            inbox.posted = posted.is_ok();
        }
    }
}

fn lock(inbox: &Mutex<Inbox>) -> MutexGuard<'_, Inbox> {
    inbox.lock().unwrap_or_else(PoisonError::into_inner)
}
