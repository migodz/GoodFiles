//! Runs operations side by side, and keeps them for the list of transfers.
//!
//! Each operation has a thread of its own. Those that read or write much data wait for one of a
//! few places; an operation that is paused or waits for a decision gives its place away.

mod later;
mod report;
mod run;
#[cfg(test)]
mod tests;

use crate::control::{Control, Speed};
use crate::disk::Disk;
use crate::elevated::Elevated;
use crate::journal::{End, Journal, Step};
use crate::room::Contents;
use crate::transfer::{Conflicts, Rest};
use crate::trouble;
use crate::work::Work;
use gf_contracts::ops::{
    Checksums, ConflictDecision, Differences, ItemFailure, ItemsChanged, Operation, OperationState,
    OperationStatus, OperationStep, OperationSummary, Origin, PauseReason, Resolution,
    SpeedHistory,
};
use gf_contracts::{ErrorCode, TaskId, TimestampMs};
use gf_runtime::Result;
use later::Later;
use report::{Attempt, SHOWN, is_end};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Operations with much data that run at the same time.
const PLACES: usize = 3;

/// Finished operations that can still be seen.
const KEPT: usize = 100;

/// An operation that is ready to begin.
pub struct Plan {
    pub summary: OperationSummary,
    /// The item that the summary names, to find out its kind.
    pub sample: Option<PathBuf>,
    pub step: Step,
    pub work: Box<dyn Work>,
    /// Reads or writes much data.
    pub heavy: bool,
    /// Changes files, and is recorded in the journal.
    pub recorded: bool,
    /// Compares its copies with the originals.
    pub verified: bool,
    /// Decides conflicts in advance.
    pub rest: Option<Resolution>,
    /// The latest change was wanted, whichever it is. When it cannot be taken back, the next
    /// request is for the one before.
    pub passes: bool,
    /// What the user asked for, when it can be sent to another place. May contain a password,
    /// so it is only kept in memory, and only until something is written.
    pub request: Option<Operation>,
    /// The folder that the user chose for the items, for the events.
    pub destination: Option<String>,
}

/// What the operations tell.
pub enum Out {
    Status(Box<OperationStatus>),
    Items(ItemsChanged),
    Checksums(Checksums),
    Differences(Differences),
}

pub use later::Wanted;

pub struct Tasks(Arc<Shared>);

pub struct Shared {
    disk: Arc<dyn Disk>,
    journal: Journal,
    speed: Arc<Speed>,
    out: Box<dyn Fn(Out) + Send + Sync>,
    state: Mutex<State>,
    /// An operation ended.
    ended: Condvar,
}

#[derive(Default)]
struct State {
    last: u32,
    tasks: BTreeMap<u32, Arc<Task>>,
    /// Those that have a place, and those that wait for one, in the order of their turns.
    placed: HashSet<u32>,
    waiting: VecDeque<u32>,
    stopping: bool,
}

pub struct Task {
    id: u32,
    step: OperationStep,
    heavy: bool,
    recorded: bool,
    passes: bool,
    inner: Mutex<Inner>,
    /// Keeps the statuses in order.
    telling: Mutex<()>,
    /// What all attempts have put into the recycle bins.
    recycled: Contents,
}

struct Inner {
    summary: OperationSummary,
    sample: Option<PathBuf>,
    verified: bool,
    attempt: Arc<Attempt>,
    /// What failed and is not being tried again.
    failed: Vec<Part>,
    /// The next attempts. One that has begun is not among them any more.
    turns: VecDeque<Turn>,
    /// For the next attempt.
    next: Step,
    /// The thread has begun.
    begun: bool,
    request: Option<Operation>,
    /// Takes the place of this attempt, which ends without having changed anything.
    instead: Option<Plan>,
    /// When the latest attempt began to work.
    started_ms: TimestampMs,
    destination: Option<String>,
    /// Its number in the journal, once an attempt has ended.
    entry: Option<u64>,
    /// The same as soon as it has one.
    makes: Option<u64>,
    /// When it ended for good.
    ended: Option<Instant>,
    /// Items that were left alone by the attempts before this one, and those that were given up.
    skipped: u32,
    given_up: u32,
    /// An attempt was cancelled while it worked, so not everything was tried.
    broken_off: bool,
    /// Items and bytes that all attempts together have finished.
    items: u32,
    bytes: u64,
    /// Number of the last failure.
    last_failure: u32,
    /// Something was announced or written; at the end, whether anything is left of that.
    has_changes: bool,
    has_changed: bool,
    can_undo: bool,
}

