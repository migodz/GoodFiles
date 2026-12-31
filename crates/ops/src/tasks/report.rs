//! What an operation tells while it runs: how far it is, and what it changed.

use super::{Out, Shared, Task};
use crate::control::Control;
use crate::disk::since_1970;
use crate::names::folders;
use crate::names::key;
use crate::paths::shown;
use crate::transfer::{Conflicts, Found, Phase, Watch};
use gf_contracts::ops::{
    ChecksumAlgorithm, Checksums, Conflict, Difference, Differences, FileChecksum, ItemsChanged,
    OperationState, PathChange, PauseReason, RestoredItem, SpeedPoint,
};
use gf_contracts::{TaskId, TimestampMs};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Often enough to look smooth.
const TICK: Duration = Duration::from_millis(100);

/// The speed is the average of this time.
const SPEED_OVER: Duration = Duration::from_secs(3);

/// Changes, or results, in one event at most, see `ItemsChanged::continues`.
pub(super) const GROUP: usize = 200;

/// Points of the speed that `ops.speedHistory` returns at most.
const POINTS: usize = 200;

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
    /// Paused by itself, and that was taken notice of.
    halted: AtomicBool,
    /// It has begun to write something, and has told that something changed.
    changes: AtomicBool,
    told: AtomicBool,
    /// It has begun to delete something for good.
    erased: AtomicBool,
    now: Mutex<Now>,
}

struct Now {
    state: OperationState,
    current: Option<PathBuf>,
    /// Bytes at earlier times.
    speeds: VecDeque<(Instant, u64)>,
    history: History,
}

/// The speed at the bytes that were done then, evenly spread.
#[derive(Default)]
struct History {
    points: Vec<(u64, f64)>,
    /// Bytes between two of them at least.
    distance: u64,
}

impl History {
    fn add(&mut self, bytes: u64, speed: f64) {
        let last = self.points.last().map_or(0, |(at, _)| *at);
        if bytes < last + self.distance.max(1) {
            return;
        }
        self.points.push((bytes, speed));
        if self.points.len() >= 2 * POINTS {
            // The next points come at the new distance, too.
            self.points = self.thinned();
            self.distance = bytes / POINTS as u64;
        }
    }

    fn thinned(&self) -> Vec<(u64, f64)> {
        let Some((all, _)) = self.points.last() else {
            return vec![];
        };
        let mut thin: Vec<(u64, f64)> = vec![];
        let part = |bytes: u64| u128::from(bytes) * POINTS as u128 / (u128::from(*all) + 1);
        for point in &self.points {
            match thin.last_mut() {
                // The latest of each part, so that the end of the curve is there.
                Some(last) if part(last.0) == part(point.0) => *last = *point,
                _ => thin.push(*point),
            }
        }
        thin
    }
}

