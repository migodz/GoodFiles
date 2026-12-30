//! The requests that run, from their start to the one update that ends them.

use crate::consent::Granted;
use gf_contracts::ai::{AiProgress, AiUpdate, ModelPlace};
use gf_contracts::{ErrorCode, TaskId};
use gf_runtime::{CancelToken, Context, Result, WindowId};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

/// Of one window at the same time; others wait.
const MOST: usize = 3;
const LOOK: Duration = Duration::from_millis(50);

/// Receives the results of a task.
pub type Report<'a> = &'a (dyn Fn(AiUpdate) + Sync);

#[derive(Default)]
pub struct Tasks {
    entries: Mutex<Vec<Entry>>,
    ended: Condvar,
    next: AtomicU32,
}

/// What a task was started on. It ends when the user changes that.
#[derive(Debug)]
pub struct Basis {
    pub place: ModelPlace,
    pub granted: Vec<Granted>,
    /// Folders that were closed when it began to read.
    pub excluded: OnceLock<Vec<String>>,
}

impl Basis {
    pub fn new(place: ModelPlace, granted: Vec<Granted>) -> Arc<Self> {
        Arc::new(Self {
            place,
            granted,
            excluded: OnceLock::new(),
        })
    }
}

struct Entry {
    task: TaskId,
    window: WindowId,
    basis: Arc<Basis>,
    cancel: CancelToken,
    running: bool,
}

/// A task in the list, for as long as it is held.
pub struct Listed {
    tasks: Arc<Tasks>,
    pub task: TaskId,
    pub cancel: CancelToken,
}

impl Drop for Listed {
    fn drop(&mut self) {
        self.tasks.lock().retain(|entry| entry.task != self.task);
        self.tasks.ended.notify_all();
    }
}

impl Tasks {
    fn lock(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The caller asks afterwards whether the window is still open and AI still on: either the
    /// one who ends them finds the task here, or the caller finds out.
    pub fn list(self: &Arc<Self>, window: WindowId, basis: Arc<Basis>) -> Listed {
        let task = TaskId(self.next.fetch_add(1, Ordering::Relaxed) + 1);
        let cancel = CancelToken::new();
        self.lock().push(Entry {
            task,
            window,
            basis,
            cancel: cancel.clone(),
            running: false,
        });
        Listed {
            tasks: self.clone(),
            task,
            cancel,
        }
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    pub fn cancel(&self, task: TaskId, window: WindowId) {
        self.cancel_where(|entry| entry.task == task && entry.window == window);
    }

    pub fn cancel_window(&self, window: WindowId) {
        self.cancel_where(|entry| entry.window == window);
    }

    pub fn cancel_place(&self, place: ModelPlace) {
        self.cancel_where(|entry| entry.basis.place == place);
    }

    pub fn cancel_granted(&self, withdrawn: impl Fn(&Granted) -> bool) {
        self.cancel_where(|entry| entry.basis.granted.iter().any(&withdrawn));
    }

    /// Ends the tasks that began before one of these folders was closed.
    pub fn close(&self, excluded: &[String]) {
        self.cancel_where(|entry| {
            let before = entry.basis.excluded.get();
            before.is_some_and(|before| excluded.iter().any(|folder| !before.contains(folder)))
        });
    }

    pub fn cancel_all(&self) {
        self.cancel_where(|_| true);
    }

    fn cancel_where(&self, which: impl Fn(&Entry) -> bool) {
        let entries = self.lock();
        for entry in entries.iter().filter(|entry| which(entry)) {
            entry.cancel.cancel();
        }
        drop(entries);
        self.ended.notify_all();
    }

    fn wait_for_turn(&self, listed: &Listed, window: WindowId) -> Result<()> {
        let mut entries = self.lock();
        loop {
            listed.cancel.check()?;
            let running = |entry: &&Entry| entry.window == window && entry.running;
            if entries.iter().filter(running).count() < MOST {
                let own = entries.iter_mut().find(|entry| entry.task == listed.task);
                if let Some(own) = own {
                    own.running = true;
                }
                return Ok(());
            }
            let waited = self.ended.wait_timeout(entries, LOOK);
            entries = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

/// Does the work on a thread of its own. `work` returns whether something was left out, and
/// sends its results through the function that it gets. `finished` runs before the window is
/// told, with a task that ended well.
pub fn run(
    ctx: &Context,
    listed: Listed,
    work: impl FnOnce(&Context, &CancelToken, Report) -> Result<bool> + Send + 'static,
    finished: impl FnOnce(TaskId) + Send + 'static,
) -> Result<TaskId> {
    let task = listed.task;
    let ctx = ctx.clone();
    let run = move || {
        let send = |update| ctx.emit_to_window(AiProgress { task, update });
        let cancel = &listed.cancel;
        let report = |update| {
            if !cancel.is_cancelled() {
                send(update);
            }
        };
        let result = listed
            .tasks
            .wait_for_turn(&listed, ctx.window())
            .and_then(|()| {
                catch_unwind(AssertUnwindSafe(|| work(&ctx, cancel, &report)))
                    .unwrap_or_else(|_| Err(ErrorCode::Internal.into()))
            });
        // Whatever else went wrong after that is a consequence.
        send(match cancel.check().and(result) {
            Ok(truncated) => {
                finished(task);
                AiUpdate::Done { truncated }
            }
            Err(error) => AiUpdate::Failed { error },
        });
    };
    std::thread::Builder::new()
        .name("ai task".into())
        .spawn(run)
        .map_err(|_| ErrorCode::OutOfMemory)?;
    Ok(task)
}