/// Something that failed, and how to try it again.
struct Part {
    /// `None` when that is impossible.
    work: Option<Box<dyn Work>>,
    failures: Vec<ItemFailure>,
}

/// One attempt.
struct Turn {
    parts: Vec<Part>,
    /// The parts are found out first.
    later: Option<Later>,
    elevated: Option<Arc<Elevated>>,
}

impl Tasks {
    pub fn new(
        disk: Arc<dyn Disk>,
        journal: Journal,
        speed: Arc<Speed>,
        out: impl Fn(Out) + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Shared {
            disk,
            journal,
            speed,
            out: Box::new(out),
            state: Mutex::default(),
            ended: Condvar::new(),
        }))
    }

    pub fn start(&self, plan: Plan) -> Result<TaskId> {
        self.begin(plan, None)
    }

    fn begin(&self, plan: Plan, later: Option<Later>) -> Result<TaskId> {
        let mut state = self.0.lock();
        if state.stopping {
            return Err(ErrorCode::Unavailable.into());
        }
        state.last += 1;
        let id = state.last;
        let task = Arc::new(Task {
            id,
            step: match plan.step {
                Step::Do | Step::Again(_) => OperationStep::Do,
                Step::Undo(_) => OperationStep::Undo,
                Step::Redo(_) => OperationStep::Redo,
            },
            heavy: plan.heavy,
            recorded: plan.recorded,
            passes: plan.passes,
            inner: Mutex::new(Inner {
                attempt: self.0.first_attempt(&plan, Conflicts::new(plan.rest)),
                summary: plan.summary,
                sample: plan.sample,
                verified: plan.verified,
                failed: vec![],
                turns: VecDeque::from([Turn {
                    later,
                    ..Turn::first(plan.work)
                }]),
                next: plan.step,
                begun: false,
                request: plan.request,
                instead: None,
                started_ms: 0,
                destination: plan.destination,
                entry: None,
                makes: None,
                ended: None,
                skipped: 0,
                given_up: 0,
                broken_off: false,
                items: 0,
                bytes: 0,
                last_failure: 0,
                has_changes: false,
                has_changed: false,
                can_undo: false,
            }),
            telling: Mutex::default(),
            recycled: Contents::default(),
        });
        state.tasks.insert(id, task.clone());
        let ended = |task: &Arc<Task>| {
            let inner = task.lock();
            let ended = is_end(inner.attempt.state());
            ended.then_some((inner.ended, task.id))
        };
        // A long one can have begun before all others, and ended just now.
        let mut old: Vec<_> = state.tasks.values().filter_map(ended).collect();
        old.sort_unstable();
        for (_, id) in old.iter().take(old.len().saturating_sub(KEPT)) {
            state.tasks.remove(id);
        }
        drop(state);
        self.0.tell(&task);
        self.0.queue(&task);
        Ok(TaskId(id))
    }

    pub fn pause(&self, task: TaskId) -> Result<()> {
        let task = self.active(task)?;
        let mut state = self.0.lock();
        // Under the lock, so that it does not get a place at the same moment.
        state.leave(task.id);
        let inner = task.lock();
        inner.attempt.control.pause();
        inner.attempt.set_queued(false);
        drop(inner);
        drop(state);
        self.0.tell(&task);
        self.0.fill();
        Ok(())
    }

    /// Also makes a step again at once that failed for a reason that passes. While a drive that
    /// was removed is not back, the operation stays paused.
    pub fn resume(&self, task: TaskId) -> Result<()> {
        let task = self.active(task)?;
        let attempt = task.lock().attempt.clone();
        let control = &attempt.control;
        if !control.is_paused() {
            return Ok(());
        }
        let trouble = control.trouble();
        if trouble.is_none_or(|reason| trouble::is_over(&*self.0.disk, control, &reason)) {
            self.0.queue(&task);
        } else {
            control.stay();
            self.0.tell(&task);
        }
        Ok(())
    }

    /// The operation ends after its current step. One that has not begun ends at once.
    pub fn cancel(&self, task: TaskId) -> Result<()> {
        self.0.cancel(&self.active(task)?);
        Ok(())
    }

    pub fn resolve(
        &self,
        task: TaskId,
        decisions: &[ConflictDecision],
        rest: Option<Rest>,
    ) -> Result<()> {
        let task = self.active(task)?;
        let attempt = task.lock().attempt.clone();
        attempt.conflicts.decide(decisions, rest)?;
        self.0.tell(&task);
        Ok(())
    }

    /// Tries failed items again, `None` for all, with the rights of an administrator if they are
    /// given. While others are being tried again, this follows after them.
    pub fn retry(
        &self,
        task: TaskId,
        chosen: Option<&[u32]>,
        elevated: Option<Elevated>,
    ) -> Result<()> {
        let task = self.get(task)?;
        {
            let mut inner = task.lock();
            if !inner.check_retry(chosen)? {
                return Ok(());
            }
            let turn = Turn {
                parts: inner.take(chosen, true),
                later: None,
                elevated: elevated.map(Arc::new),
            };
            let ended = is_end(inner.attempt.state());
            inner.turns.push_back(turn);
            if ended {
                let next = self.0.attempt(inner.attempt.conflicts.again());
                inner.replace_attempt(next);
                inner.begun = false;
            }
            if !ended {
                drop(inner);
                self.0.tell(&task);
                return Ok(());
            }
        }
        self.0.tell(&task);
        self.0.queue(&task);
        Ok(())
    }

    /// Whether [`Tasks::retry`] would have something to do, to know it before the user is asked
    /// for more rights.
    pub fn can_retry(&self, task: TaskId, chosen: Option<&[u32]>) -> Result<bool> {
        self.get(task)?.lock().check_retry(chosen)
    }

    /// Gives failed items up. Those that are being tried again are passed over.
    pub fn skip(&self, task: TaskId, chosen: &[u32]) -> Result<()> {
        let task = self.get(task)?;
        {
            let mut inner = task.lock();
            if chosen.is_empty() {
                return Err(ErrorCode::InvalidRequest.into());
            }
            let before = inner.failures().count();
            drop(inner.take(Some(chosen), false));
            let given_up = before - inner.failures().count();
            if given_up == 0 {
                return Ok(());
            }
            inner.given_up += u32::try_from(given_up).unwrap_or(u32::MAX);
            if is_end(inner.attempt.state()) {
                // One that only reads never changes anything.
                let nothing = !inner.has_changes && (task.recorded || inner.items == 0);
                let state = inner.outcome(nothing || inner.broken_off);
                inner.attempt.set_state(state);
                task.release(&inner);
                if let Step::Again(entry) = inner.next {
                    // The files are as they are, whatever the journal says.
                    let _ = self
                        .0
                        .journal
                        .amend(entry, End::of(state), inner.all_skipped());
                }
            }
        }
        self.0.tell(&task);
        Ok(())
    }

    /// Sends an operation somewhere else that has found too little space before it wrote
    /// anything. `plan` makes the new one from the request of the user.
    pub fn redirect(
        &self,
        task: TaskId,
        plan: impl FnOnce(Operation, Origin) -> Result<Plan>,
    ) -> Result<()> {
        let task = self.active(task)?;
        let (request, origin) = {
            let inner = task.lock();
            (inner.redirectable()?, inner.summary.origin.clone())
        };
        let mut plan = plan(request, origin)?;
        {
            let mut inner = task.lock();
            // It may have gone on in the meantime.
            inner.redirectable()?;
            // It was meant for the names at the other place, as was every decision.
            plan.rest = None;
            inner.instead = Some(plan);
            inner.attempt.set_queued(true);
            inner.attempt.control.cancel();
        }
        self.0.tell(&task);
        Ok(())
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<OperationStatus> {
        let tasks: Vec<_> = self.0.lock().tasks.values().cloned().collect();
        tasks.iter().map(|task| task.status()).collect()
    }

    /// Forgets operations that ended, except for those with failures that can be tried again.
    /// Returns the entries of these.
    pub fn clear(&self) -> Vec<u64> {
        let mut state = self.0.lock();
        let mut kept = vec![];
        state.tasks.retain(|_, task| {
            let inner = task.lock();
            let ended = is_end(inner.attempt.state());
            let stays = !ended || inner.check_retry(None).is_ok();
            kept.extend(inner.entry.filter(|_| stays));
            stays
        });
        kept
    }

    /// The journal was cleared, so what has ended cannot be undone any more.
    pub fn forget_entries(&self) {
        let tasks: Vec<_> = self.0.lock().tasks.values().cloned().collect();
        for task in tasks {
            let mut inner = task.lock();
            if !is_end(inner.attempt.state()) || inner.entry.take().is_none() {
                continue;
            }
            inner.can_undo = false;
            drop(inner);
            self.0.tell(&task);
        }
    }

    pub fn failures(&self, task: TaskId, offset: usize, limit: usize) -> Result<Vec<ItemFailure>> {
        let task = self.get(task)?;
        let inner = task.lock();
        Ok(inner.failures().skip(offset).take(limit).cloned().collect())
    }

    pub fn speeds(&self, task: TaskId) -> Result<SpeedHistory> {
        let attempt = self.get(task)?.lock().attempt.clone();
        Ok(SpeedHistory {
            points: attempt.history(),
        })
    }

    /// Cancels everything and waits a short time for the end. What takes longer is brought in
    /// order at the next start.
    pub fn stop(&self, limit: Duration) {
        let mut state = self.0.lock();
        state.stopping = true;
        let tasks: Vec<_> = state.tasks.values().cloned().collect();
        drop(state);
        for task in &tasks {
            self.0.cancel(task);
        }
        let running = |state: &mut State| {
            let mut tasks = state.tasks.values();
            tasks.any(|task| !is_end(task.lock().attempt.state()))
        };
        let _ = self
            .0
            .ended
            .wait_timeout_while(self.0.lock(), limit, running);
    }

    fn get(&self, task: TaskId) -> Result<Arc<Task>> {
        let task = self.0.lock().tasks.get(&task.0).cloned();
        task.ok_or_else(|| ErrorCode::NotFound.into())
    }

    fn active(&self, task: TaskId) -> Result<Arc<Task>> {
        let task = self.get(task)?;
        if is_end(task.lock().attempt.state()) {
            return Err(ErrorCode::InvalidRequest.into());
        }
        Ok(task)
    }
}

