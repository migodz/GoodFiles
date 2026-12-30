//! What an operation tells while it runs: how far it is, and what it changed.

use super::{Out, Shared, Task};
use crate::control::Control;
use crate::names::key;
use crate::paths::shown;
use crate::transfer::{Conflicts, Found, Phase, Watch};
use gf_contracts::TaskId;
use gf_contracts::ops::{
    ChecksumAlgorithm, Checksums, Conflict, Difference, Differences, FileChecksum, ItemsChanged,
    OperationState, PathChange,
};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Often enough to look smooth.
const TICK: Duration = Duration::from_millis(100);

/// The speed is the average of this time.
const SPEED_OVER: Duration = Duration::from_secs(3);

/// Changes that are sent together.
const GROUP: usize = 200;

/// Conflicts and failures that a status contains.
pub const SHOWN: usize = 100;

/// One attempt at an operation, as it is steered and seen from outside.
pub struct Attempt {
    pub control: Control,
    pub conflicts: Conflicts,
    items: AtomicI64,
    bytes: AtomicI64,
    /// Something changed since the last status.
    changed: AtomicBool,
    /// Goes on as soon as there is a place for it.
    queued: AtomicBool,
    now: Mutex<Now>,
}

struct Now {
    state: OperationState,
    current: Option<PathBuf>,
    /// Bytes at earlier times.
    speeds: VecDeque<(Instant, u64)>,
}

/// Numbers for the status.
pub struct Progress {
    pub state: OperationState,
    pub done_items: u64,
    pub total_items: u64,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_second: f64,
    pub remaining_ms: Option<f64>,
    pub current: Option<String>,
    pub conflicts: Vec<Conflict>,
}

impl Attempt {
    pub fn new(control: Control, conflicts: Conflicts) -> Self {
        Self {
            control,
            conflicts,
            items: AtomicI64::new(0),
            bytes: AtomicI64::new(0),
            changed: AtomicBool::new(false),
            queued: AtomicBool::new(false),
            now: Mutex::new(Now {
                state: OperationState::Queued,
                current: None,
                speeds: VecDeque::new(),
            }),
        }
    }

    pub fn set_state(&self, state: OperationState) {
        self.lock().state = state;
    }

    pub fn set_queued(&self, queued: bool) {
        self.queued.store(queued, Ordering::Relaxed);
    }

    pub fn state(&self) -> OperationState {
        self.lock().state
    }

    pub fn progress(&self) -> Progress {
        let now = self.lock();
        let total = |sum: &AtomicI64| sum.load(Ordering::Relaxed).max(0).cast_unsigned();
        let (total_items, total_bytes) = (total(&self.items), total(&self.bytes));
        // Copies that were given up are taken back a moment later.
        let done_bytes = self.control.bytes().min(total_bytes);
        let ended = is_end(now.state);
        let paused = self.control.is_paused() && !ended;
        let speed = if paused || ended { 0.0 } else { now.speed() };
        let left = (total_bytes - done_bytes) as f64;
        Progress {
            state: if ended {
                now.state
            } else if self.queued.load(Ordering::Relaxed) {
                OperationState::Queued
            } else if paused {
                OperationState::Paused
            } else {
                now.state
            },
            done_items: self.control.items().min(total_items),
            total_items,
            done_bytes,
            total_bytes,
            bytes_per_second: speed,
            remaining_ms: (speed > 0.0).then(|| left / speed * 1e3),
            current: now.current.as_deref().map(shown).filter(|_| !ended),
            conflicts: self.conflicts.open(SHOWN),
        }
    }

