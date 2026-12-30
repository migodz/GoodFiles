//! Record of what operations did, kept in a database file. It answers three questions: what
//! can be undone and how, what happened in the past, and what a crash left unfinished.
//!
//! Undoing works on effects. To undo an entry, take its [`Reversal`], check every effect
//! against the disk, begin an operation with [`Step::Undo`] and make the opposite changes from
//! the last to the first. The journal recognises each opposite change when it is settled, so
//! an undo that breaks off can be continued. Redoing is the same with the effects of undoing.

mod recover;
#[cfg(test)]
#[cfg(not(windows))]
mod steps;
mod store;
#[cfg(test)]
mod tests;

use crate::disk::{Disk, Facts, FileId};
use crate::effects::{Effect, Recorder, Stamp};
use crate::{names, paths};
use gf_contracts::ops::{
    Journal as Entries, JournalChange, JournalChanges, JournalChangesQuery, JournalEntry,
    JournalPart, JournalQuery, OperationState, OperationSummary, Origin,
};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use store::{COLUMNS, Stored, database};

#[derive(Clone)]
pub struct Journal(Arc<Inner>);

struct Inner {
    db: Mutex<Connection>,
    disk: Arc<dyn Disk>,
    file: PathBuf,
    /// Names this running copy of the application in the table of operations. Its lock on the
    /// file with this name tells the others that it is still there.
    owner: String,
    lock: File,
    /// Operations that ended here while the database could not be written.
    dropped: Mutex<Vec<i64>>,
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

const DO: i64 = 0;
const UNDO: i64 = 1;
const REDO: i64 = 2;
const AGAIN: i64 = 3;

/// Largest answer to one query of the interface.
const PAGE: u32 = 200;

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
        let db = store::open(file)?;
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
            disk,
            file: file.to_owned(),
            owner,
            lock,
            dropped: Mutex::default(),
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
        let automated = summary.origin != Origin::User;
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
                    return self.insert(db, DO, None, &text, automated, &disk);
                }
                let fits = found.is_some_and(|(undone, latest)| match number {
                    AGAIN => true,
                    _ => latest == number || undone == (number == REDO),
                });
                if !fits {
                    return Err(ErrorCode::InUse.into());
                }
            }
            self.insert(db, number, entry, &text, automated, &disk)
        })
    }

    #[cfg(test)]
    pub fn begin(&self, summary: &OperationSummary, step: Step) -> Result<Running> {
        self.begin_on(summary, step, self.0.disk.clone())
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
        text: &str,
        automated: bool,
        disk: &Arc<dyn Disk>,
    ) -> Result<Running> {
        let prefix: String = db
            .query_row(
                "INSERT INTO operations (entry, step, at_ms, summary, automated, prefix, owner)
                 VALUES (?1, ?2, ?3, ?4, ?5, '~gf-' || lower(hex(randomblob(8))) || '-', ?6)
                 RETURNING prefix",
                params![
                    entry.map(u64::cast_signed),
                    number,
                    now_ms(),
                    text,
                    automated,
                    self.0.owner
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
    pub fn undoable(&self) -> Result<Option<Reversal>> {
        let db = self.0.lock();
        let entries: Vec<i64> = select(
            &db,
            &format!(
                "SELECT o.id FROM operations o WHERE o.step = 0 AND o.undone = 0 AND o.passed = 0
                 AND {SETTLED} AND {HAS_EFFECTS} ORDER BY o.latest DESC"
            ),
            [],
            |row| row.get(0),
        )?;
        for entry in entries {
            match reversal(&db, entry, false) {
                Err(error) if error.code == ErrorCode::Superseded => {}
                result => return result.map(Some),
            }
        }
        Ok(None)
    }

    /// The change that was undone last. `None` once a new change was made after that.
    pub fn redoable(&self) -> Result<Option<Reversal>> {
        let db = self.0.lock();
        let entry: Option<i64> = db
            .query_row(
                &format!(
                    "SELECT o.id FROM operations o WHERE o.step = 0 AND o.undone = 1
                     AND o.passed = 0 AND {SETTLED} AND o.latest > (
                         SELECT coalesce(max(n.id), 0) FROM operations n WHERE n.step = 0
                         AND EXISTS (SELECT 1 FROM effects WHERE operation = n.id))
                     ORDER BY o.latest DESC LIMIT 1"
                ),
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(fail)?;
        entry.map(|entry| reversal(&db, entry, true)).transpose()
    }

    /// One change, whenever it was made. Fails with `superseded` when a later one that is not
    /// undone concerns the same files, and with `notFound` when there is nothing to undo.
    pub fn undoable_entry(&self, entry: &str) -> Result<Reversal> {
        let id = number(entry)?;
        let db = self.0.lock();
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
        reversal(&db, found.ok_or(ErrorCode::NotFound)?, false)
    }

    /// Leaves an entry out of [`Journal::undoable`] and [`Journal::redoable`], after its files
    /// turned out to be changed.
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

    /// Finished operations, the latest first.
    pub fn entries(&self, query: &JournalQuery) -> Result<Entries> {
        let before = query.before.as_deref().map_or(Ok(i64::MAX), number)?;
        let entries = select(
            &self.0.lock(),
            &format!(
                "SELECT o.id, o.at_ms, o.summary, o.items, o.undone,
                 o.undone = 0 AND o.passed = 0 AND {SETTLED} AND {HAS_EFFECTS}
                 FROM operations o WHERE o.step = 0 AND o.state != 0 AND o.id < ?1
                 AND o.automated >= ?2 ORDER BY o.id DESC LIMIT ?3"
            ),
            params![
                before,
                query.part == JournalPart::Automated,
                query.limit.min(PAGE)
            ],
            |row| {
                Ok(JournalEntry {
                    id: row.get::<_, i64>(0)?.to_string(),
                    at_ms: row.get(1)?,
                    operation: summary(row.get_ref(2)?.as_str()?)?,
                    state: OperationState::Done,
                    verified: false,
                    bytes: 0.0,
                    items: row.get(3)?,
                    undone: row.get(4)?,
                    can_undo: row.get(5)?,
                })
            },
        )?;
        Ok(Entries { entries })
    }

    /// What an entry did when it was made, item by item.
    pub fn changes(&self, query: &JournalChangesQuery) -> Result<JournalChanges> {
        let changes = select(
            &self.0.lock(),
            &format!(
                "SELECT {COLUMNS} FROM effects e WHERE e.operation = ?1 AND e.settled = 1
                 ORDER BY e.id LIMIT ?2 OFFSET ?3"
            ),
            params![number(&query.entry)?, query.limit.min(PAGE), query.offset],
            |row| store::effect(row, 0),
        )?;
        let change = |before: Option<&PathBuf>, after: Option<&PathBuf>| JournalChange {
            before: before.map(|path| paths::shown(path)),
            after: after.map(|path| paths::shown(path)),
        };
        let changes = changes.iter().map(|effect| match effect {
            Effect::Created { path, .. } => change(None, Some(path)),
            Effect::Moved { from, to, .. } => change(Some(from), Some(to)),
            Effect::Recycled { path, .. } | Effect::FolderRemoved { path, .. } => {
                change(Some(path), None)
            }
            Effect::Attributes { path, .. } => change(Some(path), Some(path)),
        });
        Ok(JournalChanges {
            changes: changes.collect(),
        })
    }

    /// Forgets everything except operations that are not finished.
    pub fn clear(&self) -> Result<()> {
        self.forget(i64::MAX)?;
        store::forget_damaged(&self.0.file);
        let db = self.0.lock();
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
        self.0.write(|db| {
            db.execute(
                &format!(
                    "DELETE FROM operations AS o WHERE o.step = 0 AND o.at_ms < ?1 AND {SETTLED}"
                ),
                [before_ms],
            )
            .map_err(fail)
            .map(drop)
        })
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs `change` in one transaction, which is stored durably when this returns.
    fn write<T>(&self, change: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut db = self.lock();
        let transaction = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(fail)?;
        let result = change(&transaction)?;
        transaction.commit().map_err(fail)?;
        Ok(result)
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

/// Condition on an entry `o`: it did something that is not undone.
const HAS_EFFECTS: &str = "EXISTS (SELECT 1 FROM operations p JOIN effects e ON e.operation = p.id
    WHERE p.entry = o.id AND p.step != 1 AND e.reversed = 0)";

fn reversal(db: &Connection, entry: i64, undone: bool) -> Result<Reversal> {
    let summary = db
        .query_row(
            "SELECT summary FROM operations WHERE id = ?1",
            [entry],
            |row| summary(row.get_ref(0)?.as_str()?),
        )
        .map_err(fail)?;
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
    if !undone && is_superseded(db, entry, first, &effects)? {
        return Err(ErrorCode::Superseded.into());
    }
    Ok(Reversal {
        entry: entry.cast_unsigned(),
        summary,
        effects,
    })
}

/// Whether other entries changed the same items, or folders above or below them, after the
/// operation `first`.
fn is_superseded(
    db: &Connection,
    entry: i64,
    first: i64,
    effects: &[(u64, Effect)],
) -> Result<bool> {
    // Paths of the entry, and whether the change concerns what is below them, too.
    let mut own: HashMap<Vec<u16>, bool> = HashMap::new();
    let mut above = HashSet::new();
    for (path, deep) in effects.iter().flat_map(|(_, effect)| touched(effect)) {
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
            "SELECT {COLUMNS} FROM operations o JOIN effects e ON e.operation = o.id
             WHERE o.id > ?1 AND o.entry != ?2 AND o.step != 1 AND e.reversed = 0"
        ))
        .map_err(fail)?;
    let mut rows = later.query([first, entry]).map_err(fail)?;
    while let Some(row) = rows.next().map_err(fail)? {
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
        Effect::Created { path, .. } | Effect::Recycled { path, .. } => (path, None, true),
        Effect::Moved { from, to, .. } => (from, Some(to), true),
        Effect::Attributes { path, .. } | Effect::FolderRemoved { path, .. } => (path, None, false),
    };
    [Some(first), second]
        .into_iter()
        .flatten()
        .map(move |path| (path, deep))
}

/// An operation that is being carried out.
pub struct Running {
    journal: Arc<Inner>,
    disk: Arc<dyn Disk>,
    id: i64,
    entry: i64,
    step: i64,
    prefix: String,
    finished: bool,
}

impl Running {
    /// The entry that this makes, undoes or redoes.
    pub fn entry(&self) -> u64 {
        self.entry.cast_unsigned()
    }

    /// Ends the operation. `items` is the number that the journal shows. Returns whether the
    /// entry can be undone now.
    ///
    /// Announced changes that were not settled leave the operation unfinished, as a crash
    /// would, and the next [`Journal::recover`] settles them.
    pub fn finish(mut self, end: End, items: u32) -> Result<bool> {
        let done = self.journal.write(|db| {
            let open: bool = db
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM effects WHERE operation = ?1 AND settled = 0)",
                    [self.id],
                    |row| row.get(0),
                )
                .map_err(fail)?;
            if open {
                return Err(ErrorCode::Internal.into());
            }
            let can_undo = close(db, self.id, self.entry, end, items).map_err(fail)?;
            if self.step == DO && items == 0 && !can_undo {
                // Nothing happened, so there is nothing to tell.
                db.execute("DELETE FROM operations WHERE id = ?1", [self.id])
                    .map_err(fail)?;
            }
            Ok(can_undo)
        })?;
        self.finished = true;
        Ok(done)
    }

    fn has_changed(&self, db: &Connection) -> Result<()> {
        db.prepare_cached("UPDATE operations SET changed = 1 WHERE id = ?1")
            .and_then(|mut mark| mark.execute([self.id]))
            .map_err(fail)
            .map(drop)
    }

    /// What has the name `path`, and whether something may have it.
    fn look(&self, path: &Path) -> (Option<Facts>, bool) {
        match self.disk.facts(path) {
            Ok(facts) => (Some(facts), true),
            Err(e) => (None, !is_gone(e.kind())),
        }
    }

    fn row<'a>(&self, effect: &Effect, through: Option<&'a Path>) -> Result<Announced<'a>> {
        let mut row = Announced {
            effect: Stored::new(effect),
            through,
            complete: false,
            taken: false,
            volume: None,
            item: None,
        };
        let waiting = through.map(|path| self.disk.facts(path));
        row.item = match waiting {
            Some(Ok(facts)) => {
                row.complete = true;
                Some(facts)
            }
            // Whether that is a complete copy must not be recorded wrongly.
            Some(Err(e)) if !is_gone(e.kind()) => return Err(ErrorInfo::from_io(&e)),
            _ => match effect {
                // This is what has the name of the new item until now.
                Effect::Created { path: to, .. } => self.arrival(&mut row, to),
                Effect::Moved { to, stamp, .. } if stamp.items == 0 => self.arrival(&mut row, to),
                Effect::Moved { from: path, .. }
                | Effect::Recycled { path, .. }
                | Effect::FolderRemoved { path, .. } => {
                    let (there, taken) = self.look(path);
                    row.taken = taken;
                    there
                }
                Effect::Attributes { .. } => None,
            },
        };
        let id = row.item.and_then(|facts| facts.id);
        row.volume = row.volume.or(id.map(|id| id.volume));
        Ok(row)
    }

    fn arrival(&self, row: &mut Announced<'_>, to: &Path) -> Option<Facts> {
        let (there, taken) = self.look(to);
        row.taken = taken;
        if there.is_none() {
            // Only the drive is known yet, from the folder above.
            let above = to.parent().and_then(|p| self.disk.facts(p).ok());
            row.volume = above.and_then(|facts| facts.id).map(|id| id.volume);
        }
        there
    }
}

