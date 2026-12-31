//! Record of what operations did, kept in a database file. It answers three questions: what
//! can be undone and how, what happened in the past, and what a crash left unfinished.
//!
//! Undoing works on effects. To undo an entry, take its [`Reversal`], check every effect
//! against the disk, begin an operation with [`Step::Undo`] and make the opposite changes from
//! the last to the first. The journal recognises each opposite change when it is settled, so
//! an undo that breaks off can be continued. Redoing is the same with the effects of undoing.

mod history;
mod recover;
mod running;
#[cfg(test)]
#[cfg(not(windows))]
mod steps;
mod store;
#[cfg(test)]
mod tests;

use crate::disk::{Disk, Facts, FileId};
use crate::effects::{Effect, Stamp};
use crate::{names, paths};
use gf_contracts::ops::{OperationKind, OperationState, OperationSummary, Origin};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use store::{COLUMNS, database};

pub use running::Running;

#[derive(Clone)]
pub struct Journal(Arc<Inner>);

/// How long one part of a long change keeps others from writing.
const PART: Duration = Duration::from_millis(20);

/// Connections for reading that are kept.
const READERS: usize = 2;

struct Inner {
    db: Mutex<Connection>,
    /// Whose turn it is to have `db` next, see [`Inner::lock`].
    turn: Mutex<()>,
    /// Those that read see everything that was written, and wait for nobody who writes.
    readers: Mutex<Vec<Connection>>,
    disk: Arc<dyn Disk>,
    file: PathBuf,
    /// Names this running copy of the application in the table of operations. Its lock on the
    /// file with this name tells the others that it is still there.
    owner: String,
    lock: File,
    /// Operations that ended here while the database could not be written.
    dropped: Mutex<Vec<i64>>,
    waiting: Mutex<Waiting>,
    #[cfg(test)]
    trial: Trial,
}

/// Operations that the latest recovery could not finish, because their drive was not there.
#[derive(Default)]
struct Waiting {
    some: bool,
    /// Another recovery has begun.
    running: bool,
    /// When the latest one ended.
    since: Option<Instant>,
}

/// Lets tests end the journal between two parts of a change.
#[cfg(test)]
struct Trial {
    /// Items in one part at most.
    part: std::sync::atomic::AtomicUsize,
    /// How often it can still be written.
    writes: std::sync::atomic::AtomicUsize,
}

/// The entries that a user knew who asks for something that is done later.
pub struct Until {
    /// The latest one then.
    pub last: u64,
    /// Newer ones of operations that were begun before.
    pub also: HashSet<u64>,
}

impl Until {
    fn knows(&self, entry: i64) -> bool {
        let entry = entry.cast_unsigned();
        entry <= self.last || self.also.contains(&entry)
    }
}

/// How to recognise an item that was announced, whatever its name is. Two files of the same size
/// and date are the same one where a file system has no identities.
#[derive(Debug, Clone, Copy)]
struct Known {
    id: Option<FileId>,
    folder: bool,
    size: u64,
    /// For file systems without identities: the last change of a file, and the creation of a
    /// folder, which its contents do not alter. Renaming keeps both.
    date: i64,
}

impl Known {
    fn of(facts: &Facts) -> Self {
        let folder = facts.is_folder();
        Self {
            id: facts.id,
            folder,
            size: facts.size,
            date: if folder {
                facts.created
            } else {
                facts.modified
            },
        }
    }

    fn is(&self, facts: &Facts) -> bool {
        let other = Self::of(facts);
        match (self.id, other.id) {
            (Some(own), Some(other)) => own == other,
            _ => (self.folder, self.size, self.date) == (other.folder, other.size, other.date),
        }
    }
}

/// What an operation does to an entry of the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A new change; begins an entry.
    Do,
    Undo(u64),
    Redo(u64),
    /// Another attempt at what failed. Belongs to the same entry, and is undone with it.
    Again(u64),
}

