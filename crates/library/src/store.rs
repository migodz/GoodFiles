//! The database file: opening, upgrading, backing up and repairing it.
//!
//! What is stored here was typed in by hand and cannot be made again. So nothing is ever put in
//! place of the database unless it is finished and on the disk, and an empty database is made
//! only when there is no other copy: whatever cannot be judged is an error.
//!
//! Beside `library.db` there can be
//! - `library.backup.db` and `library.backup-previous.db`, the last two backups;
//! - `library.saved.db`, what a repair or a restore puts in place next. It exists only until
//!   that is done, so the next start finishes what was interrupted;
//! - `library.damaged-<time>.db`, what a repair has replaced, see `Remains`;
//! - `library.lock`, held by the process that does any of this.

mod merge;

use gf_contracts::{ErrorCode, ErrorInfo, path_text};
use gf_runtime::Result;
use merge::{Merged, Source};
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior, ffi};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Raise it with every change of the tables, add a step to `upgrade`, and let `merge` read the
/// older tables too: until then it finds nothing in an older database.
const VERSION: i64 = 1;

/// How long a request waits while another process writes.
const PATIENCE: Duration = Duration::from_secs(2);

/// How long the user waits for another process that keeps traces of what was cleared. The
/// background tries again.
const SHORT_PATIENCE: Duration = Duration::from_millis(50);

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// A backup is made at most this often.
const BACKUP_AGE: Duration = DAY;

/// What a repair has replaced, and a backup that has much more in it than the later ones, are
/// kept this long.
const KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Replaced databases that are kept at most.
const KEEP_DAMAGED: usize = 2;

/// Tables that show what the user did. They are in no backup, so that clearing them is final,
/// and they are given up when they are damaged.
const PRIVATE: [&str; 3] = ["tag_changes", "recent", "search_history"];

/// Columns that a table needs so that its rows can follow their files, see `follow`. A row is
/// `removed` when the file was deleted or another one took its place, which can be undone, and
/// `missing` when the file was not there at the last look. `seen_ms` is when the file was
/// recognised there, `origin` the path from which an application seems to have put it aside,
/// and the background looks soon at files that are `unseen`. Beside these, `folder` says
/// whether it is a folder, or was one when it was last there.
const FOLLOWS: &str = "
    path TEXT NOT NULL, key TEXT NOT NULL,
    volume INT, file BLOB, created_ns INT, seen_ms INT, origin TEXT,
    removed_ms INT, missing_ms INT, unseen INT NOT NULL DEFAULT 1";

/// What a database command can fail with.
pub enum Failure {
    /// Says what the caller did wrong.
    Refused(ErrorInfo),
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error)
    }
}

impl From<ErrorCode> for Failure {
    fn from(code: ErrorCode) -> Self {
        Self::Refused(code.into())
    }
}

impl Failure {
    pub fn is_damage(&self) -> bool {
        match self {
            // A text that is stored is not what it should be.
            Self::Refused(info) => info.code == ErrorCode::Corrupt,
            Self::Database(error) => is_damage(error),
        }
    }

    pub fn info(self, file: &Path) -> ErrorInfo {
        use rusqlite::ErrorCode as Code;
        let error = match self {
            Self::Refused(info) => return info,
            Self::Database(error) => error,
        };
        let code = match error.sqlite_error_code() {
            Some(Code::DatabaseBusy | Code::DatabaseLocked) => ErrorCode::InUse,
            Some(Code::DiskFull) => ErrorCode::DiskFull,
            Some(Code::ReadOnly) => ErrorCode::ReadOnly,
            Some(Code::CannotOpen | Code::PermissionDenied) => ErrorCode::AccessDenied,
            // The file that connections share could not grow.
            _ if extended(&error) == Some(ffi::SQLITE_IOERR_SHMSIZE) => ErrorCode::DiskFull,
            _ if is_damage(&error) => ErrorCode::Corrupt,
            _ => ErrorCode::Internal,
        };
        ErrorInfo::new(code).at(path_text(file))
    }
}

