//! The database file: opening, tables, and how paths and effects are written.

use super::Known;
use crate::disk::FileId;
use crate::effects::{Effect, Stamp};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use rusqlite::{Connection, ErrorCode as Sqlite, OpenFlags, Row, TransactionBehavior};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Raise together with a new step in [`migrate`].
const VERSION: i64 = 1;

/// How long to wait for another process that writes.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long to wait when the file is opened. Several processes can create it at the same moment,
/// while the computer starts and the drive is slow, and without it no operation is possible.
const PATIENCE_AT_FIRST: Duration = Duration::from_secs(30);

/// An entry is an operation with step 0. Undoing and redoing it are operations of their own
/// that name it in `entry`; an entry names itself.
///
/// `reversed` marks effects that a later operation of the same entry took back. What undoing an
/// entry has to do is therefore everything of its steps 0 and 2 that is not reversed, and what
/// redoing it has to do is the same of step 1. This also holds after an undo that broke off.
const TABLES: &str = "
CREATE TABLE operations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    entry INTEGER REFERENCES operations(id) ON DELETE CASCADE,
    step INTEGER NOT NULL,
    -- When it ended; until then, when it began.
    at_ms INTEGER NOT NULL,
    summary TEXT NOT NULL,
    automated INTEGER NOT NULL,
    prefix TEXT NOT NULL,
    -- The running copy of the application that works on it; see `Journal::recover`.
    owner TEXT,
    state INTEGER NOT NULL DEFAULT 0,
    -- For entries: how the latest attempt ended, and what all attempts have finished.
    outcome INTEGER NOT NULL DEFAULT 0,
    items INTEGER NOT NULL DEFAULT 0,
    bytes INTEGER NOT NULL DEFAULT 0,
    skipped INTEGER NOT NULL DEFAULT 0,
    verified INTEGER NOT NULL DEFAULT 0,
    -- For entries: whether they belong to the transfers, were removed from these, and ended
    -- without a change. Those are only kept for the transfers.
    transfer INTEGER NOT NULL DEFAULT 0,
    hidden INTEGER NOT NULL DEFAULT 0,
    empty INTEGER NOT NULL DEFAULT 0,
    -- For entries: whether it is undone, was passed over, and its latest finished operation.
    undone INTEGER NOT NULL DEFAULT 0,
    passed INTEGER NOT NULL DEFAULT 0,
    latest INTEGER NOT NULL DEFAULT 0,
    -- For entries: whether something new is where no recycle bin could take it.
    binless INTEGER NOT NULL DEFAULT 0,
    -- Whether it took something back that has no effect of its own.
    changed INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX operations_entry ON operations(entry);
CREATE INDEX operations_running ON operations(state) WHERE state = 0;
CREATE TABLE effects (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    operation INTEGER NOT NULL REFERENCES operations(id) ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    path BLOB NOT NULL,
    -- The other path of a move, the original of a copy, or the place in the recycle bin.
    other BLOB,
    -- Stamp, or attributes before and after.
    a INTEGER NOT NULL,
    b INTEGER NOT NULL,
    digest BLOB,
    settled INTEGER NOT NULL DEFAULT 0,
    reversed INTEGER NOT NULL DEFAULT 0,
    -- Only until it is settled: the temporary name, whether it held a complete copy, whether
    -- the name of a new item was taken, and how to recognise the item that gets another name,
    -- see `Known`. The drive of a new item stays, see `Journal::recover`.
    through BLOB,
    complete INTEGER NOT NULL DEFAULT 0,
    taken INTEGER NOT NULL DEFAULT 0,
    volume INTEGER,
    file BLOB,
    folder INTEGER,
    size INTEGER,
    date INTEGER
) STRICT;
CREATE INDEX effects_operation ON effects(operation);
CREATE INDEX effects_path ON effects(path);
CREATE INDEX effects_moved ON effects(other) WHERE kind = 1;
CREATE TABLE staging (
    operation INTEGER NOT NULL REFERENCES operations(id) ON DELETE CASCADE,
    folder BLOB NOT NULL,
    volume INTEGER,
    PRIMARY KEY (operation, folder)
) STRICT, WITHOUT ROWID;
-- Places in the recycle bin whose items are kept beside it, see `room`.
CREATE TABLE aside (
    operation INTEGER NOT NULL REFERENCES operations(id) ON DELETE CASCADE,
    place BLOB NOT NULL,
    volume INTEGER,
    -- What Windows notes beside the item.
    record BLOB,
    PRIMARY KEY (operation, place)
) STRICT, WITHOUT ROWID;
";

