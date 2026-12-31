//! How an operation gets its turn, runs and ends.

use super::report::{Attempt, Reporter, is_end};
use super::{Inner, Out, PLACES, Part, Shared, Task, Turn};
use crate::control::Control;
use crate::effects::{Aside, Effect, Recorder, Stamp};
use crate::elevated::{Elevated, Records};
use crate::journal::{Amount, End, Running, Step};
use crate::paths::from_text;
use crate::room::Room;
use crate::transfer::describe;
use crate::trouble;
use crate::work::Tools;
use gf_contracts::ops::{ItemFailure, OperationState, OperationStep, PauseReason};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How an attempt ended.
#[derive(Default)]
struct Ended {
    cancelled: bool,
    /// That came in the middle of the work.
    broken_off: bool,
    /// What failed, and what was not tried because of cancelling.
    failed: Vec<(Part, Vec<ErrorInfo>)>,
    /// The operation as a whole failed for this reason.
    whole: Option<ErrorInfo>,
    /// Those that were finished.
    items: u32,
    bytes: u64,
}

impl Shared {
    pub(super) fn send(&self, out: Out) {
        (self.out)(out);
    }

    pub(super) fn tell(&self, task: &Task) {
        let _order = task.telling.lock().unwrap_or_else(|e| e.into_inner());
        self.send(Out::Status(Box::new(task.status())));
    }

    /// Lets the operation begin or go on, once there is a place for it.
    pub(super) fn queue(self: &Arc<Self>, task: &Arc<Task>) {
        if !task.heavy {
            return self.go(task);
        }
        let mut state = self.lock();
        if state.placed.contains(&task.id) {
            // It has just paused by itself.
            drop(state);
            return self.go(task);
        }
        task.lock().attempt.set_queued(true);
        if !state.waiting.contains(&task.id) {
            state.waiting.push_back(task.id);
        }
        drop(state);
        self.tell(task);
        self.fill();
    }

    /// Gives free places away.
    pub(super) fn fill(self: &Arc<Self>) {
        let mut next = vec![];
        let mut state = self.lock();
        while state.placed.len() < PLACES
            && let Some(id) = state.waiting.pop_front()
        {
            if let Some(task) = state.tasks.get(&id).cloned() {
                state.placed.insert(id);
                next.push(task);
            }
        }
        drop(state);
        for task in next {
            self.go(&task);
        }
    }

    fn leave(self: &Arc<Self>, task: &Task) {
        self.lock().leave(task.id);
        self.fill();
    }

    /// The operation waits for the user, or goes on. Then it does not wait for a place again:
    /// the user has just answered.
    pub(super) fn waits(self: &Arc<Self>, task: &Task, waits: bool) {
        if waits {
            return self.leave(task);
        }
        let mut state = self.lock();
        if task.heavy && !task.lock().attempt.control.is_paused() {
            state.placed.insert(task.id);
        }
    }

    /// The operation has paused by itself.
    pub(super) fn halted(self: &Arc<Self>, task: &Arc<Task>, attempt: &Arc<Attempt>) {
        let mut state = self.lock();
        let reason = attempt.control.paused();
        if reason.is_none() || attempt.is_queued() {
            // It goes on already.
            return attempt.set_halted(false);
        }
        state.leave(task.id);
        drop(state);
        self.tell(task);
        self.fill();
        if let Some(PauseReason::ConnectionLost { path }) = reason
            && let Ok(path) = from_text(&path)
        {
            let (this, task, attempt) = (self.clone(), task.clone(), attempt.clone());
            // A thread of its own that nobody waits for: a location that does not answer can
            // block it for long.
            let thread = std::thread::Builder::new().name("ops-connection".into());
            let _ = thread.spawn(move || {
                if wait_for(&attempt.control, &|| trouble::answers(&*this.disk, &path)) {
                    this.queue(&task);
                }
            });
        }
    }