/// Also what follows from damage that SQLite does not notice. When there is none after all, a
/// repair does nothing.
fn is_damage(error: &rusqlite::Error) -> bool {
    use rusqlite::Error::{FromSqlConversionFailure, InvalidColumnType, SqlInputError, Utf8Error};
    match error {
        Utf8Error(..) | InvalidColumnType(..) | FromSqlConversionFailure(..) => true,
        // A table or a column that is not there.
        SqlInputError { .. } => true,
        _ => {
            matches!(
                extended(error),
                Some(
                    ffi::SQLITE_ERROR
                    // Lengths that cannot be.
                    | ffi::SQLITE_TOOBIG
                    | ffi::SQLITE_NOMEM
                    // The drive cannot read a part of the file.
                    | ffi::SQLITE_IOERR_READ
                    | ffi::SQLITE_IOERR_SHORT_READ
                    | ffi::SQLITE_IOERR_DATA
                    | ffi::SQLITE_IOERR_CORRUPTFS
                )
            ) || matches!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
            )
        }
    }
}

fn extended(error: &rusqlite::Error) -> Option<i32> {
    error.sqlite_error().map(|error| error.extended_code.into())
}

pub type Done<T> = std::result::Result<T, Failure>;

/// Opens the database. When it is missing or empty, an unfinished repair or a backup takes its
/// place, and only without any of them a new one is made. This is also what happens when the
/// user has deleted only this file; to start anew, the files beside it have to go too. A
/// database that a newer version wrote is left alone.
pub fn open(file: &Path) -> Done<Connection> {
    if let Some(folder) = file.parent() {
        // Opening reports what is wrong.
        let _ = std::fs::create_dir_all(folder);
    }
    if let Some(data) = open_existing(file)? {
        return Ok(data);
    }
    let _lock = lock(file, PATIENCE)?;
    // Another process may have done it meanwhile.
    if open_to_read(file)?.is_none() {
        restore(file)?;
    }
    open_existing(file)?.ok_or_else(corrupt)
}

/// `None` when there is nothing in the file, or no file.
fn open_existing(file: &Path) -> Done<Option<Connection>> {
    // SQLite deletes the write-ahead log of an empty file.
    if size(file)? == 0 {
        return Ok(None);
    }
    // Without the right to create it: it can disappear at any moment.
    let mut data = match Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE) {
        Err(_) if size(file)? == 0 => return Ok(None),
        opened => opened?,
    };
    data.busy_timeout(PATIENCE)?;
    let known = version(&data)?;
    if known > VERSION {
        return Err(ErrorCode::Unsupported.into());
    }
    if known == 0 {
        // It never was a finished database, or it is not one any more.
        return if is_empty(&data)? {
            Ok(None)
        } else {
            Err(corrupt())
        };
    }
    // `FULL` keeps what was stored through a power failure. `secure_delete` overwrites what the
    // user removes. The cache is small, because the whole database is.
    data.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = FULL;
         PRAGMA secure_delete = ON;
         PRAGMA foreign_keys = ON;
         PRAGMA cache_size = -512;",
    )?;
    if known < VERSION {
        upgrade(&mut data)?;
    }
    Ok(Some(data))
}

fn corrupt() -> Failure {
    let error = ffi::Error::new(ffi::SQLITE_CORRUPT);
    rusqlite::Error::SqliteFailure(error, None).into()
}

/// Nothing was ever stored. Pages without tables are what damage has left.
fn is_empty(data: &Connection) -> rusqlite::Result<bool> {
    let pages: i64 = data.query_row("PRAGMA page_count", [], |row| row.get(0))?;
    Ok(pages <= 1 && !data.prepare("SELECT 1 FROM sqlite_schema")?.exists([])?)
}

/// 0 for a database that is empty or was never finished.
fn version(data: &Connection) -> Done<i64> {
    let version = data.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    // Damage must not look like a newer version, which nobody would repair.
    let is_version = (0..1000).contains(&version);
    is_version.then_some(version).ok_or_else(corrupt)
}

fn schema(data: &Connection) -> rusqlite::Result<Vec<String>> {
    data.prepare("SELECT sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY name")?
        .query_map([], |row| row.get(0))?
        .collect()
}

fn our_schema() -> Done<Vec<String>> {
    let mut data = Connection::open_in_memory()?;
    upgrade(&mut data)?;
    Ok(schema(&data)?)
}

