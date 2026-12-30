//! Pause, cancel, speed and progress of one operation.

use gf_contracts::ops::PauseReason;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::HashMap;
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
    skipped: AtomicU64,
    /// The drives with which the work began, by the roots that are shown, with their numbers.
    drives: Mutex<HashMap<String, Option<u64>>>,
}

#[derive(Default)]
struct Wish {
    /// Why, while it is paused.
    paused: Option<PauseReason>,
    /// What keeps the work itself from going on, also when the user has paused it since.
    trouble: Option<PauseReason>,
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
            skipped: AtomicU64::new(0),
            drives: Mutex::default(),
        }
    }

    /// Pauses for the user. What waits already for a reason of its own does not go on by itself
    /// any more.
    pub fn pause(&self) {
        self.lock().paused = Some(PauseReason::User);
        self.changed.notify_all();
    }

    /// The user wanted to go on, but the trouble is not over: says so again.
    pub fn stay(&self) {
        let mut wish = self.lock();
        if wish.paused.is_some() && wish.trouble.is_some() {
            wish.paused = wish.trouble.clone();
        }
    }

    pub fn resume(&self) {
        let mut wish = self.lock();
        (wish.paused, wish.trouble) = (None, None);
        drop(wish);
        self.changed.notify_all();
    }

    pub fn cancel(&self) {
        self.lock().cancelled = true;
        self.changed.notify_all();
    }

    pub fn is_paused(&self) -> bool {
        self.lock().paused.is_some()
    }

    /// Why it is paused, or was when it was cancelled.
    pub fn paused(&self) -> Option<PauseReason> {
        self.lock().paused.clone()
    }

    /// What the work waits for, or waited for when it was cancelled, whoever paused it.
    pub fn trouble(&self) -> Option<PauseReason> {
        self.lock().trouble.clone()
    }

    /// The number of the drive that `root` was at first. `number` finds it out.
    pub fn know_drive(&self, root: &str, number: impl FnOnce() -> Option<u64>) {
        let mut drives = self.drives();
        if !drives.contains_key(root) {
            drives.insert(root.to_owned(), number());
        }
    }

    pub fn drive(&self, root: &str) -> Option<u64> {
        self.drives().get(root).copied().flatten()
    }

    fn drives(&self) -> MutexGuard<'_, HashMap<String, Option<u64>>> {
        self.drives.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    /// Waits while the operation is paused.
    pub fn check(&self) -> Result<()> {
        self.wait(self.lock())
    }

    /// Pauses for a reason that is not up to the user, and waits until the operation goes on.
    /// Then the step that failed is made again. Fails with `cancelled` once it is cancelled.
    ///
    /// When several threads run into the same trouble, the first reason counts.
    pub fn halt(&self, reason: PauseReason) -> Result<()> {
        let mut wish = self.lock();
        let reason = wish.trouble.get_or_insert(reason).clone();
        wish.paused.get_or_insert(reason);
        self.wait(wish)
    }

    /// Waits for the given time while the connection is lost, and returns whether it still is.
    pub fn stays_lost(&self, limit: Duration) -> bool {
        let is_lost = |wish: &Wish| {
            matches!(wish.paused, Some(PauseReason::ConnectionLost { .. })) && !wish.cancelled
        };
        let (wish, _) = self
            .changed
            .wait_timeout_while(self.lock(), limit, |wish| is_lost(wish))
            .unwrap_or_else(|e| e.into_inner());
        is_lost(&wish)
    }

    fn wait(&self, wish: MutexGuard<'_, Wish>) -> Result<()> {
        let wish = self
            .changed
            .wait_while(wish, |wish| wish.paused.is_some() && !wish.cancelled)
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
        let Some(share) = self.speed.enter(bytes) else {
            return self.check();
        };
        loop {
            self.check()?;
            let wait = share.wait();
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

    /// Counts items that were left alone because the user wanted that. They are finished, too.
    pub fn skipped_items(&self, items: u64) {
        self.skipped.fetch_add(items, Ordering::Relaxed);
    }

    pub fn skipped(&self) -> u64 {
        self.skipped.load(Ordering::Relaxed)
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

/// One limit for all transfers together. Those that wait share it equally, so many small files
/// go on beside a large one.
#[derive(Default)]
pub struct Speed(Mutex<Budget>);

#[derive(Default)]
struct Budget {
    /// Bytes per second.
    limit: Option<f64>,
    at: Option<Instant>,
    /// Bytes that nobody needed yet.
    spare: f64,
    /// Bytes that were sent ahead of the limit, by the threads that wait for that.
    waiting: Vec<(u64, f64)>,
    last: u64,
}

/// What was not used for this time can be used later. Makes up for threads that wake up late.
const SPARE: Duration = Duration::from_millis(50);

impl Speed {
    pub fn limit(&self) -> Option<f64> {
        self.lock().limit
    }

    pub fn set_limit(&self, limit: Option<f64>) {
        let mut budget = self.lock();
        budget.settle(Instant::now());
        budget.limit = limit;
        budget.spare = 0.0;
    }

    /// `None` without a limit.
    fn enter(&self, bytes: u64) -> Option<Share<'_>> {
        let mut budget = self.lock();
        budget.limit?;
        let number = budget.enter(bytes, Instant::now());
        Some(Share {
            speed: self,
            number,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Budget> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Bytes for which a thread waits.
struct Share<'a> {
    speed: &'a Speed,
    number: u64,
}

impl Share<'_> {
    /// Time until these bytes are within the limit.
    fn wait(&self) -> Duration {
        self.speed.lock().wait(self.number, Instant::now())
    }
}

impl Drop for Share<'_> {
    fn drop(&mut self) {
        let mut budget = self.speed.lock();
        budget.waiting.retain(|(number, _)| *number != self.number);
    }
}

impl Budget {
    fn enter(&mut self, bytes: u64, now: Instant) -> u64 {
        self.last += 1;
        self.settle(now);
        self.waiting.push((self.last, bytes as f64));
        self.settle(now);
        self.last
    }

    fn wait(&mut self, number: u64, now: Instant) -> Duration {
        self.settle(now);
        let own = self.waiting.iter().find(|(other, _)| *other == number);
        let (Some(limit), Some((_, own))) = (self.limit, own) else {
            return Duration::ZERO;
        };
        // Until then each of the others gets as much, or all that it needs.
        let all: f64 = self.waiting.iter().map(|(_, need)| need.min(*own)).sum();
        Duration::try_from_secs_f64(all / limit).unwrap_or(Duration::MAX)
    }

    /// Hands out what has become free since the last time.
    fn settle(&mut self, now: Instant) {
        let before = self.at.replace(now).unwrap_or(now);
        let Some(limit) = self.limit else {
            return;
        };
        self.spare += limit * now.saturating_duration_since(before).as_secs_f64();
        loop {
            let open = self.waiting.iter().filter(|(_, need)| *need > 0.0).count();
            if open == 0 || self.spare <= 0.0 {
                break;
            }
            let share = self.spare / open as f64;
            let mut all = true;
            for (_, need) in &mut self.waiting {
                let paid = need.min(share);
                self.spare -= paid;
                *need -= paid;
                // Parts of a byte would make somebody wait for nothing.
                if *need < 1.0 {
                    *need = 0.0;
                } else {
                    all = false;
                }
            }
            if all || share < 1.0 {
                break;
            }
        }
        self.spare = self.spare.clamp(0.0, limit * SPARE.as_secs_f64());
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
            assert_eq!(result.is_err(), control.lock().cancelled);
            assert_eq!(control.bytes(), 5);
        }
    }

    #[test]
    fn whoever_pauses_what_waits_already_has_to_let_it_go_on() {
        let full = PauseReason::DiskFull {
            path: "D".into(),
            missing_bytes: 1.0,
        };
        let lost = PauseReason::ConnectionLost { path: "N".into() };
        for reason in [full.clone(), lost] {
            let control = control();
            let worker = control.clone();
            let halted = reason.clone();
            let thread = std::thread::spawn(move || worker.halt(halted));
            while !control.is_paused() {
                std::thread::yield_now();
            }
            assert_eq!(control.paused(), Some(reason.clone()));
            control.pause();
            assert_eq!(control.paused(), Some(PauseReason::User));
            assert!(!control.stays_lost(Duration::ZERO));
            assert_eq!(control.trouble(), Some(reason.clone()));
            control.stay();
            assert_eq!(control.paused(), Some(reason));
            control.resume();
            assert_eq!(thread.join().unwrap(), Ok(()));
            assert_eq!((control.paused(), control.trouble()), (None, None));
            control.stay();
            assert_eq!(control.paused(), None);
            control.cancel();
            let error = control.halt(full.clone()).unwrap_err();
            assert_eq!(error.code, ErrorCode::Cancelled);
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
                        control.moved(15_000).unwrap();
                    }
                });
            }
        });
        // 300 kB at 1 MB/s, less what may be used in advance.
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(240), "{took:?}");
    }

    /// Runs transfers with these sizes of a piece side by side, by a clock of its own on which
    /// every wake-up is late, and returns how many bytes each has sent after ten seconds.
    fn share(limit: f64, pieces: &[u64], late: Duration) -> Vec<u64> {
        let start = Instant::now();
        let mut budget = Budget {
            limit: Some(limit),
            ..Budget::default()
        };
        let mut transfers: Vec<_> = pieces
            .iter()
            .map(|piece| (*piece, None, start, 0))
            .collect();
        loop {
            let next = transfers.iter_mut().min_by_key(|(_, _, wakes, _)| *wakes);
            let (piece, number, wakes, sent) = next.unwrap();
            let now = *wakes;
            if now - start > Duration::from_secs(10) {
                return transfers.iter().map(|(_, _, _, sent)| *sent).collect();
            }
            let current = *number.get_or_insert_with(|| {
                *sent += *piece;
                budget.enter(*piece, now)
            });
            let wait = budget.wait(current, now);
            if wait.is_zero() {
                budget.waiting.retain(|(other, _)| *other != current);
                *number = None;
            } else {
                *wakes = now + wait.min(SLICE) + late;
            }
        }
    }

    #[test]
    fn the_limit_is_reached_although_threads_wake_up_late() {
        for (limit, piece) in [(100e6, 64 << 10), (100e6, 1 << 20), (1e6, 1 << 20)] {
            let sent = share(limit, &[piece], Duration::from_millis(5))[0] as f64;
            let wanted = limit * 10.0;
            // The last piece may be on its way.
            assert!(sent > wanted * 0.99, "{piece}: {sent}");
            assert!(sent < wanted * 1.01 + piece as f64, "{piece}: {sent}");
        }
    }

    #[test]
    fn small_files_go_on_beside_large_ones() {
        let sent = share(
            10e6,
            &[1 << 20, 1 << 20, 10_000],
            Duration::from_micros(100),
        );
        let all: u64 = sent.iter().sum();
        assert!((98_000_000..106_000_000).contains(&all), "{sent:?}");
        assert!(sent[2] > 25_000_000, "{sent:?}");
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