impl Turn {
    fn first(work: Box<dyn Work>) -> Self {
        Self {
            parts: vec![Part {
                work: Some(work),
                failures: vec![],
            }],
            later: None,
            elevated: None,
        }
    }
}

impl Inner {
    fn failures(&self) -> impl Iterator<Item = &ItemFailure> {
        self.failed.iter().flat_map(|part| &part.failures)
    }

    /// Failures are there after an attempt, also while the next one runs. Returns `false` when
    /// none of the chosen ones is there any more, and fails when nothing can be tried again.
    fn check_retry(&self, chosen: Option<&[u32]>) -> Result<bool> {
        let is_chosen = |failure: &ItemFailure| chosen.is_none_or(|ids| ids.contains(&failure.id));
        let mut parts = self.failed.iter().filter(|part| part.work.is_some());
        if parts.any(|part| part.failures.iter().any(is_chosen)) {
            return Ok(true);
        }
        let none_left = self.failures().next().is_none();
        if none_left || chosen.is_none_or(<[u32]>::is_empty) || self.failures().any(is_chosen) {
            return Err(ErrorCode::InvalidRequest.into());
        }
        Ok(false)
    }

    /// Items that were left alone by all attempts, and those that were given up.
    fn all_skipped(&self) -> u32 {
        self.skipped + self.given_up + self.attempt.skipped()
    }

