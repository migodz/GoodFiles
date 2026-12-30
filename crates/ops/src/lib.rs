//! File operations. Contract: `gf_contracts::ops`.

// Other systems only run the tests, and use neither what exists for Windows alone nor what
// that needs.
#![cfg_attr(not(windows), allow(dead_code))]

mod archive;
mod arrange;
mod blockers;
mod clipboard;
#[cfg(windows)]
mod com;
mod commands;
mod control;
mod disk;
mod effects;
mod elevated;
mod journal;
mod look;
mod names;
mod paths;
mod recycle;
mod rename;
mod reverse;
mod room;
mod shortcut;
mod stamp;
mod tasks;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod transfer;
mod trouble;
mod work;
mod works;

/// Main function of the helper `goodfiles-elevated.exe`, and the check that a release is signed,
/// see `elevated`.
#[cfg(windows)]
pub use elevated::{is_signed, run_helper};

use commands::{plan, renames, resolve, reversal, taken, with_target};
use control::Speed;
use disk::Disk;
use elevated::Elevated;
use gf_contracts::ops::{
    Blockers, Cancel, CheckNames, CheckTargetNames, ClearJournal, ClearTransfers, Failures,
    FindBlockers, GetFailures, GetJournal, GetJournalChanges, GetRecycleBins, GetRecycled,
    GetSpeedHistory, GetSpeedLimit, ListOperations, OperationList, Pause, ReadProtected,
    RecycleBinChanged, Redirect, Redo, RenameProblems, Resolve, Resume, RetryElevated, RetryFailed,
    SetSpeedLimit, SkipFailed, SpeedLimit, Start, TargetNames, TaskParams, Undo, UndoEntry,
};
use gf_contracts::settings::{GetSettings, SettingsChanged};
use gf_contracts::{Empty, ErrorCode, ErrorInfo};
use gf_runtime::{Builder, Context, Module, Result, data_folder};
use journal::{Journal, Step};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tasks::{Out, Tasks};
use transfer::Rest;

/// Changes and what takes them back run in the order in which the user asked for them.
const LANE: &str = "ops.change";

/// How long undoing waits for quick changes that still run.
const PATIENCE: Duration = Duration::from_secs(5);

/// How often old entries of the journal are looked for. The application can run for weeks.
const FORGET: Duration = if cfg!(test) {
    Duration::from_millis(50)
} else {
    Duration::from_hours(12)
};

const HISTORY_DAYS: &str = "settings.historyDays";
const PROTECTED_FOLDERS: &str = "settings.protectedFolders";

pub struct Ops(Arc<Parts>);

struct Parts {
    /// For the journal.
    folder: PathBuf,
    ready: Mutex<Option<Arc<Ready>>>,
    speed: Arc<Speed>,
    bins: recycle::Bins,
    /// The program ends.
    stopping: AtomicBool,
}

impl Default for Ops {
    fn default() -> Self {
        Self::new(data_folder())
    }
}

impl Ops {
    fn new(folder: PathBuf) -> Self {
        Self(Arc::new(Parts {
            folder,
            ready: Mutex::default(),
            speed: Arc::default(),
            bins: recycle::Bins::new(Box::new(recycle::System)),
            stopping: AtomicBool::new(false),
        }))
    }
}

struct Ready {
    disk: Arc<dyn Disk>,
    journal: Journal,
    tasks: Tasks,
}

impl Parts {
    /// Opens the journal the first time. A failure is reported, and the next command tries it
    /// again: without its journal an operation could not be brought in order after a crash.
    fn ready(&self, context: &Context) -> Result<Arc<Ready>> {
        let mut ready = lock(&self.ready);
        if let Some(ready) = &*ready {
            return Ok(ready.clone());
        }
        let disk = disk::system();
        let journal = Journal::open(&self.folder.join("operations.db"), disk.clone())?;
        let weak = context.downgrade();
        let tasks = Tasks::new(
            disk.clone(),
            journal.clone(),
            self.speed.clone(),
            move |out| {
                if let Some(context) = weak.upgrade() {
                    emit(&context, out);
                }
            },
        );
        let new = Arc::new(Ready {
            disk,
            journal,
            tasks,
        });
        *ready = Some(new.clone());
        Ok(new)
    }

    fn undo(&self, context: &Context, step: Undoing) -> Result<TaskParams> {
        let ready = self.ready(context)?;
        ready.tasks.wait_for_quick(PATIENCE)?;
        let found = match &step {
            Undoing::Latest => ready.journal.undoable()?,
            Undoing::Entry(entry) => Some(ready.journal.undoable_entry(entry)?),
            Undoing::Redo => ready.journal.redoable()?,
        };
        let found = found.ok_or(ErrorCode::NotFound)?;
        let entry = found.entry;
        let (step, passes) = match step {
            Undoing::Latest => (Step::Undo(entry), true),
            Undoing::Entry(_) => (Step::Undo(entry), false),
            Undoing::Redo => (Step::Redo(entry), true),
        };
        let task = ready.tasks.start(reversal(step, found, passes))?;
        Ok(TaskParams { task })
    }

