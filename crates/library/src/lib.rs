//! Tags, notes, favorites and recent items. Contract: `gf_contracts::library`.
//!
//! Everything is stored by path, in one SQLite file. It follows files that GoodFiles moves
//! (`ops.itemsChanged`) and, a little later, those that other applications move, which are
//! recognised by the number that the file system gave them.

mod changes;
mod follow;
mod identity;
mod items;
mod look;
mod paths;
mod recent;
mod store;
mod upper;

use changes::Changes;
use gf_contracts::library::{
    AssignItemTags, ClearRecent, ClearSearchHistory, ClearViews, DeleteTag, Favorites, FindTagged,
    ForgetRecent, ForgetSearch, ForgottenRecent, GetFavorites, GetFolderRecords, GetFrequent,
    GetHiddenFolders, GetRecent, GetRecords, GetSavedSearches, GetSearchHistory, GetTags,
    HiddenFolders, ItemRecords, RecordOpened, RecordSearch, SavedSearches, SearchHistory,
    SetFavorites, SetHiddenFolders, SetItemNote, SetSavedSearches, SetTags, SetView, TagChange,
    TagList, TaggedItems,
};
use gf_contracts::ops::ItemsChanged;
use gf_contracts::search::{GetIndexStatus, IndexStatus};
use gf_contracts::settings::{GetSettings, SettingsChanged};
use gf_contracts::{Empty, ErrorCode, path_from_text};
use gf_runtime::{Builder, Context, Module, Result, data_folder, perf};
use identity::Quiet;
use look::Work;
use recent::{Decisions, Order, Rules};
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use store::{Done, Failure};

pub struct Library(Arc<Inner>);

struct Inner {
    file: PathBuf,
    /// Opened by the first request, so that starting does not wait for it. Never held while
    /// files are looked at or an event is sent.
    data: Mutex<Option<Connection>>,
    /// Whether `data` was opened, for those who must not wait for it.
    opened: AtomicBool,
    /// What happened to files and is not stored yet. The next request does that first, so its
    /// answer is right even when the background is slow.
    happened: Mutex<Happened>,
    /// About recent items and searches. Never held while other modules are asked.
    decisions: Mutex<Decisions>,
    /// Of requests about recent items. Only used while the database is held.
    order: Mutex<Order>,
    work: Mutex<Work>,
    idle: Condvar,
}

#[derive(Default)]
struct Happened {
    /// With the time at which it was reported.
    events: Vec<(ItemsChanged, i64)>,
    /// Requests that only read do not try to store it before this.
    after: Option<Instant>,
}

/// Who uses the database.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Who {
    Reader,
    Writer,
    /// Waits for nobody and tries again later.
    Background,
}

/// How long the database is held while another process writes. Who has to wait longer lets
/// others in between.
const HOLD: Duration = Duration::from_millis(100);

/// How long a request waits for another process.
const PATIENCE: Duration = Duration::from_secs(2);

/// Statements that stay prepared. SQLite would forget those of an operation with many files
/// before they are used again.
const STATEMENTS: usize = 64;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Paths of one request.
const PATHS: usize = 100_000;

impl Default for Library {
    fn default() -> Self {
        Self::new(data_folder().join("library.db"))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn now_ms() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as i64)
}

impl Library {
    pub fn new(file: PathBuf) -> Self {
        Self(Arc::new(Inner {
            file,
            data: Mutex::default(),
            opened: AtomicBool::new(false),
            happened: Mutex::default(),
            decisions: Mutex::default(),
            order: Mutex::default(),
            work: Mutex::default(),
            idle: Condvar::new(),
        }))
    }
}

/// Stores everything that `change` does or nothing of it, and says what has changed.
fn change<T>(
    data: &mut Connection,
    changes: &mut Changes,
    change: impl Fn(&Connection, &mut Changes) -> Done<T>,
) -> Done<T> {
    let all = store::begin(data)?;
    let mut mine = Changes::default();
    let result = change(&all, &mut mine)?;
    all.commit()?;
    changes.add(mine);
    Ok(result)
}