/// What the attempts at an entry have finished, all together.
#[derive(Debug, Clone, Copy, Default)]
pub struct Amount {
    pub items: u32,
    pub bytes: u64,
    /// Items that were left alone, because of a decision or because they were given up.
    pub skipped: u32,
    /// The copies were compared with the originals.
    pub verified: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Done = 1,
    /// Some items failed.
    Partial = 2,
    Failed = 3,
    Cancelled = 4,
    /// Ended by a crash and cleaned up at the next start.
    Interrupted = 5,
}

impl End {
    pub fn of(state: OperationState) -> Self {
        match state {
            OperationState::Done => Self::Done,
            OperationState::Partial => Self::Partial,
            OperationState::Cancelled => Self::Cancelled,
            _ => Self::Failed,
        }
    }
}

const DO: i64 = 0;
const UNDO: i64 = 1;
const REDO: i64 = 2;
const AGAIN: i64 = 3;

/// An operation and the changes that take it back, or make it again.
#[derive(Debug)]
pub struct Reversal {
    pub entry: u64,
    pub summary: OperationSummary,
    /// In the order in which to reverse them.
    pub effects: Vec<(u64, Effect)>,
}

impl Journal {
    /// Opens or creates the database `file`. Call [`Journal::recover`] afterwards.
    pub fn open(file: &Path, disk: Arc<dyn Disk>) -> Result<Self> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|e| paths::failed(&e, folder))?;
        }
        Self::with(store::open(file)?, file, disk)
    }

    /// For tests that open many. Does not wait for the drive, whose memory survives a crash that
    /// is only pretended.
    #[cfg(test)]
    pub fn open_quick(file: &Path, disk: Arc<dyn Disk>) -> Result<Self> {
        Self::with(store::open_quick(file)?, file, disk)
    }

    /// For tests: writes changes in parts of `part` items, and fails after `writes` of them.
    #[cfg(test)]
    pub fn limit(&self, part: usize, writes: usize) {
        use std::sync::atomic::Ordering::Relaxed;
        self.0.trial.part.store(part, Relaxed);
        self.0.trial.writes.store(writes, Relaxed);
    }

    /// For tests: how often it could still be written.
    #[cfg(test)]
    pub fn writes_left(&self) -> usize {
        self.0
            .trial
            .writes
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    fn with(db: Connection, file: &Path, disk: Arc<dyn Disk>) -> Result<Self> {
        let owner: String = db
            .query_row("SELECT lower(hex(randomblob(8)))", [], |row| row.get(0))
            .map_err(fail)?;
        let path = lock_file(file, &owner);
        let lock = open_lock(&path).map_err(|e| paths::failed(&e, &path))?;
        // Without the lock another process would take running operations for abandoned ones.
        lock.try_lock()
            .map_err(|_| ErrorInfo::new(ErrorCode::InUse).at(paths::shown(&path)))?;
        Ok(Self(Arc::new(Inner {
            db: Mutex::new(db),
            turn: Mutex::default(),
            readers: Mutex::default(),
            disk,
            file: file.to_owned(),
            owner,
            lock,
            dropped: Mutex::default(),
            waiting: Mutex::default(),
            #[cfg(test)]
            trial: Trial {
                part: usize::MAX.into(),
                writes: usize::MAX.into(),
            },
        })))
    }

    /// Records a new operation. [`Running::finish`] ends it; one that is dropped before is
    /// treated like one that a crash ended.
    ///
    /// Undoing fails with `inUse` while the entry is being undone or redone already. `disk` is
    /// the one that the operation uses, such as one with more rights.
    pub fn begin_on(
        &self,
        summary: &OperationSummary,
        step: Step,
        disk: Arc<dyn Disk>,
    ) -> Result<Running> {
        let text = serde_json::to_string(summary).map_err(|_| ErrorCode::Internal)?;
        let new = New {
            text: &text,
            automated: summary.origin != Origin::User,
            transfer: is_transfer(summary.kind),
        };
        let (number, entry) = match step {
            Step::Do => (DO, None),
            Step::Undo(entry) => (UNDO, Some(entry)),
            Step::Redo(entry) => (REDO, Some(entry)),
            Step::Again(entry) => (AGAIN, Some(entry)),
        };
        self.0.write(|db| {
            if let Some(entry) = entry {
                // An undo whose items failed goes on, even if the entry counts as undone.
                let found: Option<(bool, i64)> = db
                    .query_row(
                        "SELECT o.undone, l.step FROM operations o JOIN operations l
                         ON l.id = o.latest WHERE o.id = ?1 AND o.step = 0
                         AND NOT EXISTS (SELECT 1 FROM operations WHERE entry = ?1 AND state = 0)",
                        [entry.cast_signed()],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(fail)?;
                if found.is_none() && number == AGAIN && !self.exists(db, entry)? {
                    // The journal was cleared in the meantime, or nothing worked before.
                    return self.insert(db, DO, None, &new, &disk);
                }
                let fits = found.is_some_and(|(undone, latest)| match number {
                    // What was undone is not made again by halves.
                    AGAIN => !undone || latest != UNDO,
                    _ => latest == number || undone == (number == REDO),
                });
                if !fits {
                    return Err(ErrorCode::InUse.into());
                }
            }
            self.insert(db, number, entry, &new, &disk)
        })
    }

    #[cfg(test)]
    pub fn begin(&self, summary: &OperationSummary, step: Step) -> Result<Running> {
        self.begin_on(summary, step, self.0.disk.clone())
    }

    /// Whether an entry is there.
    pub fn has(&self, entry: u64) -> bool {
        self.0.read(|db| self.exists(db, entry)).unwrap_or_default()
    }

    fn exists(&self, db: &Connection, entry: u64) -> Result<bool> {
        db.query_row(
            "SELECT EXISTS (SELECT 1 FROM operations WHERE id = ?1)",
            [entry.cast_signed()],
            |row| row.get(0),
        )
        .map_err(fail)
    }

    fn insert(
        &self,
        db: &Connection,
        number: i64,
        entry: Option<u64>,
        new: &New<'_>,
        disk: &Arc<dyn Disk>,
    ) -> Result<Running> {
        let prefix: String = db
            .query_row(
                "INSERT INTO operations (entry, step, at_ms, summary, automated, prefix, owner,
                     transfer)
                 VALUES (?1, ?2, ?3, ?4, ?5, '~gf-' || lower(hex(randomblob(8))) || '-', ?6, ?7)
                 RETURNING prefix",
                params![
                    entry.map(u64::cast_signed),
                    number,
                    now_ms(),
                    new.text,
                    new.automated,
                    self.0.owner,
                    new.transfer
                ],
                |row| row.get(0),
            )
            .map_err(fail)?;
        let id = db.last_insert_rowid();
        if entry.is_none() {
            db.execute("UPDATE operations SET entry = id WHERE id = ?1", [id])
                .map_err(fail)?;
        }
        Ok(Running {
            journal: self.0.clone(),
            disk: disk.clone(),
            id,
            entry: entry.map_or(id, u64::cast_signed),
            step: number,
            prefix,
            finished: false,
        })
    }

    /// The latest change that can be undone. Changes that were passed over, and earlier ones
    /// that concern the same files as those, are left out.
    ///
    /// With `until`, what is newer is left out too. When that concerns the same files as the
    /// latest change that the user meant, it fails with `superseded`.
    pub fn undoable_until(&self, until: Option<&Until>) -> Result<Option<Reversal>> {
        self.0.read(|db| undoable(db, until))
    }

    #[cfg(test)]
    pub fn undoable(&self) -> Result<Option<Reversal>> {
        self.undoable_until(None)
    }

    /// The change that was undone last. `None` once a new change was made after that. With `until`,
    /// what is newer is left out.
    pub fn redoable_until(&self, until: Option<&Until>) -> Result<Option<Reversal>> {
        self.0.read(|db| redoable(db, until))
    }

    #[cfg(test)]
    pub fn redoable(&self) -> Result<Option<Reversal>> {
        self.redoable_until(None)
    }

    /// The latest entry, or 0.
    pub fn last(&self) -> Result<u64> {
        let last = "SELECT coalesce(max(id), 0) FROM operations";
        let last = |db: &Connection| db.query_row(last, [], |row| row.get(0));
        self.0
            .read(|db| last(db).map_err(fail))
            .map(i64::cast_unsigned)
    }

    /// What an entry is about. Fails with `notFound` when it is not there.
    pub fn summary(&self, entry: &str) -> Result<OperationSummary> {
        let id = number(entry)?;
        self.0.read(|db| summary_of(db, id))
    }

    /// One change, whenever it was made. Fails with `superseded` when a later one that is not
    /// undone concerns the same files, and with `notFound` when there is nothing to undo.
    pub fn undoable_entry(&self, entry: &str) -> Result<Reversal> {
        let id = number(entry)?;
        self.0.read(|db| undoable_entry(db, id))
    }

    /// Whether undoing an entry can succeed, as far as the journal knows.
    pub fn can_undo(&self, entry: u64) -> bool {
        let entry = entry.cast_signed();
        let can = self.0.read(|db| {
            undoable_entry(db, entry)?;
            db.query_row(
                "SELECT binless = 0 FROM operations WHERE id = ?1",
                [entry],
                |row| row.get(0),
            )
            .map_err(fail)
        });
        can.unwrap_or_default()
    }

    /// Leaves an entry out of [`Journal::undoable_until`] and [`Journal::redoable_until`], after
    /// its files turned out to be changed.
    pub fn pass_over(&self, entry: u64) -> Result<()> {
        self.0.write(|db| {
            db.execute(
                "UPDATE operations SET passed = 1 WHERE id = ?1",
                [entry.cast_signed()],
            )
            .map_err(fail)
            .map(drop)
        })
    }

    /// Notes how an entry ends, and how many items were left alone, after some of its failures
    /// were given up.
    pub fn amend(&self, entry: u64, end: End, skipped: u32) -> Result<()> {
        self.0.write(|db| {
            db.execute(
                "UPDATE operations SET outcome = ?2, skipped = ?3 WHERE id = ?1",
                params![entry.cast_signed(), end as i64, skipped],
            )
            .map_err(fail)
            .map(drop)
        })
    }

    /// Removes the entries that ended from the transfers, except for `kept`. They can still be
    /// undone.
    pub fn clear_transfers(&self, kept: &[u64]) -> Result<()> {
        let kept: Vec<String> = kept.iter().map(u64::to_string).collect();
        let kept = kept.join(", ");
        self.0.write(|db| {
            db.execute(
                &format!(
                    "UPDATE operations AS o SET hidden = 1
                     WHERE o.step = 0 AND o.transfer = 1 AND {SETTLED}
                     AND o.id NOT IN ({kept})"
                ),
                [],
            )
            .and_then(|_| db.execute("DELETE FROM operations WHERE hidden = 1 AND empty = 1", []))
            .map_err(fail)
            .map(drop)
        })
    }

    /// Forgets everything except operations that are not finished.
    pub fn clear(&self) -> Result<()> {
        self.forget(i64::MAX)?;
        store::forget_damaged(&self.0.file);
        let db = self.0.lock();
        self.0.readers().clear();
        // Deleted rows would stay readable in the file. While another process reads, this waits
        // for its next occasion: the last one to close the file.
        let _ = db.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
        Ok(())
    }

    /// Forgets entries that are older than `days`.
    pub fn expire(&self, days: u32) -> Result<()> {
        self.forget(now_ms() - i64::from(days) * 24 * 60 * 60 * 1000)
    }

    fn forget(&self, before_ms: i64) -> Result<()> {
        let old: Vec<i64> = self.0.read(|db| {
            let old = format!(
                "SELECT o.id FROM operations o WHERE o.step = 0 AND o.at_ms < ?1 AND {SETTLED}"
            );
            select(db, &old, [before_ms], |row| row.get(0))
        })?;
        let forget = format!("DELETE FROM operations AS o WHERE o.id = ?1 AND {SETTLED}");
        let (_, result) = self.0.write_parts(&old, |db, entry| {
            db.prepare_cached(&forget)
                .and_then(|mut forget| forget.execute([entry]))
                .map_err(fail)
        });
        result
    }
}

