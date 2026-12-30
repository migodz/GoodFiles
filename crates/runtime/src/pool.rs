use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

type Job = Box<dyn FnOnce() + Send>;

const IDLE: Duration = Duration::from_secs(10);

/// Threads for commands. Commands may block, for example on a slow network drive or an open
/// dialog, so a job never waits for another one: without an idle thread a new one starts.
#[derive(Clone, Default)]
pub struct Pool(Arc<Inner>);

#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Job>,
    idle: usize,
}

impl Pool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn run(&self, job: impl FnOnce() + Send + 'static) {
        let mut state = self.0.lock();
        state.jobs.push_back(Box::new(job));
        if state.idle >= state.jobs.len() {
            drop(state);
            self.0.wake.notify_one();
            return;
        }
        drop(state);
        let inner = self.0.clone();
        let started = std::thread::Builder::new()
            .name("command".into())
            .spawn(move || inner.work());
        if started.is_err() {
            // Out of threads: the job stays queued for one that finishes.
            self.0.wake.notify_one();
        }
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn work(&self) {
        let mut state = self.lock();
        loop {
            if let Some(job) = state.jobs.pop_front() {
                drop(state);
                let _ = catch_unwind(AssertUnwindSafe(job));
                state = self.lock();
                continue;
            }
            state.idle += 1;
            let (back, waited) = self
                .wake
                .wait_timeout(state, IDLE)
                .unwrap_or_else(|e| e.into_inner());
            state = back;
            state.idle -= 1;
            if waited.timed_out() && state.jobs.is_empty() {
                return;
            }
        }
    }
}

/// Runs jobs on a pool in lanes. The jobs of one lane start in the order given, and at most
/// `width` of them run at the same time; lanes do not wait for each other.
pub(crate) struct Lanes<K> {
    pool: Pool,
    width: usize,
    shared: Arc<Shared<K>>,
}

struct Shared<K> {
    /// Lanes that have work.
    busy: Mutex<HashMap<K, Lane>>,
    idle: Condvar,
}

struct Lane {
    running: usize,
    waiting: VecDeque<Job>,
}

impl<K: Copy + Eq + Hash + Send + 'static> Lanes<K> {
    pub fn new(pool: Pool, width: usize) -> Self {
        Self {
            pool,
            width,
            shared: Arc::new(Shared {
                busy: Mutex::default(),
                idle: Condvar::new(),
            }),
        }
    }

    pub fn run(&self, key: K, job: impl FnOnce() + Send + 'static) {
        let mut busy = self.shared.lock();
        let lane = busy.entry(key).or_insert(Lane {
            running: 0,
            waiting: VecDeque::new(),
        });
        lane.waiting.push_back(Box::new(job));
        if lane.running == self.width {
            return;
        }
        lane.running += 1;
        drop(busy);
        let shared = self.shared.clone();
        self.pool.run(move || shared.work(key));
    }

    /// Waits until no lane has work. Returns whether that happened in time.
    pub fn wait(&self, limit: Duration) -> bool {
        let busy = self.shared.lock();
        let (busy, _) = self
            .shared
            .idle
            .wait_timeout_while(busy, limit, |busy| !busy.is_empty())
            .unwrap_or_else(|e| e.into_inner());
        busy.is_empty()
    }
}