    fn go(self: &Arc<Self>, task: &Arc<Task>) {
        let state = self.lock();
        if task.heavy && !state.placed.contains(&task.id) {
            // Paused in the meantime.
            return;
        }
        let mut inner = task.lock();
        inner.attempt.set_queued(false);
        if is_end(inner.attempt.state()) {
            // Cancelled in the meantime.
            drop(inner);
            drop(state);
            return self.leave(task);
        }
        inner.attempt.set_halted(false);
        inner.attempt.control.resume();
        let begins = !std::mem::replace(&mut inner.begun, true);
        drop(inner);
        drop(state);
        self.tell(task);
        if !begins {
            return;
        }
        let (this, begun) = (self.clone(), task.clone());
        let thread = std::thread::Builder::new().name(format!("ops-{}", task.id));
        if thread.spawn(move || this.run(&begun)).is_err() {
            let state = task
                .lock()
                .absorb(Ended::broken(ErrorCode::Internal.into()));
            self.end(task, state);
        }
    }

    pub(super) fn cancel(self: &Arc<Self>, task: &Arc<Task>) {
        let mut inner = task.lock();
        inner.instead = None;
        inner.attempt.control.cancel();
        let waits = !is_end(inner.attempt.state()) && !inner.begun;
        if waits {
            let state = inner.absorb(Ended {
                cancelled: true,
                ..Ended::default()
            });
            inner.attempt.set_state(state);
        }
        drop(inner);
        if waits {
            self.ended(task);
        }
    }

    fn run(self: &Arc<Self>, task: &Arc<Task>) {
        let mut inner = task.lock();
        let attempt = inner.attempt.clone();
        let Some(turn) = inner.turns.pop_front() else {
            return;
        };
        inner.started_ms = crate::journal::now_ms();
        drop(inner);
        attempt.set_state(OperationState::Preparing);
        let reporter = Reporter::new(self, task, attempt.clone());
        let state = std::thread::scope(|scope| {
            scope.spawn(|| reporter.run());
            let state = catch_unwind(AssertUnwindSafe(|| {
                self.carry_out(task, &attempt, turn, &reporter)
            }));
            reporter.close();
            state
        });
        let state = state.unwrap_or_else(|_| {
            // The operation was dropped, as after a crash of the whole application.
            let _ = self.journal.recover();
            task.lock()
                .absorb(Ended::broken(ErrorCode::Internal.into()))
        });
        self.end(task, state);
    }

