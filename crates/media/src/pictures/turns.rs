//! Who may use the separate processes next, and who only waits for the same picture.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// How often a waiting request looks whether it was cancelled, which nothing announces.
const LOOK: Duration = Duration::from_millis(50);

/// Lets the latest request go first: the interface asks last for what is visible now.
pub struct Turns {
    queue: Mutex<Queue>,
    changed: Condvar,
}

struct Queue {
    free: usize,
    next: u64,
    /// When each request arrived, and its number.
    waiting: Vec<(f64, u64)>,
}

/// Permission to use one process until it is dropped.
pub struct Turn<'a>(&'a Turns);

impl Queue {
    /// Several may have arrived at the same time.
    fn latest(&self) -> Option<u64> {
        let later = |a: &&(f64, u64), b: &&(f64, u64)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        self.waiting.iter().max_by(later).map(|&(_, number)| number)
    }
}

impl Turns {
    pub fn new(at_once: usize) -> Self {
        Self {
            queue: Mutex::new(Queue {
                free: at_once,
                next: 0,
                waiting: vec![],
            }),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `arrived` is the time of the request, see `Context::arrived_ms`. `None` when `gone` says
    /// before the turn has come that nobody wants the result.
    pub fn take(&self, arrived: f64, gone: &dyn Fn() -> bool) -> Option<Turn<'_>> {
        let mut queue = self.lock();
        let number = queue.next;
        queue.next += 1;
        queue.waiting.push((arrived, number));
        loop {
            let leaves = gone();
            if leaves || queue.free > 0 && queue.latest() == Some(number) {
                queue.waiting.retain(|&(_, other)| other != number);
                queue.free -= usize::from(!leaves);
                // Another one may be the latest now.
                self.changed.notify_all();
                return (!leaves).then(|| Turn(self));
            }
            (queue, _) = self
                .changed
                .wait_timeout(queue, LOOK)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Makes everyone who waits ask whether the result is still wanted.
    pub fn look(&self) {
        // Holding the lock, so that nobody is between asking and waiting.
        let _queue = self.lock();
        self.changed.notify_all();
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.lock().free += 1;
        self.0.changed.notify_all();
    }
}

/// Work for the same key that is asked for while it runs is done once.
pub struct Flights<K, T>(Mutex<HashMap<K, Arc<Flight<T>>>>);

struct Flight<T> {
    result: Mutex<Landing<T>>,
    landed: Condvar,
}

enum Landing<T> {
    Flying,
    Landed(T),
    /// The one who worked gave up; somebody else may still want the result.
    GaveUp,
}

impl<K, T> Default for Flights<K, T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

/// Ends a flight also when the work panics.
struct Pilot<'a, K: Copy + Eq + Hash, T> {
    flights: &'a Flights<K, T>,
    key: K,
    flight: Arc<Flight<T>>,
    result: Option<T>,
}

impl<K: Copy + Eq + Hash, T> Drop for Pilot<'_, K, T> {
    fn drop(&mut self) {
        self.flights.lock().remove(&self.key);
        *self.flight.lock() = self.result.take().map_or(Landing::GaveUp, Landing::Landed);
        self.flight.landed.notify_all();
    }
}

impl<T> Flight<T> {
    fn lock(&self) -> MutexGuard<'_, Landing<T>> {
        self.result.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl<K, T> Flights<K, T> {
    fn lock(&self) -> MutexGuard<'_, HashMap<K, Arc<Flight<T>>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl<K: Copy + Eq + Hash, T: Clone> Flights<K, T> {
    /// Does the work, or waits for whoever does it. `work` returns `None` when it gave up
    /// because of `gone`.
    pub fn share(
        &self,
        key: K,
        gone: &dyn Fn() -> bool,
        work: &dyn Fn() -> Option<T>,
    ) -> Option<T> {
        while !gone() {
            let mut flights = self.lock();
            let Some(flight) = flights.get(&key).cloned() else {
                let flight = Arc::new(Flight {
                    result: Mutex::new(Landing::Flying),
                    landed: Condvar::new(),
                });
                flights.insert(key, flight.clone());
                drop(flights);
                let mut pilot = Pilot {
                    flights: self,
                    key,
                    flight,
                    result: None,
                };
                pilot.result = work();
                return pilot.result.clone();
            };
            drop(flights);
            let mut landing = flight.lock();
            while matches!(*landing, Landing::Flying) && !gone() {
                (landing, _) = flight
                    .landed
                    .wait_timeout(landing, LOOK)
                    .unwrap_or_else(|e| e.into_inner());
            }
            if let Landing::Landed(result) = &*landing {
                return Some(result.clone());
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;

    fn until(done: impl Fn() -> bool) {
        while !done() {
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn the_latest_request_goes_first_and_those_that_left_not_at_all() {
        let turns = Turns::new(1);
        let order = Mutex::new(vec![]);
        let left = AtomicBool::new(false);
        let first = turns.take(0.0, &|| false).unwrap();
        thread::scope(|scope| {
            // In another order than they arrived.
            for (waiting, number) in [2, 0, 4, 3, 1].into_iter().enumerate() {
                let (turns, order, left) = (&turns, &order, &left);
                scope.spawn(move || {
                    let gone = || number == 3 && left.load(Ordering::Relaxed);
                    match turns.take(f64::from(number), &gone) {
                        Some(_turn) => order.lock().unwrap().push(number),
                        None => order.lock().unwrap().push(100 + number),
                    }
                });
                until(|| turns.lock().waiting.len() == waiting + 1);
            }
            left.store(true, Ordering::Relaxed);
            turns.look();
            until(|| !order.lock().unwrap().is_empty());
            drop(first);
        });
        assert_eq!(*order.lock().unwrap(), [103, 4, 2, 1, 0]);
        assert_eq!(turns.lock().free, 1);
    }

    #[test]
    fn the_same_work_is_done_once() {
        let flights = Flights::<u32, u32>::default();
        let runs = AtomicUsize::new(0);
        let begun = AtomicUsize::new(0);
        let work = || {
            until(|| begun.load(Ordering::Relaxed) == 8);
            thread::sleep(Duration::from_millis(20));
            Some(runs.fetch_add(1, Ordering::Relaxed) as u32)
        };
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    begun.fetch_add(1, Ordering::Relaxed);
                    assert_eq!(flights.share(1, &|| false, &work), Some(0));
                });
            }
        });
        assert_eq!(runs.load(Ordering::Relaxed), 1);
        assert!(flights.lock().is_empty());
    }

    #[test]
    fn whoever_still_wants_the_result_takes_over() {
        let flights = Flights::<u32, u32>::default();
        let waits = AtomicBool::new(false);
        thread::scope(|scope| {
            let first = scope.spawn(|| {
                flights.share(1, &|| false, &|| {
                    until(|| waits.load(Ordering::Relaxed));
                    thread::sleep(Duration::from_millis(20));
                    None
                })
            });
            until(|| !flights.lock().is_empty());
            waits.store(true, Ordering::Relaxed);
            assert_eq!(flights.share(1, &|| false, &|| Some(9)), Some(9));
            assert_eq!(first.join().unwrap(), None);
        });
        // Also after a panic.
        let broken = thread::scope(|scope| {
            let work = scope.spawn(|| flights.share(1, &|| false, &|| panic!("broken")));
            work.join().is_err()
        });
        assert!(broken);
        assert_eq!(flights.share(1, &|| false, &|| Some(3)), Some(3));
        assert_eq!(flights.share(1, &|| true, &|| Some(3)), None);
    }
}