fn is_busy(failure: &Failure) -> bool {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
    let Failure::Database(error) = failure else {
        return false;
    };
    matches!(
        error.sqlite_error_code(),
        Some(DatabaseBusy | DatabaseLocked)
    )
}

impl Inner {
    fn read<T>(&self, context: &Context, ask: impl Fn(&Connection) -> Done<T>) -> Result<T> {
        self.with_as(Who::Reader, context, |data, _| ask(data))
    }

    /// Stores everything that `new` does or nothing of it, after everything that has happened
    /// before.
    fn write<T>(
        &self,
        context: &Context,
        new: impl Fn(&Connection, &mut Changes) -> Done<T>,
    ) -> Result<T> {
        self.with_as(Who::Writer, context, |data, changes| {
            change(data, changes, &new)
        })
    }

    /// Leaves no trace of what the user has just removed.
    fn erase(&self, context: &Context) -> Result<()> {
        self.with_as(Who::Writer, context, |data, _| {
            store::erase(data, &self.file)
        })
    }

    fn behind<T>(
        &self,
        context: &Context,
        ask: impl Fn(&mut Connection, &mut Changes) -> Done<T>,
    ) -> Result<T> {
        self.with_as(Who::Background, context, ask)
    }

    fn with_as<T>(
        &self,
        who: Who,
        context: &Context,
        ask: impl Fn(&mut Connection, &mut Changes) -> Done<T>,
    ) -> Result<T> {
        let start = Instant::now();
        let mut changes = Changes::default();
        let result = loop {
            let mut data = lock(&self.data);
            // Nobody closes what is opened after the end.
            if who == Who::Background && self.is_stopping() {
                return Err(ErrorCode::Cancelled.into());
            }
            let mut result = self.attempt(&mut data, who, &mut changes, &ask);
            if result.as_ref().is_err_and(Failure::is_damage) {
                *data = None;
                store::repair(&self.file)?;
                changes = Changes::all();
                result = self.attempt(&mut data, who, &mut changes, &ask);
            }
            let patient = who != Who::Background && start.elapsed() < PATIENCE;
            if patient && result.as_ref().is_err_and(is_busy) {
                drop(data);
                std::thread::sleep(HOLD / 10);
                continue;
            }
            break result.map_err(|failure| failure.info(&self.file));
        };
        changes.send(context);
        result
    }

    /// A damaged database is repaired first, even when no request has met the damage yet.
    fn back_up(&self, context: &Context) {
        let back_up = || {
            let _quiet = Quiet::begin();
            store::back_up(&self.file, &|| self.is_stopping())
        };
        // What fails is tried again after the next change.
        if back_up().is_err_and(|failure| failure.is_damage())
            && self
                .behind(context, |_, _| store::check(&self.file))
                .is_ok()
        {
            let _ = back_up();
        }
    }

    fn attempt<T>(
        &self,
        data: &mut Option<Connection>,
        who: Who,
        changes: &mut Changes,
        ask: impl Fn(&mut Connection, &mut Changes) -> Done<T>,
    ) -> Done<T> {
        let data = match data {
            Some(data) => data,
            None => {
                let new = store::open(&self.file)?;
                new.busy_timeout(HOLD)?;
                new.set_prepared_statement_cache_capacity(STATEMENTS);
                self.opened.store(true, Ordering::Release);
                data.insert(new)
            }
        };
        let not_now = || {
            let after = lock(&self.happened).after;
            after.is_some_and(|after| after > Instant::now())
        };
        if who != Who::Reader || !not_now() {
            match self.store_what_happened(data, changes) {
                // What cannot be stored now, on a full disk for example, does not keep anyone
                // from reading. A change that would be overtaken by it has to wait.
                Err(failure) if failure.is_damage() || who != Who::Reader => return Err(failure),
                _ => {}
            }
        }
        ask(data, changes)
    }