/// What is written about an operation when it begins.
struct New<'a> {
    text: &'a str,
    automated: bool,
    transfer: bool,
}

/// Everything except for new items, new names and attributes, which take no time, and for what
/// only reads.
fn is_transfer(kind: OperationKind) -> bool {
    use OperationKind::{Checksum, Compare, Create, Rename, SetAttributes};
    !matches!(kind, Create | Rename | SetAttributes | Checksum | Compare)
}

impl Inner {
    /// Whether the attempts at an entry made something that the recycle bin does not take, where
    /// undoing would have to put it: no bin is there, or all of it together exceeds the limit.
    /// Leaves out folders that are not `there`, on a drive that was removed.
    fn is_binless(&self, entry: i64, disk: &dyn Disk, there: impl Fn(&Path) -> bool) -> bool {
        let (_, _, empty) = store::stamp(Stamp::empty_folder());
        let created = self.read(|db| {
            select(
                db,
                "SELECT e.path, e.b, e.digest = ?4 FROM operations p JOIN effects e ON e.operation = p.id
                 WHERE p.entry = ?1 AND p.step != ?2 AND +e.kind = ?3 AND e.reversed = 0
                 ORDER BY e.id",
                params![entry, UNDO, store::CREATED, empty],
                |row| {
                    let path = store::from_blob(&row.get::<_, Vec<u8>>(0)?);
                    let bytes = row.get::<_, i64>(1)?.cast_unsigned();
                    Ok((path, bytes, row.get::<_, bool>(2)?))
                },
            )
        });
        // The drives of folders. `None` for what is not there.
        let mut folders: HashMap<PathBuf, Option<Option<u64>>> = HashMap::new();
        let mut left: HashMap<Option<u64>, u64> = HashMap::new();
        for (path, bytes, is_empty_folder) in created.unwrap_or_default() {
            let folder = path.parent().unwrap_or(&path);
            let drive = folders.get(folder).copied().unwrap_or_else(|| {
                let drive = there(folder).then(|| disk.volume(folder));
                folders.insert(folder.to_owned(), drive);
                drive
            });
            if is_empty_folder {
                // Undoing deletes it. It is on the same drive, with everything that came into it.
                folders.insert(path, drive);
                continue;
            }
            let Some(drive) = drive else { continue };
            let left = match left.entry(drive) {
                Entry::Occupied(left) => left.into_mut(),
                Entry::Vacant(new) => match disk.bin_limit(&path) {
                    Some(limit) => new.insert(limit),
                    None => return true,
                },
            };
            match left.checked_sub(bytes) {
                Some(rest) => *left = rest,
                None => return true,
            }
        }
        false
    }

