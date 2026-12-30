//! Runs operations side by side, and keeps them for the list of transfers.
//!
//! Each operation has a thread of its own. Those that read or write much data wait for one of a
//! few places; an operation that is paused or waits for a decision gives its place away.

mod report;
#[cfg(test)]
mod tests;

use crate::control::{Control, Speed};
use crate::disk::Disk;
use crate::effects::{Effect, Recorder};
use crate::elevated::{Elevated, Records};
use crate::journal::{End, Journal, Running, Step};
use crate::transfer::Conflicts;
use crate::work::{Tools, Work};
use gf_contracts::ops::{
    Checksums, ConflictDecision, Differences, ItemFailure, ItemsChanged, OperationState,
    OperationStatus, OperationStep, OperationSummary, Resolution,
};
use gf_contracts::{ErrorCode, ErrorInfo, TaskId};
use gf_runtime::Result;
use report::{Attempt, Reporter, SHOWN, is_end};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Operations with much data that run at the same time.
const PLACES: usize = 3;

/// Finished operations that can still be seen.
const KEPT: usize = 100;

/// An operation that is ready to begin.
pub struct Plan {
    pub summary: OperationSummary,
    pub step: Step,
    pub work: Box<dyn Work>,
    /// Reads or writes much data.
    pub heavy: bool,
    /// Changes files, and is recorded in the journal.
    pub recorded: bool,
    /// Decides conflicts in advance.
    pub rest: Option<Resolution>,
    /// The latest change was wanted, whichever it is. When it cannot be taken back, the next
    /// request is for the one before.
    pub passes: bool,
}

/// What the operations tell.
pub enum Out {
    Status(Box<OperationStatus>),
    Items(ItemsChanged),
    Checksums(Checksums),
    Differences(Differences),
}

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
    summary: OperationSummary,
    step: OperationStep,
    heavy: bool,
    recorded: bool,
    passes: bool,
    inner: Mutex<Inner>,
    /// Keeps the statuses in order.
    telling: Mutex<()>,
}

struct Inner {
    attempt: Arc<Attempt>,
    /// Not there while it runs, and once there is nothing left to try.
    work: Option<Box<dyn Work>>,
    /// For the next attempt.
    next: Step,
    elevated: Option<Arc<Elevated>>,
    /// The thread has begun.
    begun: bool,
    failures: Vec<ErrorInfo>,
    can_undo: bool,
}