    /// Returns the state that the operation has then.
    fn carry_out(
        &self,
        task: &Task,
        attempt: &Attempt,
        turn: Turn,
        reporter: &Reporter<'_>,
    ) -> OperationState {
        let turn = match &turn.later {
            Some(later) => self.find(task, later),
            None => Ok(turn),
        };
        let Turn {
            parts, elevated, ..
        } = match turn {
            Ok(turn) => turn,
            Err(error) if error.code == ErrorCode::Cancelled => {
                let cancelled = true;
                return task.lock().absorb(Ended {
                    cancelled,
                    ..Ended::default()
                });
            }
            Err(error) => return task.lock().absorb(Ended::broken(error)),
        };
        let mut disk = self.disk.clone();
        if let Some(elevated) = &elevated {
            disk = elevated.clone();
            // What an attempt like this left behind when it broke off.
            let _ = self.journal.recover_on(&*disk);
        }
        self.look_at_sample(task);
        let (step, summary) = {
            let inner = task.lock();
            (inner.next, inner.summary.clone())
        };
        for path in [&summary.source, &summary.target].into_iter().flatten() {
            if let Ok(path) = from_text(path) {
                trouble::know(&*disk, &attempt.control, &path);
            }
        }
        let running = if task.recorded {
            match self.journal.begin_on(&summary, step, disk.clone()) {
                Ok(running) => {
                    task.lock().makes = Some(running.entry());
                    Some(running)
                }
                Err(error) => {
                    let mut ended = Ended {
                        whole: Some(error.clone()),
                        ..Ended::default()
                    };
                    // Another attempt may find the journal again.
                    ended.failed = parts.into_iter().map(|p| (p, vec![])).collect();
                    if let Some((part, errors)) = ended.failed.first_mut()
                        && part.failures.is_empty()
                    {
                        errors.push(error);
                    }
                    return task.lock().absorb(ended);
                }
            }
        } else {
            None
        };
        let recorder: &dyn Recorder = running.as_ref().map_or(&Unrecorded, |r| r);
        let while_there = elevated
            .as_deref()
            .map(|elevated| Records { recorder, elevated });
        let noting = Noting {
            recorder: while_there.as_ref().map_or(recorder, |records| records),
            reporter,
        };
        let room = Room::new(&*disk, &noting, &attempt.control, &task.recycled);
        let mut ended = Ended::default();
        for mut part in parts {
            if ended.cancelled || ended.whole.is_some() {
                ended.failed.push((part, vec![]));
                continue;
            }
            let Some(work) = &mut part.work else {
                continue;
            };
            let result = work.run(&Tools {
                disk: &room,
                control: &attempt.control,
                recorder: &noting,
                watch: reporter,
                conflicts: &attempt.conflicts,
            });
            part.failures.clear();
            match result {
                Ok(errors) if errors.is_empty() => {}
                Ok(errors) => ended.failed.push((part, errors)),
                Err(error) if error.code == ErrorCode::Cancelled => {
                    (ended.cancelled, ended.broken_off) = (true, true);
                }
                Err(error) => {
                    ended.failed.push((part, vec![error.clone()]));
                    ended.whole = Some(error);
                }
            }
        }
        room.close();
        let new: usize = ended.failed.iter().map(|(_, errors)| errors.len()).sum();
        let new = if ended.whole.is_some() { 0 } else { new as u64 };
        let done = attempt.control.items().saturating_sub(new);
        ended.items = u32::try_from(done).unwrap_or(u32::MAX);
        ended.bytes = attempt.control.bytes();
        let whole = ended.whole.as_ref().map(|error| error.code);
        let state = task.lock().absorb(ended);
        let Some(running) = running else {
            return state;
        };
        self.close(task, attempt, running, step, state, elevated);
        if let Step::Undo(entry) | Step::Redo(entry) = step
            && matches!(state, OperationState::Done | OperationState::Partial)
        {
            self.taken_back(entry);
        }
        if let (Some(code), Step::Undo(entry) | Step::Redo(entry)) = (whole, step)
            && matches!(code, ErrorCode::Changed | ErrorCode::NoRecycleBin)
            && task.passes
        {
            let _ = self.journal.pass_over(entry);
        }
        state
    }

    /// Finds out the kind of the item that the summary names.
    fn look_at_sample(&self, task: &Task) {
        let Some(sample) = task.lock().sample.take() else {
            return;
        };
        if let Ok(facts) = self.disk.facts(&sample) {
            let kind = describe(&sample, &facts).kind;
            task.lock().summary.sample_kind = Some(kind);
        }
    }