    /// Everyone gets it in turn, also beside somebody who wants it again and again, as
    /// [`Inner::write_parts`] does.
    fn lock(&self) -> MutexGuard<'_, Connection> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn readers(&self) -> MutexGuard<'_, Vec<Connection>> {
        self.readers.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reads one state of the database.
    fn read<T>(&self, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let kept = self.readers().pop();
        let mut db = kept.map_or_else(|| store::open_reader(&self.file), Ok)?;
        let result = {
            let state = db.transaction().map_err(fail)?;
            read(&state)?
        };
        let mut readers = self.readers();
        if readers.len() < READERS {
            readers.push(db);
        }
        Ok(result)
    }

    /// Runs `change` in one transaction, which is stored durably when this returns.
    fn write<T>(&self, change: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        #[cfg(test)]
        self.trial_write()?;
        let mut db = self.lock();
        let transaction = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(fail)?;
        let result = change(&transaction)?;
        transaction.commit().map_err(fail)?;
        Ok(result)
    }

    /// Does the same with many items, in as many transactions as it takes to let others write in
    /// between. Each part is stored durably before the next begins. Returns what came of the items
    /// before the part that failed.
    fn write_parts<I, T>(
        &self,
        items: &[I],
        mut change: impl FnMut(&Connection, &I) -> Result<T>,
    ) -> (Vec<T>, Result<()>) {
        let mut results = Vec::with_capacity(items.len());
        while results.len() < items.len() {
            let part = self.write(|db| {
                let begin = Instant::now();
                let mut part = vec![];
                for item in &items[results.len()..] {
                    part.push(change(db, item)?);
                    if part.len() % 64 == 0 && begin.elapsed() > PART {
                        break;
                    }
                    #[cfg(test)]
                    if part.len() >= self.trial.part.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                }
                Ok(part)
            });
            match part {
                Ok(part) => results.extend(part),
                Err(error) => return (results, Err(error)),
            }
        }
        (results, Ok(()))
    }

    #[cfg(test)]
    fn trial_write(&self) -> Result<()> {
        use std::sync::atomic::Ordering::Relaxed;
        let left = |left: usize| left.checked_sub(1);
        let done = self.trial.writes.try_update(Relaxed, Relaxed, left);
        done.map(drop).map_err(|_| ErrorCode::DiskFull.into())
    }

    /// Leaves an operation to the next recovery, also to one while this process runs.
    fn release(&self, operation: i64) {
        let released = self.write(|db| {
            db.execute(
                "UPDATE operations SET owner = NULL WHERE id = ?1 AND state = 0",
                [operation],
            )
            .map_err(fail)
        });
        if released.is_err() {
            self.dropped().push(operation);
        }
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn dropped(&self) -> MutexGuard<'_, Vec<i64>> {
        self.dropped.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let _ = self.lock.unlock();
        let _ = std::fs::remove_file(lock_file(&self.file, &self.owner));
    }
}

/// Condition on an entry `o`: neither it nor an undo or redo of it is unfinished.
const SETTLED: &str =
    "NOT EXISTS (SELECT 1 FROM operations r WHERE r.entry = o.id AND r.state = 0)";

/// Condition on an entry `o`: it did something that is not undone and can be. What was replaced for
/// good cannot.
const HAS_EFFECTS: &str = "EXISTS (SELECT 1 FROM operations p JOIN effects e ON e.operation = p.id
    WHERE p.entry = o.id AND p.step != 1 AND e.reversed = 0 AND +e.kind != 5)";