/// Some of it is for commands that are still to come, so that the tables stay as they are then:
/// - `tags.view` is the view of the page of a tag;
/// - `tag_changes` has what undoing and redoing a change of tags needs, as JSON;
/// - `recent.target_ms` is when something was last copied or moved to a folder. The folder may
///   never have been opened, then `opened_ms` is 0.
fn upgrade(data: &mut Connection) -> Done<()> {
    let change = begin(data)?;
    // Another process may have done it meanwhile.
    if version(&change)? < 1 {
        // Without `AUTOINCREMENT`, a number that is free again would go to another file, which
        // older copies of the database don't know.
        let tables = format!(
            "CREATE TABLE tags (
                 id TEXT PRIMARY KEY, name TEXT NOT NULL, color TEXT NOT NULL,
                 position INT NOT NULL, sidebar INT NOT NULL, view TEXT);
             CREATE TABLE deleted_tags (id TEXT PRIMARY KEY, at_ms INT NOT NULL);
             CREATE TABLE tag_changes (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, at_ms INT NOT NULL,
                 content TEXT NOT NULL);
             CREATE TABLE items (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, {FOLLOWS}, parent TEXT NOT NULL,
                 folder INT, note TEXT, view TEXT, changed_ms INT);
             CREATE UNIQUE INDEX items_key ON items (key) WHERE removed_ms ISNULL;
             CREATE INDEX items_away ON items (key)
                 WHERE removed_ms NOTNULL OR missing_ms NOTNULL;
             CREATE INDEX items_unseen ON items (id) WHERE unseen > 0;
             CREATE INDEX items_parent ON items (parent);
             CREATE TABLE item_tags (
                 tag TEXT NOT NULL REFERENCES tags ON DELETE CASCADE,
                 item INT NOT NULL REFERENCES items ON DELETE CASCADE,
                 PRIMARY KEY (tag, item)) WITHOUT ROWID;
             CREATE INDEX item_tags_item ON item_tags (item);
             CREATE TABLE favorites (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, {FOLLOWS}, folder INT,
                 position INT NOT NULL, changed_ms INT);
             CREATE UNIQUE INDEX favorites_key ON favorites (key) WHERE removed_ms ISNULL;
             CREATE INDEX favorites_away ON favorites (key)
                 WHERE removed_ms NOTNULL OR missing_ms NOTNULL;
             CREATE INDEX favorites_unseen ON favorites (id) WHERE unseen > 0;
             CREATE TABLE hidden (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, {FOLLOWS}, folder INT,
                 position INT NOT NULL, changed_ms INT);
             CREATE UNIQUE INDEX hidden_key ON hidden (key) WHERE removed_ms ISNULL;
             CREATE INDEX hidden_away ON hidden (key)
                 WHERE removed_ms NOTNULL OR missing_ms NOTNULL;
             CREATE INDEX hidden_unseen ON hidden (id) WHERE unseen > 0;
             CREATE TABLE recent (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, {FOLLOWS}, folder INT NOT NULL,
                 opened_ms INT NOT NULL, score REAL NOT NULL, target_ms INT);
             CREATE UNIQUE INDEX recent_key ON recent (key) WHERE removed_ms ISNULL;
             CREATE INDEX recent_away ON recent (key)
                 WHERE removed_ms NOTNULL OR missing_ms NOTNULL;
             CREATE INDEX recent_unseen ON recent (id) WHERE unseen > 0;
             CREATE TABLE saved_searches (
                 id TEXT PRIMARY KEY, name TEXT NOT NULL, query TEXT NOT NULL,
                 position INT NOT NULL);
             CREATE TABLE search_history (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, text TEXT NOT NULL UNIQUE,
                 at_ms INT NOT NULL);
             PRAGMA user_version = 1;"
        );
        // SQLite keeps this text. On the first page alone, it is not lost with another one. So
        // it has to be short.
        let tables: Vec<&str> = tables.split_whitespace().collect();
        let tables = tables.join(" ").replace(", ", ",").replace(" (", "(");
        change.execute_batch(&tables)?;
    }
    change.commit()?;
    Ok(())
}

/// Takes the right to write at once: a change that first reads could otherwise fail when
/// another process writes in between.
pub fn begin(data: &mut Connection) -> rusqlite::Result<Transaction<'_>> {
    data.transaction_with_behavior(TransactionBehavior::Immediate)
}

fn beside(file: &Path, name: &str) -> PathBuf {
    file.with_extension(format!("{name}.db"))
}