    /// Ends long reading when nobody needs the answer any more.
    fn check(&self, context: &Context) -> impl Fn() -> Result<()> + Sync {
        || {
            if context.window_closed() || self.stopping.load(Relaxed) {
                return Err(ErrorCode::Cancelled.into());
            }
            Ok(())
        }
    }

    /// Forgets old entries of the journal.
    fn expire(&self, context: &Context) -> Result<()> {
        let days = setting(context, HISTORY_DAYS)
            .and_then(|days| days.as_u64())
            .unwrap_or(30);
        if days > 0 {
            let days = u32::try_from(days).unwrap_or(u32::MAX);
            self.ready(context)?.journal.expire(days)?;
        }
        Ok(())
    }
}

enum Undoing {
    Latest,
    Entry(String),
    Redo,
}

impl Module for Ops {
    fn name(&self) -> &'static str {
        "ops"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let this = self.0.clone();
        builder.ordered::<Start>(
            LANE,
            |_| 0,
            move |context, params| {
                let ready = this.ready(context)?;
                let resolve = resolve(context);
                let plan = plan(params.operation, params.origin, &*ready.disk, &resolve)?;
                let task = ready.tasks.start(plan)?;
                Ok(TaskParams { task })
            },
        );
        let this = self.0.clone();
        builder.ordered::<Undo>(
            LANE,
            |_| 0,
            move |context, _| this.undo(context, Undoing::Latest),
        );
        let this = self.0.clone();
        builder.ordered::<UndoEntry>(
            LANE,
            |_| 0,
            move |context, params| this.undo(context, Undoing::Entry(params.entry)),
        );
        let this = self.0.clone();
        builder.ordered::<Redo>(
            LANE,
            |_| 0,
            move |context, _| this.undo(context, Undoing::Redo),
        );
        self.0.clone().register_steering(builder);
        self.0.clone().register_reading(builder);
    }

    fn start(&self, context: &Context) {
        let (this, context) = (Arc::downgrade(&self.0), context.downgrade());
        // Reads the disk and may wait for a drive that is slow.
        std::thread::spawn(move || {
            let mut first = true;
            // Holds nothing while it waits, so that the application can end.
            while let (Some(this), Some(context)) = (this.upgrade(), context.upgrade())
                && !this.stopping.load(Relaxed)
            {
                // What does not work now is reported by the first command that needs it.
                if let Ok(ready) = this.ready(&context) {
                    if std::mem::take(&mut first) {
                        let _ = ready.journal.recover();
                    }
                    let _ = this.expire(&context);
                }
                drop((this, context));
                std::thread::sleep(FORGET);
            }
        });
    }

    fn stop(&self) {
        self.0.stopping.store(true, Relaxed);
        self.0.bins.stop();
        let ready = lock(&self.0.ready).clone();
        if let Some(ready) = ready {
            ready.tasks.stop(Duration::from_millis(800));
        }
    }
}

impl Parts {
    fn register_steering(self: Arc<Self>, builder: &mut Builder) {
        let this = self.clone();
        builder.command::<Pause>(move |context, params| {
            this.ready(context)?.tasks.pause(params.task)?;
            Ok(Empty {})
        });
        let this = self.clone();
        builder.command::<Resume>(move |context, params| {
            this.ready(context)?.tasks.resume(params.task)?;
            Ok(Empty {})
        });
        let this = self.clone();
        builder.command::<Cancel>(move |context, params| {
            this.ready(context)?.tasks.cancel(params.task)?;
            Ok(Empty {})
        });
        let this = self.clone();
        builder.command::<RetryFailed>(move |context, params| {
            let tasks = &this.ready(context)?.tasks;
            tasks.retry(params.task, params.failures.as_deref(), None)?;
            Ok(Empty {})
        });
        let this = self.clone();
        builder.command::<RetryElevated>(move |context, params| {
            let ready = this.ready(context)?;
            let chosen = params.failures.as_deref();
            if ready.tasks.can_retry(params.task, chosen)? {
                let elevated = Elevated::start(window(context))?;
                ready.tasks.retry(params.task, chosen, Some(elevated))?;
            }
            Ok(Empty {})
        });
        let this = self.clone();
        builder.command::<SkipFailed>(move |context, params| {
            let tasks = &this.ready(context)?.tasks;
            tasks.skip(params.task, &params.failures)?;
            Ok(Empty {})
        });
        let this = self.clone();
        builder.command::<Redirect>(move |context, params| {
            let ready = this.ready(context)?;
            ready.tasks.redirect(params.task, |request, origin| {
                let operation = with_target(request, params.target)?;
                plan(operation, origin, &*ready.disk, &resolve(context))
            })?;
            Ok(Empty {})
        });
        let this = self.clone();
        builder.command::<Resolve>(move |context, params| {
            let tasks = &this.ready(context)?.tasks;
            let rest = params.rest.map(|resolution| Rest {
                resolution,
                for_good: params.replace_for_good,
            });
            tasks.resolve(params.task, &params.decisions, rest)?;
            Ok(Empty {})
        });
        let this = self.clone();
        builder.command::<GetSpeedLimit>(move |_, _| {
            Ok(SpeedLimit {
                bytes_per_second: this.speed.limit(),
            })
        });
        builder.command::<SetSpeedLimit>(move |_, params| {
            let limit = params.bytes_per_second;
            if limit.is_some_and(|limit| !limit.is_finite() || limit < 1.0) {
                return Err(ErrorCode::InvalidRequest.into());
            }
            self.speed.set_limit(limit);
            Ok(Empty {})
        });
    }