    fn replace_attempt(&mut self, next: Arc<Attempt>) {
        let before = std::mem::replace(&mut self.attempt, next);
        self.skipped += before.skipped();
    }

    /// Takes failures out of the list, to try them again or to give them up. Those that can only
    /// be tried again together come together. When others of them are given up, all are: trying
    /// the rest again would touch what the user has given up.
    fn take(&mut self, chosen: Option<&[u32]>, again: bool) -> Vec<Part> {
        let mut taken = vec![];
        let mut kept = vec![];
        for mut part in std::mem::take(&mut self.failed) {
            let chosen_here: Vec<usize> = part
                .failures
                .iter()
                .enumerate()
                .filter(|(_, failure)| chosen.is_none_or(|ids| ids.contains(&failure.id)))
                .map(|(index, _)| index)
                .collect();
            if chosen_here.is_empty() || (again && part.work.is_none()) {
                kept.push(part);
            } else if chosen_here.len() == part.failures.len() {
                taken.push(part);
            } else if let Some(work) = part.work.as_mut().and_then(|w| w.split(&chosen_here)) {
                let failures = crate::work::take_chosen(&mut part.failures, &chosen_here);
                taken.push(Part {
                    work: Some(work),
                    failures,
                });
                kept.push(part);
            } else if again {
                taken.push(part);
            } else {
                crate::work::take_chosen(&mut part.failures, &chosen_here);
                part.work = None;
                kept.push(part);
            }
        }
        self.failed = kept;
        taken
    }