/// How an attempt ended.
struct Ended {
    state: OperationState,
    failures: Vec<ErrorInfo>,
    /// The operation as a whole failed for this reason.
    whole: Option<ErrorInfo>,
    /// Those that were finished.
    items: u32,
    can_undo: bool,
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
        let mut state = self.0.lock();
        if state.stopping {
            return Err(ErrorCode::Unavailable.into());
        }
        state.last += 1;
        let id = state.last;
        let task = Arc::new(Task {
            id,
            summary: plan.summary,
            step: match plan.step {
                Step::Do | Step::Again(_) => OperationStep::Do,
                Step::Undo(_) => OperationStep::Undo,
                Step::Redo(_) => OperationStep::Redo,
            },
            heavy: plan.heavy,
            recorded: plan.recorded,
            passes: plan.passes,
            inner: Mutex::new(Inner {
                attempt: self.0.attempt(Conflicts::new(plan.rest)),
                work: Some(plan.work),
                next: plan.step,
                elevated: None,
                begun: false,
                failures: vec![],
                can_undo: false,
            }),
            telling: Mutex::default(),
        });
        state.tasks.insert(id, task.clone());
        let ended = |task: &&Arc<Task>| is_end(task.lock().attempt.state());
        let old: Vec<u32> = state.tasks.values().filter(ended).map(|t| t.id).collect();
        for id in old.iter().take(old.len().saturating_sub(KEPT)) {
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

    pub fn resume(&self, task: TaskId) -> Result<()> {
        let task = self.active(task)?;
        if task.lock().attempt.control.is_paused() {
            self.0.queue(&task);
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
        rest: Option<Resolution>,
    ) -> Result<()> {
        let task = self.active(task)?;
        let attempt = task.lock().attempt.clone();
        attempt.conflicts.decide(decisions, rest)?;
        self.0.tell(&task);
        Ok(())
    }

    /// Tries what failed again, with the rights of an administrator if they are given.
    pub fn retry(&self, task: TaskId, elevated: Option<Elevated>) -> Result<()> {
        let task = self.get(task)?;
        {
            let mut inner = task.lock();
            check_retry(&inner)?;
            let conflicts = inner.attempt.conflicts.again();
            inner.attempt = self.0.attempt(conflicts);
            inner.elevated = elevated.map(Arc::new);
            inner.begun = false;
        }
        self.0.tell(&task);
        self.0.queue(&task);
        Ok(())
    }

    /// Whether [`Tasks::retry`] makes sense, to know it before the user is asked for more
    /// rights.
    pub fn can_retry(&self, task: TaskId) -> Result<()> {
        check_retry(&self.get(task)?.lock())
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<OperationStatus> {
        let tasks: Vec<_> = self.0.lock().tasks.values().cloned().collect();
        tasks.iter().map(|task| task.status()).collect()
    }

    pub fn failures(&self, task: TaskId, offset: usize, limit: usize) -> Result<Vec<ItemFailure>> {
        let task = self.get(task)?;
        let inner = task.lock();
        Ok(listed(&inner.failures, offset, limit))
    }

    /// Waits until quick changes and other undoing are over, because the latest change is not
    /// known before. Fails with `inUse` when that takes too long.
    pub fn wait_for_quick(&self, limit: Duration) -> Result<()> {
        let quick = |state: &mut State| {
            state.tasks.values().any(|task| {
                let quick = task.recorded && (!task.heavy || task.step != OperationStep::Do);
                quick && !is_end(task.lock().attempt.state())
            })
        };
        let (_state, wait) = self
            .0
            .ended
            .wait_timeout_while(self.0.lock(), limit, quick)
            .unwrap_or_else(|e| e.into_inner());
        if wait.timed_out() {
            return Err(ErrorCode::InUse.into());
        }
        Ok(())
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

fn check_retry(inner: &Inner) -> Result<()> {
    if is_end(inner.attempt.state()) && inner.work.is_some() {
        Ok(())
    } else {
        Err(ErrorCode::InvalidRequest.into())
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

    fn send(&self, out: Out) {
        (self.out)(out);
    }

    fn tell(&self, task: &Task) {
        let _order = task.telling.lock().unwrap_or_else(|e| e.into_inner());
        self.send(Out::Status(Box::new(task.status())));
    }

    /// Lets the operation begin or go on, once there is a place for it.
    fn queue(self: &Arc<Self>, task: &Arc<Task>) {
        if !task.heavy {
            return self.go(task);
        }
        task.lock().attempt.set_queued(true);
        let mut state = self.lock();
        if !state.placed.contains(&task.id) && !state.waiting.contains(&task.id) {
            state.waiting.push_back(task.id);
        }
        drop(state);
        self.tell(task);
        self.fill();
    }

    /// Gives free places away.
    fn fill(self: &Arc<Self>) {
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
    fn waits(self: &Arc<Self>, task: &Task, waits: bool) {
        if waits {
            return self.leave(task);
        }
        let mut state = self.lock();
        if task.heavy && !task.lock().attempt.control.is_paused() {
            state.placed.insert(task.id);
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
            self.end(task, None, Ended::failed(ErrorCode::Internal.into()));
        }
    }

    fn cancel(self: &Arc<Self>, task: &Arc<Task>) {
        let mut inner = task.lock();
        inner.attempt.control.cancel();
        let waits = !is_end(inner.attempt.state()) && !inner.begun;
        if waits {
            inner.attempt.set_state(OperationState::Cancelled);
            inner.work = None;
        }
        drop(inner);
        if waits {
            self.ended(task);
        }
    }

    fn run(self: &Arc<Self>, task: &Task) {
        let mut inner = task.lock();
        let attempt = inner.attempt.clone();
        let elevated = inner.elevated.take();
        let Some(mut work) = inner.work.take() else {
            return;
        };
        drop(inner);
        attempt.set_state(OperationState::Preparing);
        let reporter = Reporter::new(self, task, attempt.clone());
        let result = std::thread::scope(|scope| {
            scope.spawn(|| reporter.run());
            let result = catch_unwind(AssertUnwindSafe(|| {
                self.carry_out(task, &attempt, &mut *work, &reporter, elevated)
            }));
            reporter.close();
            result
        });
        let ended = result.unwrap_or_else(|_| {
            // The operation was dropped, as after a crash of the whole application.
            let _ = self.journal.recover();
            Ended::failed(ErrorCode::Internal.into())
        });
        self.end(task, Some(work), ended);
    }

    fn carry_out(
        &self,
        task: &Task,
        attempt: &Attempt,
        work: &mut dyn Work,
        reporter: &Reporter<'_>,
        elevated: Option<Arc<Elevated>>,
    ) -> Ended {
        let mut disk = self.disk.clone();
        if let Some(elevated) = &elevated {
            disk = elevated.clone();
            // What an attempt like this left behind when it broke off.
            let _ = self.journal.recover_on(&*disk);
        }
        let step = task.lock().next;
        let running = if task.recorded {
            match self.journal.begin_on(&task.summary, step, disk.clone()) {
                Ok(running) => Some(running),
                Err(error) => return Ended::failed(error),
            }
        } else {
            None
        };
        let recorder: &dyn Recorder = running.as_ref().map_or(&Unrecorded, |r| r);
        let while_there = elevated
            .as_deref()
            .map(|elevated| Records { recorder, elevated });
        let result = work.run(&Tools {
            disk: &*disk,
            control: &attempt.control,
            recorder: while_there.as_ref().map_or(recorder, |records| records),
            watch: reporter,
            conflicts: &attempt.conflicts,
        });
        let ended = Ended::of(result, attempt.control.items());
        let Some(running) = running else {
            return ended;
        };
        let ended = self.close(task, step, running, ended, elevated);
        if let (Some(error), Step::Undo(entry) | Step::Redo(entry)) = (&ended.whole, step)
            && matches!(error.code, ErrorCode::Changed | ErrorCode::NoRecycleBin)
            && task.passes
        {
            let _ = self.journal.pass_over(entry);
        }
        ended
    }

    /// Completes the record of an operation.
    fn close(
        &self,
        task: &Task,
        step: Step,
        running: Running,
        mut ended: Ended,
        elevated: Option<Arc<Elevated>>,
    ) -> Ended {
        let entry = running.entry();
        if step == Step::Do {
            task.lock().next = Step::Again(entry);
        }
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
                ended.can_undo = false;
                return ended;
            }
            drop(running);
            None
        } else {
            let end = match ended.state {
                OperationState::Done => End::Done,
                OperationState::Partial => End::Partial,
                OperationState::Cancelled => End::Cancelled,
                _ => End::Failed,
            };
            running.finish(end, ended.items).ok()
        };
        ended.can_undo = finished.unwrap_or_else(|| {
            let _ = self.journal.recover();
            self.journal.undoable_entry(&entry.to_string()).is_ok()
        });
        ended
    }

    fn end(self: &Arc<Self>, task: &Task, work: Option<Box<dyn Work>>, ended: Ended) {
        let mut inner = task.lock();
        let again = matches!(
            ended.state,
            OperationState::Partial | OperationState::Failed
        );
        inner.work = work.filter(|_| again);
        inner.failures = ended.failures;
        inner.can_undo = ended.can_undo;
        inner.attempt.set_state(ended.state);
        drop(inner);
        self.ended(task);
    }

    fn ended(self: &Arc<Self>, task: &Task) {
        self.tell(task);
        // Under the lock, so that nobody misses it who has just looked.
        let state = self.lock();
        self.ended.notify_all();
        drop(state);
        self.leave(task);
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Ended {
    /// `items` counts the failed ones, too.
    fn of(result: Result<Vec<ErrorInfo>>, items: u64) -> Self {
        match result {
            Ok(failures) => {
                let done = items.saturating_sub(failures.len() as u64);
                Self {
                    state: match (failures.is_empty(), done) {
                        (true, _) => OperationState::Done,
                        (false, 0) => OperationState::Failed,
                        (false, _) => OperationState::Partial,
                    },
                    failures,
                    whole: None,
                    items: u32::try_from(done).unwrap_or(u32::MAX),
                    can_undo: false,
                }
            }
            Err(error) if error.code == ErrorCode::Cancelled => Self {
                state: OperationState::Cancelled,
                failures: vec![],
                whole: None,
                items: u32::try_from(items).unwrap_or(u32::MAX),
                can_undo: false,
            },
            Err(error) => Self {
                items: u32::try_from(items).unwrap_or(u32::MAX),
                ..Self::failed(error)
            },
        }
    }

    fn failed(error: ErrorInfo) -> Self {
        Self {
            state: OperationState::Failed,
            failures: vec![error.clone()],
            whole: Some(error),
            items: 0,
            can_undo: false,
        }
    }
}

impl Task {
    fn status(&self) -> OperationStatus {
        let inner = self.lock();
        let progress = inner.attempt.progress();
        let small = |number: u64| u32::try_from(number).unwrap_or(u32::MAX);
        OperationStatus {
            task: TaskId(self.id),
            operation: self.summary.clone(),
            step: self.step,
            state: progress.state,
            paused: None,
            has_changes: false,
            done_items: small(progress.done_items),
            total_items: small(progress.total_items),
            done_bytes: progress.done_bytes as f64,
            total_bytes: progress.total_bytes as f64,
            bytes_per_second: progress.bytes_per_second,
            remaining_ms: progress.remaining_ms,
            current: progress.current,
            open_conflicts: small(progress.conflicts.len() as u64),
            conflicts: progress.conflicts,
            failed_items: small(inner.failures.len() as u64),
            failures: listed(&inner.failures, 0, SHOWN),
            can_undo: inner.can_undo,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn listed(failures: &[ErrorInfo], offset: usize, limit: usize) -> Vec<ItemFailure> {
    let numbered = failures.iter().enumerate().skip(offset).take(limit);
    let failure = |(number, error): (usize, &ErrorInfo)| ItemFailure {
        id: u32::try_from(number).unwrap_or(u32::MAX),
        error: error.clone(),
    };
    numbered.map(failure).collect()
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