/// Numbers for the status.
pub struct Progress {
    pub state: OperationState,
    pub paused: Option<PauseReason>,
    pub done_items: u64,
    pub total_items: u64,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_second: f64,
    pub remaining_ms: Option<f64>,
    pub current: Option<String>,
    pub conflicts: Vec<Conflict>,
    pub open_conflicts: usize,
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
            halted: AtomicBool::new(false),
            changes: AtomicBool::new(false),
            told: AtomicBool::new(false),
            erased: AtomicBool::new(false),
            now: Mutex::new(Now {
                state: OperationState::Queued,
                current: None,
                speeds: VecDeque::new(),
                history: History::default(),
            }),
        }
    }

    pub fn set_state(&self, state: OperationState) {
        self.lock().state = state;
    }

    pub fn set_queued(&self, queued: bool) {
        self.queued.store(queued, Ordering::Relaxed);
    }

    pub fn is_queued(&self) -> bool {
        self.queued.load(Ordering::Relaxed)
    }

    pub fn set_halted(&self, halted: bool) {
        self.halted.store(halted, Ordering::Relaxed);
    }

    pub fn skipped(&self) -> u32 {
        u32::try_from(self.control.skipped()).unwrap_or(u32::MAX)
    }

    /// Whether something was created, moved or removed.
    pub fn has_told(&self) -> bool {
        self.told.load(Ordering::Relaxed)
    }

    pub fn has_erased(&self) -> bool {
        self.erased.load(Ordering::Relaxed)
    }

    pub fn history(&self) -> Vec<SpeedPoint> {
        let points = self.lock().history.thinned().into_iter();
        let point = |(bytes, bytes_per_second)| SpeedPoint {
            done_bytes: bytes as f64,
            bytes_per_second,
        };
        points.map(point).collect()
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
        let queued = self.is_queued();
        let reason = self.control.paused().filter(|_| !ended && !queued);
        let paused = reason.is_some();
        let speed = if paused || ended { 0.0 } else { now.speed() };
        let left = (total_bytes - done_bytes) as f64;
        Progress {
            state: if ended {
                now.state
            } else if queued {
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
            open_conflicts: self.conflicts.count(),
            paused: reason,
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
        let speed = now.speed();
        if speed > 0.0 {
            now.history.add(bytes, speed);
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
    task: &'a Arc<Task>,
    attempt: Arc<Attempt>,
    started_ms: TimestampMs,
    destination: Option<String>,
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
    restored: Vec<RestoredItem>,
    /// What was replaced, by the key of its path, until its successor is told.
    replaced: HashMap<Vec<u16>, String>,
    /// What comes now belongs to one change until [`Watch::together`] ends it. Holds what was
    /// there before, which does not belong to it.
    together: Option<Lengths>,
    algorithm: Option<ChecksumAlgorithm>,
    checksums: Vec<FileChecksum>,
    differences: Vec<Difference>,
}

/// How much of each kind is in a group.
#[derive(Clone, Copy, Default)]
struct Lengths {
    created: usize,
    moved: usize,
    removed: usize,
    restored: usize,
}

impl<'a> Reporter<'a> {
    pub fn new(shared: &'a Arc<Shared>, task: &'a Arc<Task>, attempt: Arc<Attempt>) -> Self {
        let (started_ms, destination) = {
            let inner = task.lock();
            (inner.started_ms, inner.destination.clone())
        };
        Self {
            shared,
            task,
            attempt,
            started_ms,
            destination,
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
            if self.attempt.control.is_paused()
                && !self.attempt.halted.swap(true, Ordering::Relaxed)
            {
                self.shared.halted(self.task, &self.attempt);
            }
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

    /// Something is about to be written.
    pub fn changes(&self) {
        if !self.attempt.changes.swap(true, Ordering::Relaxed) {
            self.task.begins_to_change();
            self.changed();
        }
    }

    /// Something is about to be deleted for good.
    pub fn erases(&self) {
        self.attempt.erased.store(true, Ordering::Relaxed);
        self.changes();
    }

    fn changed(&self) {
        self.attempt.changed.store(true, Ordering::Relaxed);
    }

    /// Adds changes to the group, one and what it replaces. All of one group count at the same
    /// time, so one that follows from another begins a new group.
    fn add(&self, add: impl FnOnce(&mut Group), follows: impl Fn(&Group) -> bool) {
        // Also what is deleted for good, without a record.
        self.changes();
        self.attempt.told.store(true, Ordering::Relaxed);
        let mut group = self.lock();
        loop {
            let is_full = group.len() + 2 > GROUP;
            let ends = match group.together {
                // It will not fit into one event, so it gets its own.
                Some(before) => is_full && before.sum() > 0,
                None => is_full || follows(&group),
            };
            if !ends || group.len() == 0 {
                break;
            }
            drop(group);
            self.send_before();
            group = self.lock();
        }
        add(&mut group);
    }

    /// Sends the changes, except for those that belong together with others that are still to come.
    fn send_before(&self) {
        let _order = self.sending.lock().unwrap_or_else(|e| e.into_inner());
        let ready = self.lock().take_before();
        self.send_items(ready);
    }

    fn send(&self, all: bool) {
        self.send_before();
        let _order = self.sending.lock().unwrap_or_else(|e| e.into_inner());
        let mut group = self.lock();
        let task = TaskId(self.task.id);
        let algorithm = group.algorithm.take();
        let checksums = std::mem::take(&mut group.checksums);
        let differences = std::mem::take(&mut group.differences);
        let mut last = if all {
            std::mem::take(&mut *group)
        } else {
            Group::default()
        };
        drop(group);
        // What was lost to something that did not come. It has nothing to do with the others.
        let lost = std::mem::take(&mut last.replaced).into_values().collect();
        // An exchange that broke off.
        self.send_items(last);
        for removed in parts(lost) {
            self.send_items(Group {
                removed,
                ..Group::default()
            });
        }
        if let Some(algorithm) = algorithm {
            for items in parts(checksums) {
                self.shared.send(Out::Checksums(Checksums {
                    task,
                    algorithm,
                    items,
                }));
            }
        }
        for items in parts(differences) {
            self.shared
                .send(Out::Differences(Differences { task, items }));
        }
    }

    /// Sends changes that happened at once, in as many events as they need.
    fn send_items(&self, ready: Group) {
        let mut left = ready.len();
        let mut created = ready.created.into_iter();
        let mut moved = ready.moved.into_iter();
        let mut removed = ready.removed.into_iter();
        let mut restored = ready.restored.into_iter();
        while left > 0 {
            let mut room = GROUP;
            let event = ItemsChanged {
                task: TaskId(self.task.id),
                started_ms: self.started_ms,
                destination: self.destination.clone(),
                created: next(&mut created, &mut room),
                moved: next(&mut moved, &mut room),
                removed: next(&mut removed, &mut room),
                restored: next(&mut restored, &mut room),
                continues: left > GROUP,
            };
            left = left.saturating_sub(GROUP);
            self.shared.send(Out::Items(event));
        }
    }

    fn lock(&self) -> MutexGuard<'_, Group> {
        self.group.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The next ones, as many as there is room for.
fn next<T>(all: &mut std::vec::IntoIter<T>, room: &mut usize) -> Vec<T> {
    let next: Vec<T> = all.take(*room).collect();
    *room -= next.len();
    next
}

fn parts<T>(all: Vec<T>) -> impl Iterator<Item = Vec<T>> {
    let mut all = all.into_iter();
    std::iter::from_fn(move || Some(next(&mut all, &mut { GROUP })).filter(|part| !part.is_empty()))
}

impl Lengths {
    fn sum(self) -> usize {
        self.created + self.moved + self.removed + self.restored
    }
}

impl Group {
    fn len(&self) -> usize {
        self.lengths().sum()
    }

    fn lengths(&self) -> Lengths {
        Lengths {
            created: self.created.len(),
            moved: self.moved.len(),
            removed: self.removed.len(),
            restored: self.restored.len(),
        }
    }

    /// Takes the changes, except for those that belong together with others that are still to come.
    fn take_before(&mut self) -> Self {
        let mut part = Self::default();
        if let Some(before) = &mut self.together {
            let count = std::mem::take(before);
            part.created = self.created.drain(..count.created).collect();
            part.moved = self.moved.drain(..count.moved).collect();
            part.removed = self.removed.drain(..count.removed).collect();
            part.restored = self.restored.drain(..count.restored).collect();
        } else {
            part.created = std::mem::take(&mut self.created);
            part.moved = std::mem::take(&mut self.moved);
            part.removed = std::mem::take(&mut self.removed);
            part.restored = std::mem::take(&mut self.restored);
            self.now.clear();
            self.before.clear();
        }
        part
    }

    /// An item gets this path. What it replaces is told in the same group.
    fn arrives(&mut self, at: Vec<u16>) {
        if let Some(path) = self.replaced.remove(&at) {
            self.removed.push(path);
            self.before.insert(at.clone());
        }
        self.now.insert(at);
    }

    /// Whether what is replaced here was itself told in this group.
    fn replaces_again(&self, at: &[u16]) -> bool {
        self.replaced.contains_key(at) && (self.is_new(at) || self.before.contains(at))
    }

    /// Whether something came to this path, or to a folder around it, in this group.
    fn is_new(&self, path: &[u16]) -> bool {
        !self.now.is_empty()
            && (self.now.contains(path) || folders(path).any(|above| self.now.contains(above)))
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
                group.arrives(at.clone());
                group.created.push(shown(path));
            },
            |group| group.replaces_again(&at),
        );
    }

    fn restored(&self, from: &Path, to: &Path, deleted: Option<i64>) {
        let at = key(to.as_os_str());
        self.add(
            |group| {
                group.arrives(at.clone());
                group.restored.push(RestoredItem {
                    from: shown(from),
                    to: shown(to),
                    deleted_ms: deleted.map(since_1970),
                });
            },
            // What was there went before, and may be the very item that comes back now.
            |group| group.replaces_again(&at) || group.before.contains(&at),
        );
    }

    fn replaced(&self, path: &Path) {
        let at = key(path.as_os_str());
        self.lock().replaced.insert(at, shown(path));
    }

    fn moved(&self, from: &Path, to: &Path) {
        let (before, now) = (key(from.as_os_str()), key(to.as_os_str()));
        self.add(
            |group| {
                group.arrives(now.clone());
                group.moved.push(PathChange {
                    from: shown(from),
                    to: shown(to),
                });
                group.before.insert(before.clone());
            },
            |group| group.is_new(&before) || group.replaces_again(&now),
        );
    }

    fn together(&self, open: bool) {
        let mut group = self.lock();
        if open {
            // Called again and again while it lasts.
            let before = group.together.unwrap_or_else(|| group.lengths());
            group.together = Some(before);
        } else {
            group.together = None;
        }
    }

    fn removed(&self, path: &Path) {
        let at = key(path.as_os_str());
        self.add(
            |group| {
                group.removed.push(shown(path));
                group.before.insert(at.clone());
            },
            |group| group.is_new(&at) || group.before.contains(&at),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_history_of_the_speed_becomes_thinner() {
        for count in [3_u64, 199, 200, 5_000, 100_000] {
            let mut history = History::default();
            for number in 1..=count {
                history.add(number * 1000, number as f64);
            }
            let points = history.thinned();
            assert!(points.len() <= POINTS && points.len() as u64 >= count.min(90));
            assert!(points.is_sorted_by(|a, b| a.0 < b.0));
            let last = points.last().unwrap().0;
            assert!(
                last >= count * 1000 - count * 1000 / 50,
                "{last} of {count}"
            );
        }
    }
}