/// An effect as it is written when it is announced.
struct Announced<'a> {
    effect: Stored,
    through: Option<&'a Path>,
    complete: bool,
    taken: bool,
    volume: Option<u64>,
    item: Option<Facts>,
}

fn is_gone(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::NotFound | ErrorKind::NotADirectory)
}

impl Recorder for Running {
    fn prefix(&self) -> &str {
        &self.prefix
    }

    fn staging(&self, folder: &Path) -> Result<()> {
        let id = self.disk.facts(folder).ok().and_then(|f| f.id);
        self.journal.write(|db| {
            db.prepare_cached("INSERT OR IGNORE INTO staging VALUES (?1, ?2, ?3)")
                .and_then(|mut insert| {
                    let volume = id.map(|FileId { volume, .. }| volume.cast_signed());
                    insert.execute(params![self.id, store::to_blob(folder), volume])
                })
                .map_err(fail)
                .map(drop)
        })
    }

    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        // Files are looked up before the database is locked.
        let rows = changes
            .iter()
            .map(|(effect, through)| self.row(effect, through.as_deref()))
            .collect::<Result<Vec<_>>>()?;
        self.journal.write(|db| {
            let mut insert = db
                .prepare_cached(
                    "INSERT INTO effects (operation, kind, path, other, a, b, digest, through,
                     complete, taken, volume, file, folder, size, date)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                )
                .map_err(fail)?;
            rows.iter()
                .map(|row| {
                    let known = row.item.as_ref().map(Known::of);
                    let id = known.and_then(|known| known.id);
                    insert
                        .insert(params![
                            self.id,
                            row.effect.kind,
                            row.effect.path,
                            row.effect.other,
                            row.effect.a,
                            row.effect.b,
                            row.effect.digest,
                            row.through.map(store::to_blob),
                            row.complete,
                            row.taken,
                            row.volume.map(u64::cast_signed),
                            id.map(|id| id.file.to_le_bytes()),
                            known.map(|known| known.folder),
                            known.map(|known| known.size.cast_signed()),
                            known.map(|known| known.date),
                        ])
                        .map(i64::cast_unsigned)
                        .map_err(fail)
                })
                .collect()
        })
    }

    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
        self.journal.write(|db| {
            for (id, effect) in results {
                settle(db, self.entry, self.step, id.cast_signed(), effect.as_ref())
                    .map_err(fail)?;
            }
            Ok(())
        })
    }

    fn reversed(&self, effects: &[u64]) -> Result<()> {
        self.journal.write(|db| {
            for effect in effects {
                db.prepare_cached("UPDATE effects SET reversed = 1 WHERE id = ?1")
                    .and_then(|mut mark| mark.execute([effect.cast_signed()]))
                    .map_err(fail)?;
            }
            self.has_changed(db)
        })
    }

    fn kept(&self, effect: u64, stamp: Stamp) -> Result<()> {
        self.journal.write(|db| {
            keep(db, effect.cast_signed(), stamp).map_err(fail)?;
            self.has_changed(db)
        })
    }

    fn refine(&self, effect: u64, parts: &[Effect]) -> Result<Vec<u64>> {
        self.journal.write(|db| {
            let operation: i64 = db
                .query_row(
                    "DELETE FROM effects WHERE id = ?1 AND settled = 1 RETURNING operation",
                    [effect.cast_signed()],
                    |row| row.get(0),
                )
                .map_err(fail)?;
            let mut insert = db
                .prepare_cached(
                    "INSERT INTO effects (operation, kind, path, other, a, b, digest, settled)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
                )
                .map_err(fail)?;
            parts
                .iter()
                .map(|part| {
                    let row = Stored::new(part);
                    insert
                        .insert(params![
                            operation, row.kind, row.path, row.other, row.a, row.b, row.digest
                        ])
                        .map(i64::cast_unsigned)
                        .map_err(fail)
                })
                .collect()
        })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.finished {
            self.journal.release(self.id);
        }
    }
}

