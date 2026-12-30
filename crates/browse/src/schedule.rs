//! Decides when open listings look at the disk again.

use crate::lock;
use gf_contracts::ListingId;
use gf_runtime::Pool;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Runs the work of each listing when it is due, at most once at a time. Work can block, for
/// example on a network drive, without holding up other listings. While nothing is due later
/// there is no thread that waits.
#[derive(Clone, Default)]
pub struct Schedule(Arc<Inner>);

#[derive(Default)]
struct Inner {
    pool: Pool,
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    jobs: HashMap<ListingId, Job>,
    /// A thread waits for the next job that is due.
    waiting: bool,
}

type Work = Arc<dyn Fn() -> Option<Next> + Send + Sync>;

struct Job {
    work: Work,
    due: Option<Instant>,
    /// When the last run allows another one.
    ready: Instant,
    busy: bool,
}

/// What follows after a run.
pub struct Next {
    /// The shortest time until another run, whatever happens.
    pub pause: Duration,
    /// Time until another run when nothing happens.
    pub again: Option<Duration>,
}

impl Schedule {
    /// Work that answers `None` is not run again.
    pub fn add(&self, id: ListingId, work: impl Fn() -> Option<Next> + Send + Sync + 'static) {
        let job = Job {
            work: Arc::new(work),
            due: None,
            ready: Instant::now(),
            busy: false,
        };
        lock(&self.0.state).jobs.insert(id, job);
    }

    pub fn remove(&self, id: ListingId) {
        lock(&self.0.state).jobs.remove(&id);
    }

    /// Runs the work after this time, or earlier when that was asked for before.
    pub fn after(&self, id: ListingId, time: Duration) {
        let mut state = lock(&self.0.state);
        if let Some(job) = state.jobs.get_mut(&id) {
            job.expect(time);
            self.0.watch_the_clock(&mut state);
        }
    }
}

impl Job {
    fn expect(&mut self, after: Duration) {
        let due = Instant::now() + after;
        self.due = Some(self.due.map_or(due, |before| before.min(due)));
    }
}

impl Inner {
    fn watch_the_clock(self: &Arc<Self>, state: &mut State) {
        if state.waiting {
            self.wake.notify_one();
        } else {
            state.waiting = true;
            let this = self.clone();
            self.pool.run(move || this.wait());
        }
    }

    fn wait(self: Arc<Self>) {
        let mut state = lock(&self.state);
        loop {
            let now = Instant::now();
            let mut next: Option<Instant> = None;
            for (&id, job) in &mut state.jobs {
                let Some(due) = job.due.filter(|_| !job.busy) else {
                    continue;
                };
                let due = due.max(job.ready);
                if due > now {
                    next = Some(next.map_or(due, |other| other.min(due)));
                    continue;
                }
                job.due = None;
                job.busy = true;
                let (this, work) = (self.clone(), job.work.clone());
                self.pool.run(move || this.run(id, &work));
            }
            let Some(next) = next else {
                state.waiting = false;
                return;
            };
            let waited = self.wake.wait_timeout(state, next - now);
            state = waited.unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    fn run(self: Arc<Self>, id: ListingId, work: &Work) {
        // Work that fails is tried again, but not at once.
        const FAILED: Next = Next {
            pause: Duration::from_secs(1),
            again: Some(Duration::from_secs(5)),
        };
        let next = catch_unwind(AssertUnwindSafe(|| work())).unwrap_or(Some(FAILED));
        let mut state = lock(&self.state);
        let Some(next) = next else {
            state.jobs.remove(&id);
            return;
        };
        if let Some(job) = state.jobs.get_mut(&id) {
            job.busy = false;
            job.ready = Instant::now() + next.pause;
            if let Some(again) = next.again {
                job.expect(again);
            }
            if job.due.is_some() {
                self.watch_the_clock(&mut state);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const LONG: Duration = Duration::from_secs(10);

    #[test]
    fn work_that_blocks_holds_up_only_itself_and_is_paced() {
        let schedule = Schedule::default();
        let (release, blocked) = mpsc::channel::<()>();
        let blocked = Mutex::new(blocked);
        schedule.add(ListingId(1), move || {
            let _ = blocked.lock().unwrap().recv();
            None
        });
        let (ran, runs) = mpsc::channel();
        let pause = Duration::from_millis(100);
        schedule.add(ListingId(2), move || {
            let _ = ran.send(Instant::now());
            Some(Next { pause, again: None })
        });
        schedule.after(ListingId(1), Duration::ZERO);
        schedule.after(ListingId(2), Duration::ZERO);
        let first = runs.recv_timeout(LONG).unwrap();
        // Many requests during the pause are one run after it.
        for _ in 0..100 {
            schedule.after(ListingId(2), Duration::ZERO);
        }
        assert!(runs.recv_timeout(LONG).unwrap() >= first + pause);
        assert!(runs.recv_timeout(pause * 3).is_err());
        drop(release);
    }

    #[test]
    fn work_comes_back_by_itself_until_it_ends_or_is_removed() {
        let schedule = Schedule::default();
        let (ran, runs) = mpsc::channel();
        for id in [1, 2] {
            let ran = ran.clone();
            let left = Mutex::new(3);
            schedule.add(ListingId(id), move || {
                ran.send(id).unwrap();
                *left.lock().unwrap() -= 1;
                (*left.lock().unwrap() > 0).then_some(Next {
                    pause: Duration::ZERO,
                    again: Some(Duration::from_millis(5)),
                })
            });
        }
        schedule.after(ListingId(1), Duration::ZERO);
        for _ in 0..3 {
            assert_eq!(runs.recv_timeout(LONG).unwrap(), 1);
        }
        schedule.after(ListingId(2), Duration::from_millis(500));
        schedule.remove(ListingId(2));
        schedule.after(ListingId(1), Duration::ZERO);
        assert!(runs.recv_timeout(Duration::from_millis(700)).is_err());
        assert!(lock(&schedule.0.state).jobs.is_empty());
    }
}