    /// Completes the record of an operation.
    fn close(
        &self,
        task: &Task,
        attempt: &Attempt,
        running: Running,
        step: Step,
        state: OperationState,
        elevated: Option<Arc<Elevated>>,
    ) {
        let entry = running.entry();
        let amount = {
            let mut inner = task.lock();
            if inner.instead.is_some() && !inner.has_changes {
                drop(inner);
                // Nobody has to know about it.
                let _ = running.withdraw();
                return;
            }
            inner.entry = Some(entry);
            if step == Step::Do {
                inner.next = Step::Again(entry);
            }
            let skipped = inner.skipped + inner.attempt.skipped();
            Amount {
                items: inner.items.saturating_sub(skipped),
                bytes: inner.bytes,
                verified: inner.verified,
                skipped: inner.all_skipped(),
            }
        };
        let broken = elevated.filter(|elevated| elevated.is_broken());
        let finished = if let Some(elevated) = &broken {
            // Only when the helper is gone can the disk tell what it still did.
            if !elevated.end() {
                let (journal, elevated) = (self.journal.clone(), elevated.clone());
                std::thread::spawn(move || {
                    elevated.wait();
                    drop(running);
                    let _ = journal.recover();
                });
                task.lock().can_undo = false;
                return;
            }
            drop(running);
            None
        } else if attempt.control.is_cancelled()
            && matches!(
                attempt.control.trouble(),
                Some(PauseReason::ConnectionLost { .. } | PauseReason::DriveRemoved { .. })
            )
        {
            // Unfinished copies are deleted when the drive is there again.
            drop(running);
            None
        } else {
            running.conclude(End::of(state), amount).ok()
        };
        let can_undo = finished.unwrap_or_else(|| {
            let _ = self.journal.recover();
            self.journal.can_undo(entry)
        });
        // Nothing is kept about quick changes that did not happen.
        let is_there = can_undo || self.journal.has(entry);
        let mut inner = task.lock();
        inner.can_undo = can_undo;
        inner.entry = inner.entry.filter(|_| is_there);
    }

    /// An operation was undone, or made again. What it had failed to do is not tried any more.
    fn taken_back(&self, entry: u64) {
        let can_undo = self.journal.can_undo(entry);
        let tasks: Vec<_> = self.lock().tasks.values().cloned().collect();
        for task in tasks {
            let mut inner = task.lock();
            let is_it = task.step == OperationStep::Do && inner.entry == Some(entry);
            if !is_it || !is_end(inner.attempt.state()) {
                continue;
            }
            inner.failed.clear();
            inner.can_undo = can_undo;
            drop(inner);
            self.tell(&task);
        }
    }

    fn end(self: &Arc<Self>, task: &Arc<Task>, state: OperationState) {
        let stopping = self.lock().stopping;
        let mut inner = task.lock();
        let has_changes = inner.has_changes;
        if let Some(plan) = (inner.instead.take()).filter(|_| !stopping && !has_changes) {
            // Nothing of the first place counts here.
            inner.attempt = self.first_attempt(&plan, inner.attempt.conflicts.anew());
            (inner.items, inner.bytes, inner.skipped) = (0, 0, 0);
            inner.broken_off = false;
            inner.failed.clear();
            inner.summary = plan.summary;
            inner.sample = plan.sample;
            inner.verified = plan.verified;
            inner.request = plan.request;
            inner.destination = plan.destination;
            inner.next = plan.step;
            inner.turns.push_back(Turn::first(plan.work));
        } else if inner.turns.is_empty() {
            let skipped = inner.skipped + inner.attempt.skipped();
            inner.has_changed |= task.recorded
                && (inner.attempt.has_told()
                    || inner.can_undo
                    || inner.items > skipped
                    // Nobody knows how much of an item is gone.
                    || (inner.broken_off && inner.attempt.has_erased()));
            inner.has_changes = inner.has_changed;
            inner.request = None;
            inner.attempt.set_state(state);
            drop(inner);
            return self.ended(task);
        } else {
            inner.has_changed |= task.recorded && inner.attempt.has_told();
            let next = self.attempt(inner.attempt.conflicts.again());
            inner.replace_attempt(next);
        }
        inner.begun = false;
        drop(inner);
        self.leave(task);
        self.queue(task);
    }

    fn ended(self: &Arc<Self>, task: &Task) {
        let mut inner = task.lock();
        inner.ended = Some(Instant::now());
        task.release(&inner);
        drop(inner);
        self.tell(task);
        // Under the lock, so that nobody misses it who has just looked.
        let state = self.lock();
        self.ended.notify_all();
        drop(state);
        self.leave(task);
    }
}