    fn sample(&self) {
        let mut now = self.lock();
        let time = Instant::now();
        let bytes = self.control.bytes();
        now.speeds.push_back((time, bytes));
        while now.speeds.len() > 2 && time - now.speeds[1].0 > SPEED_OVER {
            now.speeds.pop_front();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Now {
    fn speed(&self) -> f64 {
        let Some((first, last)) = self.speeds.front().zip(self.speeds.back()) else {
            return 0.0;
        };
        let time = (last.0 - first.0).as_secs_f64();
        if time > 0.0 {
            last.1.saturating_sub(first.1) as f64 / time
        } else {
            0.0
        }
    }
}

pub fn is_end(state: OperationState) -> bool {
    use OperationState::{Cancelled, Done, Failed, Partial};
    matches!(state, Done | Partial | Failed | Cancelled)
}

/// Turns what the operation tells into events, at most ten times a second.
pub struct Reporter<'a> {
    shared: &'a Arc<Shared>,
    task: &'a Task,
    attempt: Arc<Attempt>,
    group: Mutex<Group>,
    /// Keeps the groups in order.
    sending: Mutex<()>,
    closed: Mutex<bool>,
    closing: Condvar,
}

#[derive(Default)]
struct Group {
    created: Vec<String>,
    moved: Vec<PathChange>,
    removed: Vec<String>,
    /// Where something is after the changes so far, and where something was before them.
    now: HashSet<Vec<u16>>,
    before: HashSet<Vec<u16>>,
    together: bool,
    algorithm: Option<ChecksumAlgorithm>,
    checksums: Vec<FileChecksum>,
    differences: Vec<Difference>,
}

impl<'a> Reporter<'a> {
    pub fn new(shared: &'a Arc<Shared>, task: &'a Task, attempt: Arc<Attempt>) -> Self {
        Self {
            shared,
            task,
            attempt,
            group: Mutex::default(),
            sending: Mutex::default(),
            closed: Mutex::new(false),
            closing: Condvar::new(),
        }
    }

    /// Sends the status regularly until [`Reporter::close`].
    pub fn run(&self) {
        let mut last = (0, 0);
        loop {
            let closed = self.closed.lock().unwrap_or_else(|e| e.into_inner());
            let (closed, _) = self
                .closing
                .wait_timeout_while(closed, TICK, |closed| !*closed)
                .unwrap_or_else(|e| e.into_inner());
            if *closed {
                return;
            }
            drop(closed);
            self.attempt.sample();
            self.send(false);
            let now = (self.attempt.control.items(), self.attempt.control.bytes());
            // While bytes stand still the speed falls.
            let slows = self.attempt.lock().speed() > 0.0;
            if self.attempt.changed.swap(false, Ordering::Relaxed) || now != last || slows {
                last = now;
                self.shared.tell(self.task);
            }
        }
    }

    /// Sends the last changes and ends [`Reporter::run`].
    pub fn close(&self) {
        self.send(true);
        *self.closed.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.closing.notify_all();
    }

    fn changed(&self) {
        self.attempt.changed.store(true, Ordering::Relaxed);
    }

    /// Adds changes to the group. All of one group count at the same time, so one that follows
    /// from another begins a new group.
    fn add(&self, add: impl FnOnce(&mut Group), follows: impl FnOnce(&Group) -> bool) {
        let mut group = self.lock();
        if !group.together && (group.len() >= GROUP || follows(&group)) {
            drop(group);
            self.send(false);
            group = self.lock();
        }
        add(&mut group);
    }

    fn send(&self, all: bool) {
        let _order = self.sending.lock().unwrap_or_else(|e| e.into_inner());
        let mut group = self.lock();
        if group.together && !all {
            return;
        }
        let ready = std::mem::take(&mut *group);
        drop(group);
        let task = TaskId(self.task.id);
        if ready.len() > 0 {
            self.shared.send(Out::Items(ItemsChanged {
                task,
                created: ready.created,
                moved: ready.moved,
                removed: ready.removed,
            }));
        }
        if let Some(algorithm) = ready.algorithm {
            self.shared.send(Out::Checksums(Checksums {
                task,
                algorithm,
                items: ready.checksums,
            }));
        }
        if !ready.differences.is_empty() {
            self.shared.send(Out::Differences(Differences {
                task,
                items: ready.differences,
            }));
        }
    }

    fn lock(&self) -> MutexGuard<'_, Group> {
        self.group.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Group {
    fn len(&self) -> usize {
        self.created.len() + self.moved.len() + self.removed.len()
    }
}

impl Watch for Reporter<'_> {
    fn total(&self, items: i64, bytes: i64) {
        self.attempt.items.fetch_add(items, Ordering::Relaxed);
        self.attempt.bytes.fetch_add(bytes, Ordering::Relaxed);
        self.changed();
    }

    fn current(&self, source: &Path) {
        self.attempt.lock().current = Some(source.to_owned());
        self.changed();
    }

    fn phase(&self, phase: Phase) {
        let state = match phase {
            Phase::Preparing => OperationState::Preparing,
            Phase::Running => OperationState::Running,
            Phase::NeedsDecision => OperationState::NeedsDecision,
        };
        let before = std::mem::replace(&mut self.attempt.lock().state, state);
        if before == state {
            return;
        }
        // While the user thinks, another operation can run.
        self.shared
            .waits(self.task, state == OperationState::NeedsDecision);
        self.shared.tell(self.task);
    }

    fn conflicts(&self) {
        self.changed();
    }

    fn created(&self, path: &Path) {
        let at = key(path.as_os_str());
        self.add(
            |group| {
                group.created.push(shown(path));
                group.now.insert(at.clone());
            },
            |_| false,
        );
    }

    fn moved(&self, from: &Path, to: &Path) {
        let (before, now) = (key(from.as_os_str()), key(to.as_os_str()));
        self.add(
            |group| {
                group.moved.push(PathChange {
                    from: shown(from),
                    to: shown(to),
                });
                group.now.insert(now);
                group.before.insert(before.clone());
            },
            |group| group.now.contains(&before),
        );
    }

    fn together(&self, open: bool) {
        self.lock().together = open;
    }

    fn removed(&self, path: &Path) {
        let at = key(path.as_os_str());
        self.add(
            |group| {
                group.removed.push(shown(path));
                group.before.insert(at.clone());
            },
            |group| group.now.contains(&at) || group.before.contains(&at),
        );
    }

    fn found(&self, found: Found) {
        let mut group = self.lock();
        match found {
            Found::Checksum(algorithm, checksum) => {
                group.algorithm = Some(algorithm);
                group.checksums.push(checksum);
            }
            Found::Difference(difference) => group.differences.push(difference),
        }
        let full = group.checksums.len() + group.differences.len() >= GROUP;
        drop(group);
        if full {
            self.send(false);
        }
    }
}