/// Settles one effect. When an undo or redo made it, the effect that it takes back is marked
/// in the same transaction.
fn settle(
    db: &Connection,
    entry: i64,
    step: i64,
    id: i64,
    effect: Option<&Effect>,
) -> rusqlite::Result<()> {
    let Some(effect) = effect else {
        return db
            .prepare_cached("DELETE FROM effects WHERE id = ?1")?
            .execute([id])
            .map(drop);
    };
    let row = Stored::new(effect);
    let values = params![id, row.kind, row.path, row.other, row.a, row.b, row.digest];
    // Mostly it turned out as announced, and then the indexes can stay as they are.
    let as_announced = db
        .prepare_cached(
            "UPDATE effects SET a = ?5, b = ?6, digest = ?7, settled = 1, through = NULL,
             volume = NULL, file = NULL, folder = NULL, size = NULL, date = NULL
             WHERE id = ?1 AND +kind = ?2 AND path = ?3 AND other IS ?4",
        )?
        .execute(values)?;
    if as_announced == 0 {
        db.prepare_cached(
            "UPDATE effects SET kind = ?2, path = ?3, other = ?4, a = ?5, b = ?6, digest = ?7,
             settled = 1, through = NULL, volume = NULL, file = NULL, folder = NULL,
             size = NULL, date = NULL WHERE id = ?1",
        )?
        .execute(values)?;
    }
    if row.kind == store::MOVED && step != DO {
        join_moves(db, entry, step, id, &row)?;
    }
    if step == DO || step == AGAIN {
        return Ok(());
    }
    let (kind, path, other) = match row.kind {
        // Also the removal of a folder, below.
        store::CREATED => (store::RECYCLED, &row.path, None),
        store::RECYCLED | store::FOLDER_REMOVED => (store::CREATED, &row.path, None),
        store::MOVED => (
            store::MOVED,
            row.other.as_ref().unwrap_or(&row.path),
            Some(&row.path),
        ),
        _ => (row.kind, &row.path, None),
    };
    let also = if row.kind == store::CREATED {
        store::FOLDER_REMOVED
    } else {
        kind
    };
    // SQLite compiles a query again whenever a value is bound that could change its plan: one for
    // a plain `kind`, on which an index depends, or a 0 or 1 that is compared alone.
    let reversed = db
        .prepare_cached(
            "UPDATE effects SET reversed = 1 WHERE id = (
                 SELECT e.id FROM effects e JOIN operations o ON o.id = e.operation
                 WHERE e.path = ?1 AND e.other IS coalesce(?2, e.other)
                 AND +e.kind IN (?3, ?6)
                 AND e.reversed = 0 AND o.entry = ?4 AND (o.step = 1) = (?5 = 1)
                 ORDER BY e.id DESC LIMIT 1)",
        )?
        .execute(params![path, other, kind, entry, step == REDO, also])?;
    if reversed == 0 && row.kind == store::MOVED {
        // The item got another name than the one that it had before, from which the next
        // attempt can start.
        db.prepare_cached(&format!(
            "UPDATE effects SET other = ?4 WHERE id = ({MOVED_TO} AND (o.step = 1) = (?3 = 1)
             ORDER BY e.id DESC LIMIT 1)"
        ))?
        .execute(params![row.path, entry, step == REDO, row.other])?;
    }
    Ok(())
}

