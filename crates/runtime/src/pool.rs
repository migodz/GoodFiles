use std::collections::VecDeque;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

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