/// See [`Journal::undoable_until`].
fn undoable(db: &Connection, until: Option<&Until>) -> Result<Option<Reversal>> {
    let entries: Vec<i64> = select(
        db,
        &format!(
            "SELECT o.id FROM operations o WHERE o.step = 0 AND o.undone = 0 AND o.passed = 0
             AND {SETTLED} AND {HAS_EFFECTS} ORDER BY o.latest DESC"
        ),
        [],
        |row| row.get(0),
    )?;
    for entry in entries {
        if until.is_some_and(|until| !until.knows(entry)) {
            continue;
        }
        let (reversal, first) = load(db, entry, false)?;
        if !is_superseded(db, first, &reversal, None)? {
            return Ok(Some(reversal));
        }
        if until.is_some() && !is_superseded(db, first, &reversal, until)? {
            // This is the one that was meant.
            return Err(ErrorCode::Superseded.into());
        }
    }
    Ok(None)
}

/// See [`Journal::redoable_until`].
fn redoable(db: &Connection, until: Option<&Until>) -> Result<Option<Reversal>> {
    let newer = until.map_or_else(String::new, |until| {
        let also: Vec<String> = until.also.iter().map(u64::to_string).collect();
        format!(
            "AND (n.id <= {} OR n.id IN ({}))",
            until.last,
            also.join(", ")
        )
    });
    let entry: Option<i64> = db
        .query_row(
            &format!(
                "SELECT o.id FROM operations o WHERE o.step = 0 AND o.undone = 1
                 AND o.passed = 0 AND {SETTLED} AND o.latest > (
                     SELECT coalesce(max(n.id), 0) FROM operations n WHERE n.step = 0 {newer}
                     AND EXISTS (SELECT 1 FROM effects WHERE operation = n.id))
                 ORDER BY o.latest DESC LIMIT 1"
            ),
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(fail)?;
    let load = |entry| load(db, entry, true).map(|(reversal, _)| reversal);
    entry.map(load).transpose()
}

/// See [`Journal::undoable_entry`].
fn undoable_entry(db: &Connection, id: i64) -> Result<Reversal> {
    let found: Option<i64> = db
        .query_row(
            &format!(
                "SELECT o.id FROM operations o WHERE o.id = ?1 AND o.step = 0
                 AND o.undone = 0 AND {SETTLED} AND {HAS_EFFECTS}"
            ),
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(fail)?;
    let (reversal, first) = load(db, found.ok_or(ErrorCode::NotFound)?, false)?;
    if is_superseded(db, first, &reversal, None)? {
        return Err(ErrorCode::Superseded.into());
    }
    Ok(reversal)
}

/// See [`Journal::summary`].
fn summary_of(db: &Connection, entry: i64) -> Result<OperationSummary> {
    db.query_row(
        "SELECT summary FROM operations WHERE id = ?1 AND step = 0",
        [entry],
        |row| summary(row.get_ref(0)?.as_str()?),
    )
    .map_err(fail)
}

/// What is to be reversed of an entry, and its first operation that did something of that.
fn load(db: &Connection, entry: i64, undone: bool) -> Result<(Reversal, i64)> {
    let summary = summary_of(db, entry)?;
    let mut first = i64::MAX;
    let effects = select(
        db,
        &format!(
            "SELECT {COLUMNS}, e.id, e.operation FROM operations p
             JOIN effects e ON e.operation = p.id
             WHERE p.entry = ?1 AND (p.step = 1) = ?2 AND e.reversed = 0 ORDER BY e.id DESC"
        ),
        params![entry, undone],
        |row| {
            first = first.min(row.get(7)?);
            Ok((
                row.get::<_, i64>(6)?.cast_unsigned(),
                store::effect(row, 0)?,
            ))
        },
    )?;
    let reversal = Reversal {
        entry: entry.cast_unsigned(),
        summary,
        effects,
    };
    Ok((reversal, first))
}

/// Whether other entries changed the same items, or folders above or below them, after the
/// operation `first`. Those that are newer than `until` do not count.
fn is_superseded(
    db: &Connection,
    first: i64,
    reversal: &Reversal,
    until: Option<&Until>,
) -> Result<bool> {
    let (entry, effects) = (reversal.entry.cast_signed(), &reversal.effects);
    // Paths of the entry, and whether the change concerns what is below them, too.
    let mut own: HashMap<Vec<u16>, bool> = HashMap::new();
    let mut above = HashSet::new();
    let moving = |(_, effect): &&(u64, Effect)| !matches!(effect, Effect::Replaced { .. });
    for (path, deep) in (effects.iter().filter(moving)).flat_map(|(_, effect)| touched(effect)) {
        let key = names::key(path.as_os_str());
        for folder in names::folders(&key) {
            if !above.insert(folder.to_vec()) {
                break;
            }
        }
        *own.entry(key).or_default() |= deep;
    }
    let mut later = db
        .prepare_cached(&format!(
            "SELECT {COLUMNS}, o.entry FROM operations o JOIN effects e ON e.operation = o.id
             WHERE o.id > ?1 AND o.entry != ?2 AND o.step != 1 AND e.reversed = 0"
        ))
        .map_err(fail)?;
    let mut rows = later.query([first, entry]).map_err(fail)?;
    while let Some(row) = rows.next().map_err(fail)? {
        let by = row.get(6).map_err(fail)?;
        if until.is_some_and(|until| !until.knows(by)) {
            continue;
        }
        let effect = store::effect(row, 0).map_err(fail)?;
        // Nothing can go back into a folder that is gone.
        let gone = matches!(effect, Effect::FolderRemoved { .. });
        for (path, deep) in touched(&effect) {
            let key = names::key(path.as_os_str());
            if own.contains_key(&key)
                || ((deep || gone) && above.contains(&key))
                || names::folders(&key).any(|folder| own.get(folder) == Some(&true))
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Paths that an effect changed, and whether that concerns everything below them.
fn touched(effect: &Effect) -> impl Iterator<Item = (&PathBuf, bool)> {
    let (first, second, deep) = match effect {
        Effect::Created { path, .. }
        | Effect::Recycled { path, .. }
        | Effect::Replaced { path } => (path, None, true),
        Effect::Moved { from, to, .. } => (from, Some(to), true),
        Effect::Attributes { path, .. } | Effect::FolderRemoved { path, .. } => (path, None, false),
    };
    [Some(first), second]
        .into_iter()
        .flatten()
        .map(move |path| (path, deep))
}

/// Ends an operation and updates its entry. Returns whether the entry can be undone.
/// `binless` as [`Inner::is_binless`] says.
fn close(
    db: &Connection,
    (id, entry): (i64, i64),
    end: End,
    amount: Amount,
    binless: bool,
) -> rusqlite::Result<bool> {
    let step: i64 = db.query_row(
        "UPDATE operations SET state = ?2, owner = NULL WHERE id = ?1 RETURNING step",
        params![id, end as i64],
        |row| row.get(0),
    )?;
    db.execute("DELETE FROM staging WHERE operation = ?1", [id])?;
    db.execute("DELETE FROM aside WHERE operation = ?1", [id])?;
    // An attempt that changed nothing leaves the entry where it was in the order of undoing.
    db.execute(
        &format!(
            "UPDATE operations AS o SET latest = ?1, passed = 0,
             undone = ?1 != o.id AND NOT {HAS_EFFECTS} WHERE o.id = ?2 AND (?1 = ?2
                 OR (SELECT changed FROM operations WHERE id = ?1)
                 OR EXISTS (SELECT 1 FROM effects WHERE operation = ?1))"
        ),
        [id, entry],
    )?;
    if step == DO || step == AGAIN {
        // What was only renamed has a size, too.
        db.execute(
            "UPDATE operations SET binless = 1 WHERE id = ?1 AND ?2",
            params![entry, binless],
        )?;
        db.execute(
            &format!(
                "UPDATE operations AS o SET at_ms = ?2, outcome = ?3, items = ?4,
                 bytes = max(?5, (SELECT coalesce(sum(e.b), 0)
                     FROM operations p JOIN effects e ON e.operation = p.id
                     WHERE p.entry = o.id AND p.step IN ({DO}, {AGAIN})
                     AND +e.kind IN ({}, {}))),
                 verified = ?6, skipped = ?7, empty = ?4 = 0 AND NOT {HAS_EFFECTS} WHERE o.id = ?1",
                store::CREATED,
                store::MOVED
            ),
            params![
                entry,
                now_ms(),
                end as i64,
                amount.items,
                amount.bytes.cast_signed(),
                amount.verified,
                amount.skipped
            ],
        )?;
    }
    db.query_row(
        &format!("SELECT o.binless = 0 AND {HAS_EFFECTS} FROM operations o WHERE o.id = ?1"),
        [entry],
        |row| row.get(0),
    )
}

fn select<T>(
    db: &Connection,
    query: &str,
    values: impl rusqlite::Params,
    row: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    db.prepare_cached(query)
        .and_then(|mut query| query.query_map(values, row)?.collect())
        .map_err(fail)
}

fn summary(text: &str) -> rusqlite::Result<OperationSummary> {
    serde_json::from_str(text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, error.into())
    })
}

fn number(entry: &str) -> Result<i64> {
    entry.parse().map_err(|_| ErrorCode::InvalidRequest.into())
}

fn fail(error: rusqlite::Error) -> ErrorInfo {
    database(&error)
}

fn lock_file(file: &Path, owner: &str) -> PathBuf {
    file.with_extension(format!("{owner}.lock"))
}

fn open_lock(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

pub fn now_ms() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.unwrap_or(Duration::ZERO).as_millis();
    i64::try_from(now).unwrap_or(i64::MAX)
}
