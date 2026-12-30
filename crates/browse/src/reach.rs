//! Reaching for drives and shares, which may take long to answer or never do.

use gf_contracts::ErrorCode;
use gf_runtime::{Context, Result};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Threads at one place. More make no disk faster, and those that wait for a place that does
/// not answer stay as long as it does.
const PER_PLACE: usize = 8;

/// Longest time until the request of a window that has closed ends.
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// The drive or the share of a path. When it does not answer, nothing on it does.
pub fn place(path: &str) -> String {
    let path = path.replace('/', "\\").to_lowercase();
    let end = match path.strip_prefix("\\\\") {
        Some(share) => share.match_indices('\\').nth(1).map(|(at, _)| at + 2),
        None => path.find('\\'),
    };
    path[..end.unwrap_or(path.len())].to_owned()
}

/// Runs `work` on a thread of its own. When none can be started, `work` is dropped.
pub fn start(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    let thread = std::thread::Builder::new().name(name.into());
    let work = move || {
        #[cfg(windows)]
        crate::win::never_ask_for_a_disk();
        work();
    };
    thread.spawn(work).is_ok()
}

/// Counts the threads at each place.
#[derive(Clone, Default)]
pub struct Queue(Arc<Inner>);

#[derive(Default)]
struct Inner {
    busy: Mutex<HashMap<String, usize>>,
    freed: Condvar,
}

impl Inner {
    fn busy(&self) -> MutexGuard<'_, HashMap<String, usize>> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The right to reach for a place, as long as it lives.
pub struct Turn {
    queue: Queue,
    place: String,
}

impl Queue {
    /// Waits for a turn; `None` when there is none until `deadline`.
    pub fn turn(&self, place: &str, deadline: Instant) -> Option<Turn> {
        let mut busy = self.0.busy();
        loop {
            let count = busy.entry(place.to_owned()).or_default();
            if *count < PER_PLACE {
                *count += 1;
                return Some(Turn {
                    queue: self.clone(),
                    place: place.to_owned(),
                });
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            let (back, _) = self
                .0
                .freed
                .wait_timeout(busy, left)
                .unwrap_or_else(|e| e.into_inner());
            busy = back;
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut busy = self.queue.0.busy();
        if let Some(count) = busy.get_mut(&self.place) {
            *count -= 1;
            if *count == 0 {
                busy.remove(&self.place);
            }
        }
        self.queue.0.freed.notify_all();
    }
}

/// The next answer of threads that reach for places. `None` when there is none until
/// `deadline` or no thread is left; an error when the window has closed.
pub fn answer<T>(context: &Context, answers: &Receiver<T>, deadline: Instant) -> Result<Option<T>> {
    loop {
        if context.window_closed() {
            return Err(ErrorCode::Cancelled.into());
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match answers.recv_timeout(left.min(LOOK_EVERY)) {
            Ok(answer) => return Ok(Some(answer)),
            Err(RecvTimeoutError::Timeout) if left > LOOK_EVERY => {}
            Err(_) => return Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_has_a_limited_number_of_threads() {
        let queue = Queue::default();
        let soon = || Instant::now() + Duration::from_millis(20);
        let mut turns: Vec<Turn> = (0..PER_PLACE)
            .map(|_| queue.turn("a", soon()).unwrap())
            .collect();
        let start = Instant::now();
        assert!(queue.turn("a", soon()).is_none());
        assert!(start.elapsed() >= Duration::from_millis(20));
        assert!(queue.turn("b", soon()).is_some());
        let next = {
            let queue = queue.clone();
            let deadline = Instant::now() + Duration::from_secs(10);
            std::thread::spawn(move || queue.turn("a", deadline).is_some())
        };
        turns.pop();
        assert!(next.join().unwrap());
        turns.clear();
        assert!(queue.0.busy().is_empty());
    }

    #[test]
    fn a_place_is_a_drive_or_a_share() {
        for (path, expected) in [
            ("C:\\a\\b", "c:"),
            ("c:/", "c:"),
            ("C:", "c:"),
            ("\\\\NAS\\studio\\a", "\\\\nas\\studio"),
            ("//nas/studio", "\\\\nas\\studio"),
            ("\\\\nas\\", "\\\\nas\\"),
            ("/home/a", ""),
        ] {
            assert_eq!(place(path), expected, "{path}");
        }
    }

    /// Otherwise reading an empty card reader opens a dialog of Windows.
    #[cfg(windows)]
    #[test]
    fn a_drive_without_a_disk_opens_no_dialog() {
        use windows::Win32::System::Diagnostics::Debug::{
            GetThreadErrorMode, SEM_FAILCRITICALERRORS,
        };
        let (send, mode) = std::sync::mpsc::channel();
        assert!(start("test", move || {
            // SAFETY: no arguments.
            let _ = send.send(unsafe { GetThreadErrorMode() });
        }));
        assert_ne!(mode.recv().unwrap() & SEM_FAILCRITICALERRORS.0, 0);
    }
}
