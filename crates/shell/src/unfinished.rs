//! Work that Windows does inside this process for the person and that its end would cut off.

use crate::images;
use gf_runtime::{NativeWindow, Result};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

type Watcher = Box<dyn Fn(bool) + Send>;

struct Work {
    running: usize,
    watcher: Option<Watcher>,
}

static WORK: Mutex<Work> = Mutex::new(Work {
    running: 0,
    watcher: None,
});

fn work() -> MutexGuard<'static, Work> {
    WORK.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Work {
    fn changed(&mut self, by: isize) {
        let before = self.running > 0;
        self.running = self.running.saturating_add_signed(by);
        let now = self.running > 0;
        if let Some(watcher) = self.watcher.as_ref().filter(|_| before != now) {
            watcher(now);
        }
    }
}

/// Calls `watcher` with `true` before a drive can be formatted, and with `false` when no window
/// for that is open any more. In this order, on threads without a window; it must not wait for
/// anything. The application has to go on in the meantime: the drive would be left without a
/// file system.
pub fn watch_unfinished(watcher: impl Fn(bool) + Send + 'static) {
    let mut work = work();
    if work.running > 0 {
        watcher(true);
    }
    work.watcher = Some(Box::new(watcher));
}

/// Counts from its creation until it is dropped.
struct Running;

impl Running {
    fn begin() -> Self {
        work().changed(1);
        Self
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        work().changed(-1);
    }
}

/// `images::format`, whose window counts as unfinished work until it closes.
pub(crate) fn format(owner: NativeWindow, path: &Path) -> Result<()> {
    during(|| images::format(owner, path), images::wait_for_formats)
}

/// `begin` returns at once, and `end` when what it has begun is over.
fn during(begin: impl FnOnce() -> Result<()>, end: impl FnOnce() + Send + 'static) -> Result<()> {
    let running = Running::begin();
    begin()?;
    std::thread::spawn(move || {
        end();
        drop(running);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::ErrorCode;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    /// One test, because all work of the process counts together.
    #[test]
    fn the_application_hears_when_work_begins_and_when_all_of_it_is_over() {
        let (tell, heard) = channel();
        watch_unfinished(move |running| {
            let _ = tell.send(running);
        });
        let next = |heard: &Receiver<bool>| heard.recv_timeout(Duration::from_secs(10));
        let quiet = |heard: &Receiver<bool>| heard.try_recv().is_err();

        let (close_first, first) = channel::<()>();
        let (close_second, second) = channel::<()>();
        // Counted before anything can be formatted.
        let begin = || {
            assert_eq!(next(&heard), Ok(true));
            Ok(())
        };
        during(begin, move || {
            let _ = first.recv();
        })
        .unwrap();
        during(
            || Ok(()),
            move || {
                let _ = second.recv();
            },
        )
        .unwrap();
        drop(close_first);
        std::thread::sleep(Duration::from_millis(50));
        assert!(quiet(&heard));
        // Who asks late learns what runs.
        let (tell, late) = channel();
        watch_unfinished(move |running| {
            let _ = tell.send(running);
        });
        assert_eq!(next(&late), Ok(true));
        drop(close_second);
        assert_eq!(next(&late), Ok(false));

        // Nothing has begun, so nothing is left.
        let failed = during(|| Err(ErrorCode::InvalidRequest.into()), || {});
        assert_eq!(failed.unwrap_err().code, ErrorCode::InvalidRequest);
        assert_eq!((next(&late), next(&late)), (Ok(true), Ok(false)));
        assert!(quiet(&late));
    }
}