/// Name of a file that SQLite keeps beside the database.
fn with(file: &Path, end: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(end);
    name.into()
}

fn failed(file: &Path) -> impl Fn(std::io::Error) -> Failure {
    move |error| Failure::Refused(ErrorInfo::from_io(&error).at(path_text(file)))
}

/// 0 without a file. Fails when it can't be told whether there is one.
fn size(file: &Path) -> Done<u64> {
    match std::fs::metadata(file) {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(failed(file)(error)),
    }
}

fn rename(from: &Path, to: &Path) -> Done<()> {
    #[cfg(test)]
    trouble::step().map_err(failed(from))?;
    std::fs::rename(from, to).map_err(failed(from))
}

fn remove(file: &Path) -> Done<()> {
    #[cfg(test)]
    trouble::step().map_err(failed(file))?;
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(failed(file)(error)),
        _ => Ok(()),
    }
}

fn sync(file: &Path) -> Done<()> {
    #[cfg(test)]
    trouble::step().map_err(failed(file))?;
    let written = OpenOptions::new().write(true).open(file);
    written
        .and_then(|written| written.sync_all())
        .map_err(failed(file))
}

/// Keeps other processes and threads from replacing files until the result is dropped. `None`
/// where there can be no lock, as on some network drives.
fn lock(file: &Path, patience: Duration) -> Done<Option<File>> {
    let start = Instant::now();
    loop {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(file.with_extension("lock"))
            .map_err(TryLockError::Error)
            .and_then(|lock| lock.try_lock().map(|()| lock));
        match lock {
            Ok(lock) => return Ok(Some(lock)),
            Err(TryLockError::Error(error))
                if ErrorInfo::from_io(&error).code != ErrorCode::InUse =>
            {
                return Ok(None);
            }
            Err(_) if start.elapsed() >= patience => {
                return Err(Failure::Refused(
                    ErrorInfo::new(ErrorCode::InUse).at(path_text(file)),
                ));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// Read only, so that a file that is examined stays as it is. `None` when there is no file, or
/// nothing in it. Fails when it can't be judged, because another program keeps it for example.
fn open_to_read(file: &Path) -> Done<Option<Source>> {
    if size(file)? == 0 {
        return Ok(None);
    }
    let data = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    data.busy_timeout(PATIENCE)?;
    // Everything as it is at one moment.
    data.execute_batch("BEGIN")?;
    let sound = match judge(&data) {
        Err(failure) if failure.is_damage() => Some(false),
        judged => judged?,
    };
    if sound == Some(false) {
        // SQLite does not say why it cannot read.
        let read = File::open(file).and_then(|mut file| {
            let mut part = vec![0; 1 << 16];
            while file.read(&mut part)? > 0 {}
            Ok(())
        });
        if let Err(error) = read
            && [ErrorCode::InUse, ErrorCode::AccessDenied]
                .contains(&ErrorInfo::from_io(&error).code)
        {
            return Err(failed(file)(error));
        }
        // Otherwise SQLite reads nothing at all from a file whose end is missing.
        data.execute_batch("PRAGMA writable_schema = ON")?;
    }
    Ok(sound.map(|sound| Source { data, sound }))
}

/// Whether the database is sound, `None` when there is nothing in it.
fn judge(data: &Connection) -> Done<Option<bool>> {
    let known = version(data)?;
    if known > VERSION {
        return Err(ErrorCode::Unsupported.into());
    }
    if known == 0 && is_empty(data)? {
        return Ok(None);
    }
    let sound = known > 0
        && (known < VERSION || schema(data)? == our_schema()?)
        && is_ok(data, "integrity_check")?
        && !data
            .prepare("SELECT 1 FROM pragma_foreign_key_check")?
            .exists([])?
        && merge::all_fit(data)?;
    Ok(Some(sound))
}

fn is_ok(data: &Connection, check: &str) -> Done<bool> {
    let answer: String = data.query_row(&format!("PRAGMA {check}(1)"), [], |row| row.get(0))?;
    Ok(answer == "ok")
}

/// Fails when a request would meet damage sooner or later.
pub fn check(file: &Path) -> Done<()> {
    match open_to_read(file)? {
        Some(source) if !source.sound => Err(corrupt()),
        _ => Ok(()),
    }
}

/// Lets `fill` write a new database, which appears as `target` only when it is finished and on
/// the disk, and not at all when there is nothing for it.
fn write_new(target: &Path, fill: impl FnOnce(&Connection) -> Done<Merged>) -> Done<Merged> {
    // Only one process writes, see `lock`.
    let part = target.with_extension("part");
    let write = || {
        remove(&part)?;
        let mut new = Connection::open(&part)?;
        // Until it is finished, it is worth nothing.
        new.execute_batch(
            "PRAGMA journal_mode = OFF;
             PRAGMA synchronous = OFF;
             PRAGMA secure_delete = ON;",
        )?;
        #[cfg(test)]
        trouble::limit(&new)?;
        upgrade(&mut new)?;
        let change = new.transaction()?;
        let merged = fill(&change)?;
        change.commit()?;
        new.close().map_err(|(_, error)| error)?;
        if merged.any {
            sync(&part)?;
            rename(&part, target)?;
        } else {
            remove(&part)?;
        }
        Ok(merged)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

/// Those that are there.
fn open_all(files: &[&Path]) -> Done<Vec<Source>> {
    let opened = files.iter().map(|file| open_to_read(file));
    opened.filter_map(Done::transpose).collect()
}

/// Writes a new database with everything that can be read from the sources, see `merge`. They
/// are closed when this is done: one of them can be the target.
fn gather(sources: Vec<Source>, target: &Path, private: bool, go_on: &GoOn) -> Done<Merged> {
    write_new(target, move |new| {
        merge::merge(&sources, new, private, go_on)
    })
}

/// Fails when the work is no longer wanted.
type GoOn<'a> = dyn Fn() -> Done<()> + 'a;

/// The other copies, the newest first.
fn copies(file: &Path) -> [PathBuf; 3] {
    ["saved", "backup", "backup-previous"].map(|name| beside(file, name))
}

/// Writes `saved` from the sources. When nothing can be read from them, it is empty, but only
/// if there is no other copy that somebody may still be able to read. Returns whether nothing
/// that the user has typed in was lost from the first source.
fn save(file: &Path, sources: Vec<Source>) -> Done<bool> {
    let copies = copies(file);
    let merged = gather(sources, &copies[0], true, &|| Ok(()))?;
    if merged.any {
        return Ok(merged.complete);
    }
    for copy in &copies {
        if size(copy)? > 0 {
            return Err(Failure::Refused(
                ErrorInfo::new(ErrorCode::Corrupt).at(path_text(copy)),
            ));
        }
    }
    write_new(&copies[0], |_| {
        Ok(Merged {
            any: true,
            complete: false,
            sound: false,
        })
    })?;
    Ok(false)
}

/// The database is missing or empty.
fn restore(file: &Path) -> Done<()> {
    let copies = copies(file);
    // One that is finished needs no more room on the disk.
    if !open_to_read(&copies[0])?.is_some_and(|saved| saved.sound) {
        save(file, open_all(&copies.each_ref().map(PathBuf::as_path))?)?;
    }
    // Without the database, a log that a repair has left belongs to what it has replaced.
    let saved = std::fs::metadata(&copies[0]).and_then(|saved| saved.modified());
    let since = saved.map_or(u128::MAX, millis);
    let replaced = remains(file)?.into_iter().rev().find(|remains| {
        let has_log = remains.files.contains(&with(&remains.database, "-wal"));
        !has_log && u128::from(remains.time) >= since
    });
    let name = replaced.map_or_else(|| Remains::name(file, Kind::Damaged), |it| it.database);
    put_in_place(file, &name)
}

/// Can be repeated until it succeeds. `damaged` names what is left of the former database.
fn put_in_place(file: &Path, damaged: &Path) -> Done<()> {
    // SQLite would apply this log to any database of that name.
    let log = with(file, "-wal");
    if size(&log)? > 0 {
        rename(&log, &with(damaged, "-wal"))?;
    }
    // Made again from the log when it is needed.
    remove(&with(file, "-shm"))?;
    rename(&beside(file, "saved"), file)
}

fn millis(time: SystemTime) -> u128 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

/// Puts a sound database in place of a damaged one: what can still be read from it, completed
/// from the last backup. The damaged file is kept beside it. No connection of this process may
/// be open.
pub fn repair(file: &Path) -> Result<()> {
    try_repair(file).map_err(|failure| failure.info(file))
}

fn try_repair(file: &Path) -> Done<()> {
    let _lock = lock(file, PATIENCE)?;
    let mut sources = match open_to_read(file)? {
        None => return restore(file),
        // Another process may have done it meanwhile.
        Some(source) if source.sound => return Ok(()),
        Some(source) => vec![source],
    };
    sources.extend(open_all(&copies(file).each_ref().map(PathBuf::as_path))?);
    let kind = if save(file, sources)? {
        Kind::Saved
    } else {
        Kind::Damaged
    };
    // From here on, `saved` has everything, and `open` finishes what is interrupted.
    let replaced = Remains::name(file, kind);
    // Fails while another process uses the file; nothing has changed then.
    rename(file, &replaced)?;
    put_in_place(file, &replaced)?;
    forget_remains(file, KEEP)
}

/// Makes a backup when the last one is old and something has changed since. A damaged
/// database never replaces a good backup: this fails then, and the caller has to repair it.
/// Between the steps it asks whether it has to stop.
pub fn back_up(file: &Path, stopping: &dyn Fn() -> bool) -> Done<()> {
    let go_on = || match stopping() {
        true => Err(ErrorCode::Cancelled.into()),
        false => Ok(()),
    };
    let [saved, backup, previous] = copies(file);
    let changed = |file: &Path| std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let is_due = || {
        let latest = changed(file).max(changed(&with(file, "-wal")));
        let old = changed(&backup).is_none_or(|last| {
            // A clock that was wrong would keep it new for years.
            let ahead = last > SystemTime::now() + BACKUP_AGE;
            ahead || (age(last) >= BACKUP_AGE && latest > Some(last))
        });
        // It is left from a repair that failed. The next backup is newer.
        old || saved.exists()
    };
    if !is_due() {
        return Ok(());
    }
    go_on()?;
    let _lock = lock(file, Duration::ZERO)?;
    // Another process may have done it meanwhile.
    if !is_due() {
        return Ok(());
    }
    let Some(source) = open_to_read(file)? else {
        return Ok(());
    };
    go_on()?;
    let next = beside(file, "next");
    let done = gather(vec![source], &next, false, &go_on).and_then(|merged| {
        if !merged.sound {
            return Err(corrupt());
        }
        // Damage to the log cannot take away more than what is newer than the backup.
        write_log(file)?;
        go_on()?;
        // The user may have deleted everything on purpose, or something has gone wrong. That
        // can't be told apart, so a backup with much more in it stays for some time as the
        // previous one.
        let Some(last) = counts(&backup)? else {
            return Ok(());
        };
        go_on()?;
        let is_kept = counts(&previous)?.is_some_and(|before| {
            let much_less = last
                .iter()
                .zip(before)
                .any(|(last, before)| last * 2 < before);
            much_less && changed(&previous).is_some_and(|since| age(since) < KEEP)
        });
        if !is_kept {
            rename(&backup, &previous)?;
            // It counts from now on, however old it is.
            let touched = OpenOptions::new().write(true).open(&previous);
            let _ = touched.and_then(|file| file.set_modified(SystemTime::now()));
        }
        Ok(())
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&next);
        return done;
    }
    rename(&next, &backup)?;
    remove(&saved)
}

/// Writes what is in the log to the database, unless another process uses it.
fn write_log(file: &Path) -> Done<()> {
    let data = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    data.busy_timeout(SHORT_PATIENCE)?;
    match data.query_row("PRAGMA wal_checkpoint", [], |_| Ok(())) {
        Err(error) if is_damage(&error) => Err(error.into()),
        _ => Ok(()),
    }
}

fn age(time: SystemTime) -> Duration {
    SystemTime::now().duration_since(time).unwrap_or_default()
}

/// Rows of each kind that the user has made. `None` for a file that is missing or damaged.
fn counts(file: &Path) -> Done<Option<[i64; 7]>> {
    if size(file)? == 0 {
        return Ok(None);
    }
    let data = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    data.busy_timeout(PATIENCE)?;
    let count = || -> Done<Option<[i64; 7]>> {
        if !is_ok(&data, "quick_check")? {
            return Ok(None);
        }
        let mut counts = [0; 7];
        let tables = [
            "tags",
            "item_tags",
            "saved_searches",
            "favorites WHERE removed_ms IS NULL",
            "hidden WHERE removed_ms IS NULL",
            "items WHERE removed_ms IS NULL AND note IS NOT NULL",
            "items WHERE removed_ms IS NULL AND view IS NOT NULL",
        ];
        for (count, table) in counts.iter_mut().zip(tables) {
            let sql = format!("SELECT count(*) FROM {table}");
            *count = data.query_row(&sql, [], |row| row.get(0))?;
        }
        Ok(Some(counts))
    };
    match count() {
        Err(failure) if failure.is_damage() => Ok(None),
        counts => counts,
    }
}

/// Empties the write-ahead log, which still has what was deleted. While another process reads
/// or writes, that is left to `tidy`, or to the process that closes the database last.
fn empty_log(data: &Connection, file: &Path) -> Done<()> {
    if size(&with(file, "-wal"))? == 0 {
        return Ok(());
    }
    let patience: u32 = data.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?;
    data.busy_timeout(SHORT_PATIENCE)?;
    let done = data.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    data.busy_timeout(Duration::from_millis(patience.into()))?;
    match done {
        Err(error) if is_damage(&error) => Err(error.into()),
        _ => Ok(()),
    }
}

/// Call it after the user has cleared recent items or searches: removes them from every other
/// file too.
pub fn erase(data: &Connection, file: &Path) -> Done<()> {
    empty_log(data, file)?;
    forget_remains(file, Duration::ZERO)?;
    remove(&file.with_extension("saved.part"))?;
    // Left from a repair that failed.
    let saved = beside(file, "saved");
    if size(&saved)? > 0 {
        let _lock = lock(file, SHORT_PATIENCE)?;
        let sources = open_all(&[&saved])?;
        if !gather(sources, &saved, false, &|| Ok(()))?.any {
            remove(&saved)?;
        }
    }
    Ok(())
}

/// For the background: removes what is no longer needed, and what expired after `days`.
pub fn tidy(data: &Connection, file: &Path, days: Option<u32>) -> Done<()> {
    empty_log(data, file)?;
    let keep = days.map_or(KEEP, |days| KEEP.min(DAY.saturating_mul(days)));
    forget_remains(file, keep)
}

/// What a repair has replaced: a database and its log, both named after the time.
struct Remains {
    time: u64,
    kind: Kind,
    /// Its name, even when only the log is there.
    database: PathBuf,
    files: Vec<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// May be the only copy of something that the user has typed in.
    Damaged,
    /// The same, without recent items and searches.
    Stripped,
    /// Everything that the user has typed in is in the database.
    Saved,
}

impl Kind {
    const ALL: [(Self, &str); 3] = [
        (Self::Damaged, ""),
        (Self::Stripped, "-stripped"),
        (Self::Saved, "-saved"),
    ];
}

impl Remains {
    fn name(file: &Path, kind: Kind) -> PathBuf {
        Self::name_at(file, millis(SystemTime::now()) as u64, kind)
    }

    fn name_at(file: &Path, time: u64, kind: Kind) -> PathBuf {
        let end = Kind::ALL.iter().find(|(this, _)| *this == kind);
        let end = end.map_or("", |(_, end)| end);
        beside(file, &format!("damaged-{time}{end}"))
    }

    fn remove(&self) -> Done<()> {
        self.files.iter().try_for_each(|file| remove(file))
    }
}

/// The oldest first.
fn remains(file: &Path) -> Done<Vec<Remains>> {
    let (Some(folder), Some(name)) = (file.parent(), file.file_stem()) else {
        return Ok(vec![]);
    };
    let start = format!("{}.damaged-", name.to_string_lossy());
    let mut found: BTreeMap<(u64, Kind), Vec<PathBuf>> = BTreeMap::new();
    for item in std::fs::read_dir(folder).map_err(failed(folder))? {
        let path = item.map_err(failed(folder))?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let Some((stem, _)) = name
            .strip_prefix(&start)
            .and_then(|name| name.split_once(".db"))
        else {
            continue;
        };
        for (kind, end) in Kind::ALL {
            if let Some(time) = stem.strip_suffix(end).and_then(|time| time.parse().ok()) {
                found.entry((time, kind)).or_default().push(path.clone());
            }
        }
    }
    let remains = found.into_iter().map(|((time, kind), files)| Remains {
        time,
        kind,
        database: Remains::name_at(file, time, kind),
        files,
    });
    Ok(remains.collect())
}

/// Removes what is no longer needed of what repairs have replaced. Nothing that shows what the
/// user did stays for longer than `keep`; what else may be in there does.
fn forget_remains(file: &Path, keep: Duration) -> Done<()> {
    let mut all = remains(file)?;
    all.sort_by_key(|remains| (remains.kind == Kind::Saved, Reverse(remains.time)));
    for (i, remains) in all.iter().enumerate() {
        let age = age(SystemTime::UNIX_EPOCH + Duration::from_millis(remains.time));
        let done = age >= KEEP || (age >= keep && remains.kind == Kind::Saved);
        if i >= KEEP_DAMAGED || done {
            remains.remove()?;
        } else if age >= keep && remains.kind == Kind::Damaged {
            let _lock = lock(file, SHORT_PATIENCE)?;
            // When it can't be told what is what in it, it goes as a whole. The user wants the
            // traces to disappear, and has everything that can be read.
            match strip(&remains.database) {
                Err(failure) if failure.is_damage() => remains.remove()?,
                Err(failure) => return Err(failure),
                Ok(()) => {
                    let stripped = Remains::name_at(file, remains.time, Kind::Stripped);
                    rename(&remains.database, &stripped)?;
                }
            }
        }
    }
    Ok(())
}

/// Overwrites all pages of a damaged database, except those that are known to belong to what
/// the user has typed in.
fn strip(database: &Path) -> Done<()> {
    if size(database)? == 0 {
        return Err(corrupt());
    }
    let data = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    // The log is a second copy of some pages, and may be the only good one.
    data.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    let page: u32 = data.query_row("PRAGMA page_size", [], |row| row.get(0))?;
    let private = PRIVATE.map(|name| format!("'{name}'")).join(", ");
    let known: HashSet<i64> = data
        .prepare(&format!(
            "WITH private (name) AS (SELECT name FROM sqlite_schema WHERE tbl_name IN ({private}))
             SELECT pageno FROM dbstat WHERE name NOT IN private
             EXCEPT SELECT pageno FROM dbstat WHERE name IN private"
        ))?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    data.close().map_err(|(_, error)| error)?;
    for end in ["-wal", "-shm"] {
        remove(&with(database, end))?;
    }
    let overwrite = || {
        let mut file = OpenOptions::new().read(true).write(true).open(database)?;
        let mut content = vec![];
        file.read_to_end(&mut content)?;
        for (i, page) in content.chunks_mut(page as usize).enumerate() {
            if !known.contains(&(i as i64 + 1)) {
                page.fill(0);
            }
        }
        file.rewind()?;
        file.write_all(&content)?;
        file.sync_all()
    };
    overwrite().map_err(failed(database))
}

/// Whether it is certain that nothing has been stored yet.
pub fn is_new(file: &Path) -> bool {
    let is_missing = |file: &Path| matches!(file.try_exists(), Ok(false));
    is_missing(file) && copies(file).iter().all(|copy| is_missing(copy))
}

/// Lets tests interrupt what this thread does.
#[cfg(test)]
pub mod trouble {
    use std::cell::Cell;
    use std::io::{Error, ErrorKind, Result};

    thread_local! {
        /// Changes of files that still succeed, and whether all later ones fail or only one.
        pub static STEPS: Cell<Option<(u32, bool)>> = const { Cell::new(None) };
        /// Pages that a new database can have.
        pub static PAGES: Cell<Option<u32>> = const { Cell::new(None) };
    }

    pub fn step() -> Result<()> {
        match STEPS.get() {
            Some((0, forever)) => {
                STEPS.set(forever.then_some((0, true)));
                Err(Error::from(ErrorKind::ResourceBusy))
            }
            Some((left, forever)) => {
                STEPS.set(Some((left - 1, forever)));
                Ok(())
            }
            None => Ok(()),
        }
    }

    pub fn limit(new: &rusqlite::Connection) -> rusqlite::Result<()> {
        PAGES.get().map_or(Ok(()), |pages| {
            new.query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
        })
    }
}
