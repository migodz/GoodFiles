//! Undoing while a quick change still runs. Which change is the latest is only known when that is
//! over, so the operation begins, waits as one that the user can see and cancel, and finds out then
//! what it has to do. Requests after it are not held up.

use super::report::is_end;
use super::{Plan, Shared, Task, Tasks, Turn};
use crate::commands::reversal;
use crate::journal::{Journal, Reversal, Step, Until};
use gf_contracts::ops::{OperationState, OperationStep};
use gf_contracts::{ErrorCode, TaskId};
use gf_runtime::Result;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long it waits for one that waits for the user itself.
const PATIENCE: Duration = Duration::from_secs(5);

/// What to undo or to do again.
#[derive(Debug, Clone)]
pub enum Wanted {
    Latest,
    Entry(String),
    Redo,
}

impl Wanted {
    fn find(&self, journal: &Journal, known: Option<&Until>) -> Result<Reversal> {
        let found = match self {
            Self::Latest => journal.undoable_until(known)?,
            Self::Entry(entry) => Some(journal.undoable_entry(entry)?),
            Self::Redo => journal.redoable_until(known)?,
        };
        found.ok_or_else(|| ErrorCode::NotFound.into())
    }

    fn plan(&self, found: Reversal) -> Plan {
        let step = match self {
            Self::Latest | Self::Entry(_) => Step::Undo(found.entry),
            Self::Redo => Step::Redo(found.entry),
        };
        reversal(step, found, !matches!(self, Self::Entry(_)))
    }
}

/// What has to be found out when it is the turn of an operation.
pub(super) struct Later {
    wanted: Wanted,
    /// The latest entry when the user asked, and all operations that were begun until then. Some of
    /// these make their entries only now.
    last: u64,
    earlier: Vec<Arc<Task>>,
}

impl Tasks {
    /// Undoes something, or does it again, after everything quick that was begun before.
    pub fn turn_back(&self, wanted: Wanted) -> Result<TaskId> {
        let journal = &self.0.journal;
        let earlier: Vec<_> = self.0.lock().tasks.values().cloned().collect();
        let running: Vec<_> = earlier.iter().filter(|task| task.is_quick()).collect();
        let Some(latest) = running.last() else {
            let found = wanted.find(journal, None)?;
            return self.start(wanted.plan(found));
        };
        // As good as can be told now.
        let about = |step| {
            let latest = running.iter().rev().find(|task| task.step == step)?;
            Some(latest.lock().summary.clone())
        };
        let summary = match &wanted {
            Wanted::Entry(entry) => Some(journal.summary(entry)?),
            Wanted::Latest => about(OperationStep::Do),
            Wanted::Redo => about(OperationStep::Undo),
        };
        let unknown = Reversal {
            entry: 0,
            summary: summary.unwrap_or_else(|| latest.lock().summary.clone()),
            effects: vec![],
        };
        let plan = wanted.plan(unknown);
        let last = journal.last()?;
        self.begin(
            plan,
            Some(Later {
                wanted,
                last,
                earlier,
            }),
        )
    }
}

impl Shared {
    /// Waits for the turn of an operation and finds out what it has to do.
    pub(super) fn find(&self, task: &Task, later: &Later) -> Result<Turn> {
        self.wait_for_earlier(task, &later.earlier)?;
        let made = later.earlier.iter().filter_map(|task| task.lock().makes);
        let known = Until {
            last: later.last,
            also: made.collect(),
        };
        let found = later.wanted.find(&self.journal, Some(&known))?;
        let plan = later.wanted.plan(found);
        let mut inner = task.lock();
        (inner.summary, inner.next) = (plan.summary, plan.step);
        drop(inner);
        self.tell(task);
        Ok(Turn::first(plan.work))
    }

    fn wait_for_earlier(&self, task: &Task, earlier: &[Arc<Task>]) -> Result<()> {
        let attempt = task.lock().attempt.clone();
        let mut since: Option<Instant> = None;
        let mut state = self.lock();
        while !attempt.control.is_cancelled() {
            let running: Vec<_> = earlier.iter().filter(|task| task.is_quick()).collect();
            if running.is_empty() {
                return Ok(());
            }
            if !running.iter().any(|task| task.waits_for_user()) {
                since = None;
            } else if since.get_or_insert_with(Instant::now).elapsed() > PATIENCE {
                return Err(ErrorCode::InUse.into());
            }
            // Nobody tells when it is cancelled, or when another one waits for the user.
            state = self
                .ended
                .wait_timeout(state, Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        Err(ErrorCode::Cancelled.into())
    }
}

impl Task {
    /// Changes something, and is over soon. The next one that is undone can follow from it.
    fn is_quick(&self) -> bool {
        let quick = self.recorded && (!self.heavy || self.step != OperationStep::Do);
        quick && !is_end(self.lock().attempt.state())
    }

    fn waits_for_user(&self) -> bool {
        let attempt = self.lock().attempt.clone();
        attempt.control.is_paused() || attempt.state() == OperationState::NeedsDecision
    }
}