impl<K: Copy + Eq + Hash> Shared<K> {
    fn lock(&self) -> MutexGuard<'_, HashMap<K, Lane>> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn work(&self, key: K) {
        while let Some(job) = self.next(key) {
            let _ = catch_unwind(AssertUnwindSafe(job));
        }
    }

    fn next(&self, key: K) -> Option<Job> {
        let mut busy = self.lock();
        let Entry::Occupied(mut lane) = busy.entry(key) else {
            return None;
        };
        let job = lane.get_mut().waiting.pop_front();
        if job.is_none() {
            lane.get_mut().running -= 1;
            if lane.get().running == 0 {
                lane.remove();
                if busy.is_empty() {
                    self.idle.notify_all();
                }
            }
        }
        job
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const LONG: Duration = Duration::from_secs(5);

    /// Waits until the only thread of a pool has nothing to do.
    fn rest(pool: &Pool) {
        let deadline = std::time::Instant::now() + LONG;
        loop {
            let state = pool.0.lock();
            if state.idle == 1 && state.jobs.is_empty() {
                return;
            }
            drop(state);
            assert!(std::time::Instant::now() < deadline, "no idle thread");
            std::thread::yield_now();
        }
    }

    #[test]
    fn jobs_beyond_the_idle_threads_get_threads_of_their_own() {
        let pool = Pool::new();
        // One idle thread.
        let (done, finished) = mpsc::channel();
        pool.run(move || done.send(()).unwrap());
        finished.recv_timeout(LONG).unwrap();
        rest(&pool);
        // Each job waits for the other, so one thread cannot do both.
        let both = Arc::new(std::sync::Barrier::new(2));
        let (done, finished) = mpsc::channel();
        for _ in 0..2 {
            let (both, done) = (both.clone(), done.clone());
            pool.run(move || {
                both.wait();
                done.send(()).unwrap();
            });
        }
        for _ in 0..2 {
            finished.recv_timeout(LONG).unwrap();
        }
    }

    #[test]
    fn a_job_that_panics_leaves_its_thread_usable() {
        let pool = Pool::new();
        let (done, finished) = mpsc::channel();
        let threads = || {
            let done = done.clone();
            move || done.send(std::thread::current().id()).unwrap()
        };
        pool.run(threads());
        let first = finished.recv_timeout(LONG).unwrap();
        rest(&pool);
        pool.run(|| panic!("one failing job"));
        rest(&pool);
        pool.run(threads());
        assert_eq!(finished.recv_timeout(LONG).unwrap(), first);
    }

    #[test]
    fn a_lane_keeps_the_order_and_never_waits_for_another_lane() {
        let lanes = Lanes::new(Pool::new(), 1);
        let (release, blocked) = mpsc::channel::<()>();
        lanes.run(0, move || {
            let _ = blocked.recv();
        });
        let seen = Arc::new(Mutex::new(vec![]));
        for i in 0..200 {
            let seen = seen.clone();
            lanes.run(1, move || {
                seen.lock().unwrap().push(i);
                assert_ne!(i, 3, "one failing job");
            });
        }
        assert!(!lanes.wait(Duration::from_millis(50)), "lane 0 is blocked");
        drop(release);
        assert!(lanes.wait(LONG));
        assert!(
            seen.lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .copied()
                .eq(0..200)
        );
    }

    #[test]
    fn a_lane_runs_no_more_jobs_at_once_than_its_width() {
        let lanes = Lanes::new(Pool::new(), 3);
        let counts = Arc::new(Mutex::new((0, 0)));
        for _ in 0..30 {
            let counts = counts.clone();
            lanes.run((), move || {
                let now = {
                    let mut counts = counts.lock().unwrap();
                    counts.0 += 1;
                    counts.1 = counts.0.max(counts.1);
                    counts.0
                };
                assert!(now <= 3);
                std::thread::sleep(Duration::from_millis(2));
                counts.lock().unwrap().0 -= 1;
            });
        }
        assert!(lanes.wait(LONG));
        assert_eq!(*counts.lock().unwrap(), (0, 3));
    }

    #[test]
    fn blocked_jobs_do_not_hold_up_others() {
        let pool = Pool::new();
        let (release, blocked) = mpsc::channel::<()>();
        let blocked = Arc::new(Mutex::new(blocked));
        for _ in 0..50 {
            let blocked = blocked.clone();
            pool.run(move || {
                let _ = blocked.lock().unwrap().recv();
            });
        }
        let (done, finished) = mpsc::channel();
        for i in 0..200 {
            let done = done.clone();
            pool.run(move || {
                assert_ne!(i, 3, "one failing job");
                done.send(i).unwrap();
            });
        }
        let mut seen: Vec<i32> = (0..199)
            .map(|_| finished.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        seen.sort_unstable();
        assert_eq!(seen.len(), 199);
        drop(release);
    }
}
