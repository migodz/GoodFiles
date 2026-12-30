//! Timing marks. Names and budgets are listed in docs/architecture/performance.md.

use gf_contracts::app::PerfMark;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static MARKS: Mutex<Vec<PerfMark>> = Mutex::new(Vec::new());
static KEPT: AtomicBool = AtomicBool::new(false);
const LIMIT: usize = 100_000;

/// Sets the origin of all marks. Call first thing in `main`.
pub fn start_clock() {
    START.get_or_init(Instant::now);
}

/// Keeps marks from now on. Without this call every mark is dropped, because nothing reads them.
pub fn keep() {
    KEPT.store(true, Ordering::Relaxed);
}

pub fn kept() -> bool {
    KEPT.load(Ordering::Relaxed)
}

pub fn now_ms() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1e3
}

pub fn record(mark: PerfMark) {
    if !kept() {
        return;
    }
    let mut marks = MARKS.lock().unwrap_or_else(|e| e.into_inner());
    if marks.len() < LIMIT {
        marks.push(mark);
    }
}

pub fn mark(name: &str) {
    record(PerfMark {
        name: name.to_owned(),
        at_ms: now_ms(),
        duration_ms: None,
    });
}

/// Records how long it lives.
pub struct Span {
    name: &'static str,
    start: f64,
}

pub fn span(name: &'static str) -> Span {
    Span {
        name,
        start: now_ms(),
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let duration = now_ms() - self.start;
        record(PerfMark {
            name: self.name.to_owned(),
            at_ms: self.start,
            duration_ms: Some(duration),
        });
    }
}

/// Removes and returns every mark recorded so far.
pub fn take() -> Vec<PerfMark> {
    std::mem::take(&mut *MARKS.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_kept_only_on_request() {
        let ours = || take().iter().any(|mark| mark.name == "test:kept");
        mark("test:kept");
        assert!(!ours());
        keep();
        mark("test:kept");
        assert!(ours());
    }
}