/// Asks at growing intervals until something answers. Returns `false` once the operation does
/// not wait for that any more.
fn wait_for(control: &Control, answers: &dyn Fn() -> bool) -> bool {
    let mut pause = Duration::from_secs(1);
    while control.stays_lost(pause) {
        if answers() {
            return control.stays_lost(Duration::ZERO);
        }
        pause = (pause * 2).min(Duration::from_secs(30));
    }
    false
}

impl Ended {
    fn broken(error: ErrorInfo) -> Self {
        let part = Part {
            work: None,
            failures: vec![],
        };
        Self {
            failed: vec![(part, vec![error.clone()])],
            whole: Some(error),
            ..Self::default()
        }
    }
}

impl Inner {
    /// Adds what came of an attempt. Returns the state that follows from everything so far.
    fn absorb(&mut self, ended: Ended) -> OperationState {
        let first = self.items == 0;
        self.broken_off |= ended.broken_off;
        self.items = self.items.saturating_add(ended.items);
        self.bytes += ended.bytes;
        for (mut part, errors) in ended.failed {
            for error in errors {
                self.last_failure += 1;
                part.failures.push(ItemFailure {
                    id: self.last_failure,
                    error,
                });
            }
            self.keep(part);
        }
        if ended.cancelled {
            for turn in std::mem::take(&mut self.turns) {
                turn.parts.into_iter().for_each(|part| self.keep(part));
            }
        }
        if ended.whole.is_some() && first {
            OperationState::Failed
        } else {
            self.outcome(ended.cancelled)
        }
    }

    /// What has not failed before is not a failure because it was cancelled.
    fn keep(&mut self, part: Part) {
        if !part.failures.is_empty() {
            self.failed.push(part);
        }
    }
}

impl Task {
    /// Many operations that have ended stay in the list. Without failures nothing of them is tried
    /// again.
    pub(super) fn release(&self, inner: &Inner) {
        // Another attempt may have begun just now.
        let tries = !is_end(inner.attempt.state()) || !inner.turns.is_empty();
        if inner.failed.is_empty() && !tries {
            self.recycled.forget();
            // It cannot be tried again, but stays in the list.
            inner.attempt.conflicts.forget();
        }
    }

    /// Something is about to be written, or was.
    pub(super) fn begins_to_change(&self) {
        let mut inner = self.lock();
        inner.has_changes = true;
        inner.request = None;
    }
}

/// Notes when an operation begins to change something.
struct Noting<'a> {
    recorder: &'a dyn Recorder,
    reporter: &'a Reporter<'a>,
}

impl Recorder for Noting<'_> {
    fn prefix(&self) -> &str {
        self.recorder.prefix()
    }

    fn staging(&self, folder: &Path) -> Result<()> {
        self.reporter.changes();
        self.recorder.staging(folder)
    }

    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        self.reporter.changes();
        self.recorder.announce(changes)
    }

    fn erasing(&self) {
        self.reporter.erases();
    }

    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
        self.recorder.settle(results)
    }

    fn reversed(&self, effects: &[u64]) -> Result<()> {
        self.recorder.reversed(effects)
    }

    fn kept(&self, effect: u64, stamp: Stamp) -> Result<()> {
        self.recorder.kept(effect, stamp)
    }

    fn set_aside(&self, places: &[Aside]) -> Result<()> {
        self.recorder.set_aside(places)
    }

    fn nothing_aside(&self) -> Result<()> {
        self.recorder.nothing_aside()
    }

    fn refine(&self, effect: u64, parts: &[Effect]) -> Result<Vec<u64>> {
        self.recorder.refine(effect, parts)
    }
}

/// For operations that only read.
struct Unrecorded;

impl Recorder for Unrecorded {
    fn prefix(&self) -> &str {
        ""
    }

    fn staging(&self, _: &Path) -> Result<()> {
        Err(ErrorCode::Internal.into())
    }

    fn announce(&self, _: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        Err(ErrorCode::Internal.into())
    }

    fn settle(&self, _: &[(u64, Option<Effect>)]) -> Result<()> {
        Err(ErrorCode::Internal.into())
    }
}