    fn store_what_happened(&self, data: &mut Connection, changes: &mut Changes) -> Done<()> {
        // Whoever holds the database does this, so the order stays.
        let events = std::mem::take(&mut lock(&self.happened).events);
        if events.is_empty() {
            return Ok(());
        }
        let stored = change(data, changes, |data, changes| {
            for (event, at_ms) in &events {
                follow::store(data, event, *at_ms, changes)?;
            }
            Ok(())
        });
        let mut happened = lock(&self.happened);
        happened.after = None;
        if stored.is_err() {
            // Kept for the next request, before what has happened meanwhile.
            let later = std::mem::replace(&mut happened.events, events);
            happened.events.extend(later);
            happened.after = Some(Instant::now() + HOLD * 10);
        }
        stored
    }
}

/// Nothing is decided where the module does not exist. `None` when it has no answer now.
fn decided<T: Default>(answer: Result<T>) -> Option<T> {
    match answer {
        Err(error) if error.code == ErrorCode::UnknownCommand => Some(T::default()),
        answer => answer.ok(),
    }
}

impl Inner {
    /// Asks the modules that own these decisions. Without an answer the last one counts.
    fn rules(&self, context: &Context) -> Rules {
        loop {
            let announced = lock(&self.decisions).announced;
            let settings = context.call::<GetSettings>(Empty {});
            let settings = decided(settings.map(|settings| settings.values));
            let excluded = context.call::<GetIndexStatus>(Empty {});
            let excluded = decided(excluded.map(|status| status.excluded));
            let (rules, differ) = {
                let mut decisions = lock(&self.decisions);
                if decisions.announced != announced {
                    continue;
                }
                decisions.settings = settings.or(decisions.settings.take());
                decisions.excluded = excluded.or(decisions.excluded.take());
                decisions.apply()
            };
            if differ {
                Changes::lists().send(context);
            }
            return rules;
        }
    }

    /// Uses only what the events say: whoever sends them waits for this.
    fn register_decisions(self: &Arc<Self>, builder: &mut Builder) {
        let this = self.clone();
        builder.on::<SettingsChanged>(move |context, event| {
            let differ = lock(&this.decisions).settings_changed(event);
            if differ {
                Changes::lists().send(context);
            }
        });

        let this = self.clone();
        builder.on::<IndexStatus>(move |context, status| {
            let differ = lock(&this.decisions).excluded_changed(status.excluded);
            if differ {
                Changes::lists().send(context);
            }
        });
    }
}

impl Module for Library {
    fn name(&self) -> &'static str {
        "library"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        self.0.register_items(builder);
        self.0.register_lists(builder);
        self.0.register_decisions(builder);

        let this = self.0.clone();
        builder.on::<ItemsChanged>(move |context, event| {
            // Nothing is stored yet, so nothing has to follow.
            if !this.opened.load(Ordering::Acquire) && store::is_new(&this.file) {
                return;
            }
            lock(&this.happened).events.push((event, now_ms()));
            this.wake_at(context, Instant::now() + look::GATHER, false);
        });
    }

    fn stop(&self) {
        let end = Instant::now() + Duration::from_millis(800);
        let work = {
            let mut work = lock(&self.0.work);
            work.stopping = true;
            // It may wait until it can look at a file again.
            self.0.idle.notify_all();
            work
        };
        let limit = end.saturating_duration_since(Instant::now());
        let busy = |work: &mut Work| work.running;
        drop(self.0.idle.wait_timeout_while(work, limit, busy));
        loop {
            let data = match self.0.data.try_lock() {
                Ok(data) => Some(data),
                Err(TryLockError::Poisoned(error)) => Some(error.into_inner()),
                Err(TryLockError::WouldBlock) => None,
            };
            let late = Instant::now() >= end;
            if let Some(mut data) = data {
                let left = !lock(&self.0.happened).events.is_empty();
                let store = |data: &mut _| {
                    let changes = &mut Changes::default();
                    self.0.attempt(data, Who::Writer, changes, |_, _| Ok(()))
                };
                let busy = left && store(&mut data).is_err_and(|failure| is_busy(&failure));
                if !busy || late {
                    *data = None;
                    return;
                }
            }
            if late {
                return;
            }
            std::thread::sleep(HOLD / 10);
        }
    }
}