    /// The state after an attempt, or after failures were given up.
    fn outcome(&self, cancelled: bool) -> OperationState {
        let failed = self.failures().next().is_some();
        match (failed, self.items) {
            (true, 0) => OperationState::Failed,
            (true, _) => OperationState::Partial,
            (false, _) if cancelled => OperationState::Cancelled,
            (false, _) => OperationState::Done,
        }
    }

    /// The request of the user, if the operation can still be sent to another place.
    fn redirectable(&self) -> Result<Operation> {
        let full = matches!(
            self.attempt.control.paused(),
            Some(PauseReason::DiskFull { .. })
        );
        let request = self.request.as_ref().filter(|_| {
            full && !self.has_changes && self.instead.is_none() && !self.attempt.is_queued()
        });
        request
            .cloned()
            .ok_or_else(|| ErrorCode::InvalidRequest.into())
    }
}

impl State {
    fn leave(&mut self, task: u32) {
        self.waiting.retain(|id| *id != task);
        self.placed.remove(&task);
    }
}

impl Shared {
    fn attempt(&self, conflicts: Conflicts) -> Arc<Attempt> {
        let control = Control::new(self.speed.clone());
        Arc::new(Attempt::new(control, conflicts))
    }

    fn first_attempt(&self, plan: &Plan, conflicts: Conflicts) -> Arc<Attempt> {
        // Nobody waits in front of a window for what an MCP client began.
        let asks = plan.step == Step::Do && !matches!(plan.summary.origin, Origin::Mcp { .. });
        self.attempt(if asks {
            conflicts.asking_first()
        } else {
            conflicts
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Task {
    fn status(&self) -> OperationStatus {
        let inner = self.lock();
        let progress = inner.attempt.progress();
        let small = |number: u64| u32::try_from(number).unwrap_or(u32::MAX);
        OperationStatus {
            task: TaskId(self.id),
            operation: inner.summary.clone(),
            step: self.step,
            state: progress.state,
            paused: progress.paused,
            has_changes: inner.has_changes,
            done_items: small(progress.done_items),
            total_items: small(progress.total_items),
            done_bytes: progress.done_bytes as f64,
            total_bytes: progress.total_bytes as f64,
            bytes_per_second: progress.bytes_per_second,
            remaining_ms: progress.remaining_ms,
            current: progress.current,
            open_conflicts: small(progress.open_conflicts as u64),
            conflicts: progress.conflicts,
            skipped_items: inner.all_skipped(),
            failed_items: small(inner.failures().count() as u64),
            failures: inner.failures().take(SHOWN).cloned().collect(),
            can_undo: inner.can_undo,
            entry: (inner.entry.filter(|_| is_end(progress.state))).map(|entry| entry.to_string()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}
