//! Pause, cancel, speed and progress of one operation.

use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Shared by the threads that work on an operation and the commands that steer it.
///
/// Every piece of work calls [`Control::check`] between two steps and [`Control::moved`] for
/// the bytes it transferred. Both wait while the operation is paused and fail with `cancelled`
/// once it is cancelled, so a step never lasts longer than a few megabytes of data.
pub struct Control {
    wish: Mutex<Wish>,
    changed: Condvar,
    speed: Arc<Speed>,
    bytes: AtomicU64,
    items: AtomicU64,
}

#[derive(Default)]
struct Wish {
    paused: bool,
    cancelled: bool,
}

/// How long a slowed transfer waits before it looks at the speed limit again.
const SLICE: Duration = Duration::from_millis(100);

impl Control {
    pub fn new(speed: Arc<Speed>) -> Self {
        Self {
            wish: Mutex::default(),
            changed: Condvar::new(),
            speed,
            bytes: AtomicU64::new(0),
            items: AtomicU64::new(0),
        }
    }

    pub fn pause(&self) {
        self.lock().paused = true;
    }

    pub fn resume(&self) {
        self.lock().paused = false;
        self.changed.notify_all();
    }

    pub fn cancel(&self) {
        self.lock().cancelled = true;
        self.changed.notify_all();
    }

    pub fn is_paused(&self) -> bool {
        self.lock().paused
    }

    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    /// Waits while the operation is paused.
    pub fn check(&self) -> Result<()> {
        let wish = self
            .changed
            .wait_while(self.lock(), |wish| wish.paused && !wish.cancelled)
            .unwrap_or_else(|e| e.into_inner());
        if wish.cancelled {
            Err(ErrorInfo::new(ErrorCode::Cancelled))
        } else {
            Ok(())
        }
    }

    /// Counts bytes that were transferred, and waits as long as the speed limit asks for.
    pub fn moved(&self, bytes: u64) -> Result<()> {
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        self.speed.add(bytes);
        loop {
            self.check()?;
            let wait = self.speed.wait();
            if wait.is_zero() {
                return Ok(());
            }
            // Wakes at once when the operation is cancelled.
            let _ = self
                .changed
                .wait_timeout_while(self.lock(), wait.min(SLICE), |wish| !wish.cancelled);
        }
    }

    /// Takes back bytes of a file that has to be transferred again or was given up.
    pub fn forget(&self, bytes: u64) {
        self.bytes.fetch_sub(bytes, Ordering::Relaxed);
    }

    pub fn finished_item(&self) {
        self.items.fetch_add(1, Ordering::Relaxed);
    }

    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    pub fn items(&self) -> u64 {
        self.items.load(Ordering::Relaxed)
    }

    fn lock(&self) -> MutexGuard<'_, Wish> {
        self.wish.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// One limit for all transfers together.
#[derive(Default)]
pub struct Speed(Mutex<Budget>);

#[derive(Default)]
struct Budget {
    /// Bytes per second.
    limit: Option<f64>,
    /// Bytes sent ahead of the limit, at the time `at`.
    ahead: f64,
    at: Option<Instant>,
}

impl Speed {
    pub fn limit(&self) -> Option<f64> {
        self.lock().limit
    }

    pub fn set_limit(&self, limit: Option<f64>) {
        *self.lock() = Budget {
            limit,
            ..Budget::default()
        };
    }

    fn add(&self, bytes: u64) {
        let mut budget = self.lock();
        if budget.limit.is_some() {
            budget.settle();
            budget.ahead += bytes as f64;
        }
    }

    /// Time until the transfers are within the limit.
    fn wait(&self) -> Duration {
        let mut budget = self.lock();
        budget.settle();
        match budget.limit {
            Some(limit) if budget.ahead > 0.0 => {
                Duration::try_from_secs_f64(budget.ahead / limit).unwrap_or(Duration::MAX)
            }
            _ => Duration::ZERO,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Budget> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Budget {
    fn settle(&mut self) {
        let now = Instant::now();
        let passed = self.at.replace(now).map_or(Duration::ZERO, |at| now - at);
        self.ahead = (self.ahead - self.limit.unwrap_or(0.0) * passed.as_secs_f64()).max(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn control() -> Arc<Control> {
        Arc::new(Control::new(Arc::default()))
    }

    #[test]
    fn paused_work_waits_and_goes_on_or_ends() {
        for end in [Control::resume, Control::cancel] {
            let control = control();
            control.pause();
            let (send, receive) = mpsc::channel();
            let worker = control.clone();
            std::thread::spawn(move || send.send(worker.moved(5)).unwrap());
            let early = receive.recv_timeout(Duration::from_millis(50));
            assert!(early.is_err(), "still paused");
            end(&control);
            let result = receive.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(result.is_err(), control.is_cancelled());
            assert_eq!(control.bytes(), 5);
        }
    }

    #[test]
    fn the_limit_holds_for_all_transfers_together() {
        let speed = Arc::new(Speed::default());
        speed.set_limit(Some(1_000_000.0));
        let start = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..2 {
                let control = Control::new(speed.clone());
                scope.spawn(move || {
                    for _ in 0..10 {
                        control.moved(10_000).unwrap();
                    }
                });
            }
        });
        // 200 kB at 1 MB/s; the last piece is sent before its wait ends.
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(180), "{took:?}");
    }

    #[test]
    fn a_slowed_transfer_can_be_cancelled_and_a_lifted_limit_counts_at_once() {
        for lift in [true, false] {
            let speed = Arc::new(Speed::default());
            speed.set_limit(Some(1.0));
            let control = Arc::new(Control::new(speed.clone()));
            let (send, receive) = mpsc::channel();
            let worker = control.clone();
            std::thread::spawn(move || send.send(worker.moved(1_000_000)).unwrap());
            assert!(receive.recv_timeout(Duration::from_millis(50)).is_err());
            if lift {
                speed.set_limit(None);
            } else {
                control.cancel();
            }
            let result = receive.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(result.is_ok(), lift);
        }
    }
}