/// Fails for requests that no interface would send.
fn check(paths: &[String]) -> Result<()> {
    if paths.len() > PATHS {
        return Err(ErrorCode::TooLarge.into());
    }
    Ok(())
}

impl Inner {
    fn register_items(self: &Arc<Self>, builder: &mut Builder) {
        let this = self.clone();
        builder.command::<GetTags>(move |context, _| {
            let tags = this.read(context, items::tags)?;
            Ok(TagList { tags })
        });

        let this = self.clone();
        builder.ordered::<SetTags>(LANE, zero, move |context, params| {
            this.write(context, |data, changes| {
                items::set_tags(data, &params.tags, changes)
            })?;
            this.wake(context, false);
            Ok(TagChange::default())
        });

        let this = self.clone();
        builder.ordered::<DeleteTag>(LANE, zero, move |context, params| {
            this.write(context, |data, changes| {
                items::delete_tag(data, &params.tag, changes)
            })?;
            this.wake(context, false);
            Ok(TagChange::default())
        });

        let this = self.clone();
        builder.ordered::<AssignItemTags>(LANE, zero, move |context, params| {
            check(&params.paths)?;
            this.write(context, |data, changes| {
                items::assign(data, &params, changes)
            })?;
            this.wake(context, false);
            Ok(TagChange::default())
        });

        let this = self.clone();
        builder.ordered::<SetItemNote>(LANE, zero, move |context, params| {
            this.write(context, |data, changes| {
                items::set_note(data, &params.path, &params.note, changes)
            })?;
            this.wake(context, false);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.ordered::<SetView>(LANE, zero, move |context, params| {
            this.write(context, |data, changes| {
                items::set_view(data, &params.path, &params.view, changes)
            })?;
            this.wake(context, false);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.ordered::<ClearViews>(LANE, zero, move |context, _| {
            this.write(context, items::clear_views)?;
            this.wake(context, false);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.command::<FindTagged>(move |context, params| {
            let items = this.read(context, |data| items::tagged(data, &params.tag))?;
            this.wake(context, true);
            Ok(TaggedItems { items, view: None })
        });

        let this = self.clone();
        builder.command::<GetRecords>(move |context, params| {
            check(&params.paths)?;
            let items = this.read(context, |data| items::records(data, &params.paths))?;
            this.wake(context, true);
            Ok(ItemRecords { items })
        });

        let this = self.clone();
        builder.command::<GetFolderRecords>(move |context, params| {
            let items = this.read(context, |data| items::in_folder(data, &params.path))?;
            this.wake(context, true);
            Ok(ItemRecords { items })
        });

        let this = self.clone();
        builder.command::<GetFavorites>(move |context, _| {
            let items = this.read(context, items::favorites)?;
            this.wake(context, true);
            Ok(Favorites { items })
        });

        let this = self.clone();
        builder.ordered::<SetFavorites>(LANE, zero, move |context, params| {
            check(&params.paths)?;
            this.write(context, |data, changes| {
                items::set_list(data, "favorites", &params.paths, changes)
            })?;
            this.wake(context, false);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.command::<GetHiddenFolders>(move |context, _| {
            let paths = this.read(context, |data| items::list(data, "hidden"))?;
            this.wake(context, true);
            Ok(HiddenFolders { paths })
        });

        let this = self.clone();
        builder.ordered::<SetHiddenFolders>(LANE, zero, move |context, params| {
            check(&params.paths)?;
            this.write(context, |data, changes| {
                items::set_list(data, "hidden", &params.paths, changes)
            })?;
            this.wake(context, false);
            Ok(Empty {})
        });
    }

    fn register_lists(self: &Arc<Self>, builder: &mut Builder) {
        let this = self.clone();
        builder.command::<GetRecent>(move |context, params| {
            let rules = this.rules(context);
            let found = this.read(context, |data| {
                recent::latest(data, &rules, now_ms(), params.folders, params.limit)
            })?;
            this.wake(context, true);
            Ok(found)
        });

        let this = self.clone();
        builder.command::<GetFrequent>(move |context, params| {
            let rules = this.rules(context);
            let found = this.read(context, |data| {
                recent::frequent(data, &rules, now_ms(), params.limit)
            })?;
            this.wake(context, true);
            Ok(found)
        });

        let this = self.clone();
        // In no lane: a drive can take its time, and neither other files nor the end of the
        // application wait for that. `Order` keeps the right result.
        builder.command::<RecordOpened>(move |context, params| {
            check(&params.paths)?;
            let opened_ms = now_ms() - (perf::now_ms() - context.arrived_ms()) as i64;
            let opened: Vec<(String, bool)> = params
                .paths
                .into_iter()
                .filter_map(|path| {
                    let metadata = std::fs::metadata(path_from_text(&path)).ok()?;
                    Some((path, metadata.is_dir()))
                })
                .collect();
            let rules = this.rules(context);
            if rules.off {
                return Ok(Empty {});
            }
            this.write(context, |data, changes| {
                let mut order = lock(&this.order);
                let opened = order.latest(&opened, |(path, _)| path, context.arrived_ms());
                recent::expire(data, &rules, now_ms())?;
                let last_ms = recent::last(data, now_ms())?;
                let first_ms = order.place(
                    context.arrived_ms(),
                    opened_ms,
                    opened.len() as i64,
                    last_ms,
                );
                recent::record(data, &opened, &rules, first_ms, changes)
            })?;
            this.wake(context, false);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.ordered::<ForgetRecent>(LANE, zero, move |context, params| {
            check(&params.paths)?;
            this.write(context, |data, changes| {
                let mut order = lock(&this.order);
                let paths = order.latest(&params.paths, |path| path, context.arrived_ms());
                recent::forget(data, &paths, changes)
            })?;
            this.erase(context)?;
            Ok(ForgottenRecent::default())
        });

        let this = self.clone();
        builder.ordered::<ClearRecent>(LANE, zero, move |context, params| {
            let since_ms = params.since_ms.unwrap_or(i64::MIN);
            this.write(context, |data, changes| {
                let mut order = lock(&this.order);
                // What arrived before this and is not recorded yet was used just now, so it is
                // forgotten in any case.
                let keep = order.clear(context.arrived_ms());
                recent::clear(data, since_ms, &keep, changes)
            })?;
            this.erase(context)?;
            Ok(Empty {})
        });

        let this = self.clone();
        builder.command::<GetSavedSearches>(move |context, _| {
            let searches = this.read(context, recent::saved)?;
            Ok(SavedSearches { searches })
        });

        let this = self.clone();
        builder.ordered::<SetSavedSearches>(LANE, zero, move |context, params| {
            this.write(context, |data, changes| {
                recent::set_saved(data, &params.searches, changes)
            })?;
            this.wake(context, false);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.command::<GetSearchHistory>(move |context, params| {
            let rules = this.rules(context);
            let texts = this.read(context, |data| {
                recent::searches(data, &rules, now_ms(), params.limit)
            })?;
            Ok(SearchHistory { texts })
        });

        let this = self.clone();
        builder.ordered::<RecordSearch>(LANE, zero, move |context, params| {
            this.write(context, |data, changes| {
                recent::record_search(data, &params.text, now_ms(), changes)
            })?;
            this.wake(context, false);
            Ok(Empty {})
        });

        let this = self.clone();
        builder.ordered::<ForgetSearch>(LANE, zero, move |context, params| {
            this.write(context, |data, changes| {
                recent::forget_search(data, &params.text, changes)
            })?;
            this.erase(context)?;
            Ok(Empty {})
        });

        let this = self.clone();
        builder.ordered::<ClearSearchHistory>(LANE, zero, move |context, _| {
            this.write(context, recent::clear_searches)?;
            this.erase(context)?;
            Ok(Empty {})
        });
    }
}

/// Lane of everything that changes something: what was done later stays.
const LANE: &str = "library";

fn zero<T>(_: &T) -> u32 {
    0
}

#[cfg(test)]
mod tests;