/// See [`Recorder::kept`].
fn keep(db: &Connection, effect: i64, stamp: Stamp) -> rusqlite::Result<()> {
    let stamp = store::stamp(stamp);
    db.prepare_cached("UPDATE effects SET reversed = 0, a = ?2, b = ?3, digest = ?4 WHERE id = ?1")?
        .execute(params![effect, stamp.0, stamp.1, stamp.2])
        .map(drop)
}

/// The effect of an entry that moved an item to a path.
const MOVED_TO: &str = "SELECT e.id FROM effects e JOIN operations o ON o.id = e.operation
    WHERE e.other = ?1 AND e.kind = 1 AND e.reversed = 0 AND o.entry = ?2";

/// Makes one move of two when an earlier attempt had brought the item only to another name.
/// All effects that are taken back together have to be independent of their order.
fn join_moves(
    db: &Connection,
    entry: i64,
    step: i64,
    id: i64,
    row: &Stored,
) -> rusqlite::Result<()> {
    // Spares looking for the path of every item in the first attempt.
    let is_first = db
        .prepare_cached(
            "SELECT NOT EXISTS (SELECT 1 FROM operations WHERE entry = ?1
             AND (step = 1) = (?2 = 1) AND id < (SELECT operation FROM effects WHERE id = ?3))",
        )?
        .query_row(params![entry, step == UNDO, id], |row| row.get(0))?;
    if is_first {
        return Ok(());
    }
    let earlier: Option<(i64, Vec<u8>)> = db
        .prepare_cached(&format!(
            "SELECT id, path FROM effects WHERE id = ({MOVED_TO} AND (o.step = 1) = (?3 = 1)
             AND o.id < (SELECT operation FROM effects WHERE id = ?4)
             ORDER BY e.id DESC LIMIT 1)"
        ))?
        .query_row(params![row.path, entry, step == UNDO, id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    let Some((earlier, from)) = earlier else {
        return Ok(());
    };
    db.prepare_cached("UPDATE effects SET path = ?2 WHERE id = ?1")?
        .execute(params![id, from])?;
    db.prepare_cached("DELETE FROM effects WHERE id = ?1")?
        .execute([earlier])
        .map(drop)
}

/// Ends an operation and updates its entry. Returns whether the entry can be undone.
fn close(db: &Connection, id: i64, entry: i64, end: End, items: u32) -> rusqlite::Result<bool> {
    db.execute(
        "UPDATE operations SET state = ?2, items = ?3, owner = NULL WHERE id = ?1",
        params![id, end as i64, items],
    )?;
    db.execute("DELETE FROM staging WHERE operation = ?1", [id])?;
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
    db.query_row(
        &format!("SELECT {HAS_EFFECTS} FROM operations o WHERE o.id = ?1"),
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

fn now_ms() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.unwrap_or(Duration::ZERO).as_millis();
    i64::try_from(now).unwrap_or(i64::MAX)
}