/// Files that belong to the database file, with the latest changes.
const PARTS: [&str; 2] = ["-wal", "-shm"];

/// Opens the file or creates it. A damaged one is set aside with the extension `damaged`; one
/// that a newer version of the application wrote is refused and stays as it is.
pub fn open(file: &Path) -> Result<Connection> {
    match connect_patiently(file) {
        Err(error) if error.code == ErrorCode::Corrupt => {
            set_aside(file)?;
            connect_patiently(file)
        }
        result => result,
    }
}

/// Like [`open`], without waiting for the drive. A new file is a copy of an empty one.
#[cfg(test)]
pub fn open_quick(file: &Path) -> Result<Connection> {
    static EMPTY: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let empty = || {
        let name = format!("gf-ops-empty-{}.db", std::process::id());
        let file = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&file);
        drop(open(&file).unwrap());
        let empty = std::fs::read(&file).unwrap();
        std::fs::remove_file(file).unwrap();
        empty
    };
    if !file.exists() {
        std::fs::write(file, EMPTY.get_or_init(empty)).unwrap();
    }
    let db = open(file)?;
    db.pragma_update(None, "synchronous", "OFF")
        .map_err(|error| database(&error))?;
    Ok(db)
}

/// Processes that create the file at the same moment are refused at once, whatever the timeout
/// of the connection.
fn connect_patiently(file: &Path) -> Result<Connection> {
    let start = Instant::now();
    loop {
        match connect(file) {
            Err(error) if error.code == ErrorCode::InUse && start.elapsed() < PATIENCE_AT_FIRST => {
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

/// Renames the file and what belongs to it, to a name that no earlier one has.
pub fn set_aside(file: &Path) -> Result<()> {
    let with = |file: &Path, part: &str| {
        let mut name = file.as_os_str().to_owned();
        name.push(part);
        PathBuf::from(name)
    };
    let aside = std::iter::once("damaged".to_owned())
        .chain((2..).map(|number| format!("{number}.damaged")))
        .map(|extension| file.with_extension(extension))
        .find(|aside| {
            let mut all = [""].iter().chain(&PARTS).map(|part| with(aside, part));
            !all.any(|path| path.exists())
        })
        .ok_or(ErrorCode::Internal)?;
    // On Windows this fails while another process has the file open.
    std::fs::rename(file, &aside).map_err(|e| crate::paths::failed(&e, file))?;
    for part in PARTS {
        let from = with(file, part);
        if from.exists() && std::fs::rename(&from, with(&aside, part)).is_err() {
            // It would be taken for a part of the new file.
            let _ = std::fs::remove_file(from);
        }
    }
    Ok(())
}

/// Deletes the damaged files that were set aside.
pub fn forget_damaged(file: &Path) {
    let (Some(folder), Some(stem)) = (file.parent(), file.file_stem()) else {
        return;
    };
    let stem = stem.to_string_lossy();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let ours = name.strip_prefix(&*stem).is_some_and(|rest| {
            let rest = PARTS
                .iter()
                .find_map(|part| rest.strip_suffix(part))
                .unwrap_or(rest);
            let number = rest
                .strip_prefix('.')
                .and_then(|rest| rest.strip_suffix("damaged"));
            number.is_some_and(|number| {
                number.is_empty()
                    || number
                        .strip_suffix('.')
                        .is_some_and(|number| number.parse::<u64>().is_ok())
            })
        });
        if ours {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn connect(file: &Path) -> Result<Connection> {
    let fail = |error| database(&error);
    let mut db = Connection::open(file).map_err(fail)?;
    db.busy_timeout(PATIENCE).map_err(fail)?;
    if version(&db).map_err(fail)? > VERSION {
        return Err(ErrorCode::Unsupported.into());
    }
    let check: String = db
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .map_err(fail)?;
    if check != "ok" {
        return Err(ErrorCode::Corrupt.into());
    }
    db.pragma_update(None, "journal_mode", "WAL")
        .and_then(|()| db.pragma_update(None, "synchronous", "FULL"))
        .and_then(|()| db.pragma_update(None, "foreign_keys", true))
        .and_then(|()| migrate(&mut db))
        .map_err(fail)?;
    Ok(db)
}

/// Another connection to a file that [`open`] has opened, which reads while that one writes.
pub fn open_reader(file: &Path) -> Result<Connection> {
    let fail = |error| database(&error);
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(file, flags).map_err(fail)?;
    db.busy_timeout(PATIENCE).map_err(fail)?;
    db.pragma_update(None, "query_only", true).map_err(fail)?;
    Ok(db)
}

fn version(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("PRAGMA user_version", [], |row| row.get(0))
}

fn migrate(db: &mut Connection) -> rusqlite::Result<()> {
    if version(db)? == VERSION {
        return Ok(());
    }
    let change = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Another process may have done it in the meantime.
    if version(&change)? < 1 {
        change.execute_batch(TABLES)?;
    }
    change.pragma_update(None, "user_version", VERSION)?;
    change.commit()
}

pub fn database(error: &rusqlite::Error) -> ErrorInfo {
    let code = match error.sqlite_error_code() {
        Some(Sqlite::DatabaseBusy | Sqlite::DatabaseLocked) => ErrorCode::InUse,
        Some(Sqlite::DatabaseCorrupt | Sqlite::NotADatabase) => ErrorCode::Corrupt,
        Some(Sqlite::DiskFull) => ErrorCode::DiskFull,
        Some(Sqlite::ReadOnly) => ErrorCode::ReadOnly,
        Some(Sqlite::PermissionDenied | Sqlite::CannotOpen) => ErrorCode::AccessDenied,
        _ if *error == rusqlite::Error::QueryReturnedNoRows => ErrorCode::NotFound,
        _ => ErrorCode::Internal,
    };
    code.into()
}

/// The exact units of a path, also when they are not valid Unicode.
#[cfg(windows)]
pub fn to_blob(path: &Path) -> Vec<u8> {
    std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str())
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
pub fn from_blob(blob: &[u8]) -> PathBuf {
    let (units, _) = blob.as_chunks::<2>();
    let units: Vec<u16> = units.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
    <OsString as std::os::windows::ffi::OsStringExt>::from_wide(&units).into()
}

#[cfg(not(windows))]
pub fn to_blob(path: &Path) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec()
}

#[cfg(not(windows))]
pub fn from_blob(blob: &[u8]) -> PathBuf {
    <OsString as std::os::unix::ffi::OsStringExt>::from_vec(blob.to_vec()).into()
}

/// Columns of an effect as they are stored.
pub struct Stored {
    pub kind: i64,
    pub path: Vec<u8>,
    pub other: Option<Vec<u8>>,
    pub a: i64,
    pub b: i64,
    pub digest: Option<[u8; 16]>,
}

pub const CREATED: i64 = 0;
pub const MOVED: i64 = 1;
pub const RECYCLED: i64 = 2;
pub const ATTRIBUTES: i64 = 3;
pub const FOLDER_REMOVED: i64 = 4;
pub const REPLACED: i64 = 5;

/// In the order in which [`effect`] reads them.
pub const COLUMNS: &str = "e.kind, e.path, e.other, e.a, e.b, e.digest";

impl Stored {
    pub fn new(effect: &Effect) -> Self {
        let (kind, path, other) = match effect {
            Effect::Created { path, source, .. } => (CREATED, path, source.as_ref()),
            Effect::Moved { from, to, .. } => (MOVED, from, Some(to)),
            Effect::Recycled { path, bin } => (RECYCLED, path, Some(bin)),
            Effect::Attributes { path, .. } => (ATTRIBUTES, path, None),
            Effect::FolderRemoved { path, .. } => (FOLDER_REMOVED, path, None),
            Effect::Replaced { path } => (REPLACED, path, None),
        };
        let (a, b, digest) = match effect {
            Effect::Created { stamp, .. } | Effect::Moved { stamp, .. } => {
                let (items, bytes, digest) = self::stamp(*stamp);
                (items, bytes, Some(digest))
            }
            Effect::Recycled { .. } | Effect::Replaced { .. } => (0, 0, None),
            Effect::Attributes { before, after, .. } => ((*before).into(), (*after).into(), None),
            Effect::FolderRemoved { attributes, .. } => ((*attributes).into(), 0, None),
        };
        Self {
            kind,
            path: to_blob(path),
            other: other.map(|other| to_blob(other)),
            a,
            b,
            digest,
        }
    }
}

/// The columns `a`, `b` and `digest`.
pub fn stamp(stamp: Stamp) -> (i64, i64, [u8; 16]) {
    let (items, bytes) = (stamp.items.cast_signed(), stamp.bytes.cast_signed());
    (items, bytes, stamp.digest.to_le_bytes())
}

/// Reads [`COLUMNS`], which begin at column `at`.
pub fn effect(row: &Row<'_>, at: usize) -> rusqlite::Result<Effect> {
    let path = |column: usize| -> rusqlite::Result<PathBuf> {
        let blob = row.get_ref(at + column)?.as_blob_or_null()?;
        Ok(from_blob(blob.unwrap_or_default()))
    };
    let (a, b): (i64, i64) = (row.get(at + 3)?, row.get(at + 4)?);
    let stamp = || -> rusqlite::Result<Stamp> {
        let digest: Option<[u8; 16]> = row.get(at + 5)?;
        Ok(Stamp {
            items: a.cast_unsigned(),
            bytes: b.cast_unsigned(),
            digest: u128::from_le_bytes(digest.unwrap_or_default()),
        })
    };
    let kind: i64 = row.get(at)?;
    Ok(match kind {
        CREATED => Effect::Created {
            path: path(1)?,
            source: Some(path(2)?).filter(|path| !path.as_os_str().is_empty()),
            stamp: stamp()?,
        },
        MOVED => Effect::Moved {
            from: path(1)?,
            to: path(2)?,
            stamp: stamp()?,
        },
        RECYCLED => Effect::Recycled {
            path: path(1)?,
            bin: path(2)?,
        },
        ATTRIBUTES => Effect::Attributes {
            path: path(1)?,
            before: u32::try_from(a).unwrap_or_default(),
            after: u32::try_from(b).unwrap_or_default(),
        },
        FOLDER_REMOVED => Effect::FolderRemoved {
            path: path(1)?,
            attributes: u32::try_from(a).unwrap_or_default(),
        },
        REPLACED => Effect::Replaced { path: path(1)? },
        _ => return Err(rusqlite::Error::IntegralValueOutOfRange(at, kind)),
    })
}

/// The columns that [`known`] reads.
pub const KNOWN: &str = "e.volume, e.file, e.folder, e.size, e.date";

/// Reads [`KNOWN`], which begin at column `at`.
pub fn known(row: &Row<'_>, at: usize) -> rusqlite::Result<Option<Known>> {
    let volume: Option<i64> = row.get(at)?;
    let file: Option<[u8; 16]> = row.get(at + 1)?;
    let Some(folder) = row.get(at + 2)? else {
        return Ok(None);
    };
    let size: i64 = row.get(at + 3)?;
    Ok(Some(Known {
        id: volume.zip(file).map(|(volume, file)| FileId {
            volume: volume.cast_unsigned(),
            file: u128::from_le_bytes(file),
        }),
        folder,
        size: size.cast_unsigned(),
        date: row.get(at + 4)?,
    }))
}
