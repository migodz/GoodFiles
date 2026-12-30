//! Pictures that left the screen before they were answered.

use super::ORIGIN;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

/// A request that waits longer than this is answered although nobody wants it any more.
const KEPT_MS: f64 = 60_000.0;

/// Addresses with the time at which the interface gave them up. Requests wait in the runtime
/// before they reach this module, so most releases arrive before the request is seen.
#[derive(Default)]
pub struct Released(Mutex<Table>);

#[derive(Default)]
struct Table {
    times: HashMap<Box<str>, f64>,
    /// Look for old ones when there are this many.
    prune_at: usize,
}

impl Released {
    fn lock(&self) -> MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn add(&self, urls: &[String], now: f64) {
        let mut table = self.lock();
        for url in urls {
            if let Some(address) = url.strip_prefix(ORIGIN) {
                table.times.insert(address.into(), now);
            }
        }
        if table.times.len() >= table.prune_at {
            table.times.retain(|_, time| now - *time < KEPT_MS);
            table.prune_at = (table.times.len() * 2).max(1000);
        }
    }

    /// Whether the interface gave up the request that arrived at this time. One that arrived
    /// later asks anew. The runtime begins requests in the order of their arrival, so with it
    /// the release has done its work.
    pub fn holds(&self, address: &str, arrived: f64) -> bool {
        let mut table = self.lock();
        match table.times.get(address) {
            Some(&released) if arrived < released => true,
            Some(_) => {
                table.times.remove(address);
                false
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_requests_from_before_the_release_are_given_up() {
        let released = Released::default();
        released.add(
            &[format!("{ORIGIN}/a?w=1"), "https://other/b".into()],
            100.0,
        );
        assert!(released.holds("/a?w=1", 99.0));
        assert!(!released.holds("/a?w=2", 99.0));
        assert!(!released.holds("/b", 99.0));
        assert!(!released.holds("/a?w=1", 101.0));
        assert!(released.lock().times.is_empty());
    }

    #[test]
    fn old_releases_are_forgotten() {
        let released = Released::default();
        for time in 0..200_u32 {
            let urls: Vec<_> = (0..100).map(|i| format!("{ORIGIN}/{time}-{i}")).collect();
            released.add(&urls, f64::from(time) * 1000.0);
        }
        assert!(released.lock().times.len() <= 2 * 60 * 100 + 100);
    }
}