    fn register_reading(self: Arc<Self>, builder: &mut Builder) {
        let this = self.clone();
        builder.command::<ListOperations>(move |context, _| {
            Ok(OperationList {
                items: this.ready(context)?.tasks.list(),
            })
        });
        let this = self.clone();
        builder.command::<GetFailures>(move |context, params| {
            let limit = params.limit.min(PAGE) as usize;
            let tasks = &this.ready(context)?.tasks;
            Ok(Failures {
                items: tasks.failures(params.task, params.offset as usize, limit)?,
            })
        });
        let this = self.clone();
        builder.command::<GetSpeedHistory>(move |context, params| {
            this.ready(context)?.tasks.speeds(params.task)
        });
        let this = self.clone();
        builder.command::<ClearTransfers>(move |context, _| {
            let ready = this.ready(context)?;
            let kept = ready.tasks.clear();
            ready.journal.clear_transfers(&kept)?;
            Ok(Empty {})
        });
        let this = self.clone();
        builder.command::<GetJournal>(move |context, query| {
            this.ready(context)?.journal.entries(&query)
        });
        let this = self.clone();
        builder.command::<GetJournalChanges>(move |context, query| {
            this.ready(context)?.journal.changes(&query)
        });
        let this = self.clone();
        builder.command::<ClearJournal>(move |context, _| {
            let ready = this.ready(context)?;
            ready.tasks.clear();
            ready.journal.clear()?;
            ready.tasks.forget_entries();
            Ok(Empty {})
        });
        let this = self.clone();
        builder.on::<SettingsChanged>(move |context, change| {
            if change.values.contains_key(HISTORY_DAYS) {
                let (this, context) = (this.clone(), context.clone());
                std::thread::spawn(move || this.expire(&context));
            }
        });
        let this = self.clone();
        builder.command::<GetRecycleBins>(move |context, _| {
            this.bins.all(&this.check(context), tell(context))
        });
        builder.command::<GetRecycled>(move |context, query| {
            self.bins.page(&query, &self.check(context), tell(context))
        });
        builder.command::<FindBlockers>(|_, params| {
            let paths = params.paths.iter().map(|path| paths::from_text(path));
            Ok(Blockers {
                apps: blockers::find(&paths.collect::<Result<Vec<_>>>()?),
            })
        });
        builder.command::<CheckNames>(|context, params| {
            let changes = renames(params.changes, &resolve(context))?;
            Ok(RenameProblems {
                problems: rename::check(&changes, &*disk::system()),
            })
        });
        builder.command::<CheckTargetNames>(|context, params| {
            let items = params.items.iter().map(resolve(context));
            let items = items.collect::<Result<Vec<_>>>()?;
            let folder = paths::from_text(&params.target)?;
            Ok(TargetNames {
                taken: taken(&items, &folder, &*disk::system()),
            })
        });
        builder.command::<ReadProtected>(|context, params| {
            let path = paths::from_text(&params.path)?;
            let allowed = setting(context, PROTECTED_FOLDERS);
            if allowed.is_some_and(|value| value == "never") {
                return Err(ErrorInfo::new(ErrorCode::AccessDenied).at(params.path));
            }
            elevated::read_protected(&path, window(context))
        });
    }
}

/// Largest page of a list.
const PAGE: u32 = 200;

fn emit(context: &Context, out: Out) {
    match out {
        Out::Status(status) => context.emit(*status),
        Out::Items(items) => context.emit(items),
        Out::Checksums(checksums) => context.emit(checksums),
        Out::Differences(differences) => context.emit(differences),
    }
}

fn tell(context: &Context) -> impl Fn(RecycleBinChanged) + Send + 'static {
    let weak = context.downgrade();
    move |change| {
        if let Some(context) = weak.upgrade() {
            context.emit(change);
        }
    }
}

/// The window in front of which Windows asks for more rights.
fn window(context: &Context) -> Option<isize> {
    context.on_window_thread(|window| window).ok()
}

fn setting(context: &Context, name: &str) -> Option<serde_json::Value> {
    let mut settings = context.call::<GetSettings>(Empty {}).ok()?;
    settings.values.remove(name)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
