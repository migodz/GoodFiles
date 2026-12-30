//! The database file: opening, tables, and how paths and effects are written.

use crate::disk::FileId;
use crate::effects::{Effect, Stamp};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use rusqlite::{Connection, ErrorCode as Sqlite, Row, TransactionBehavior};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Raise together with a new step in [`migrate`].
const VERSION: i64 = 1;

/// How long to wait for another process that writes.
const PATIENCE: Duration = Duration::from_secs(5);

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
    at_ms INTEGER NOT NULL,
    summary TEXT NOT NULL,
    automated INTEGER NOT NULL,
    prefix TEXT NOT NULL,
    -- The running copy of the application that works on it; see `Journal::recover`.
    owner TEXT,
    state INTEGER NOT NULL DEFAULT 0,
    items INTEGER NOT NULL DEFAULT 0,
    -- For entries: whether it is undone, was passed over, and its latest finished operation.
    undone INTEGER NOT NULL DEFAULT 0,
    passed INTEGER NOT NULL DEFAULT 0,
    latest INTEGER NOT NULL DEFAULT 0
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
    -- Only until it is settled: the temporary name, whether it held a complete copy, and the
    -- identity of the item that gets a new name.
    through BLOB,
    complete INTEGER NOT NULL DEFAULT 0,
    volume INTEGER,
    file BLOB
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
";

/// Opens the file or creates it. A damaged one is set aside with the extension `damaged`; one
/// that a newer version of the application wrote is refused and stays as it is.
pub fn open(file: &Path) -> Result<Connection> {
    match connect(file) {
        Err(error) if error.code == ErrorCode::Corrupt => {
            // On Windows this fails while another process has the file open.
            std::fs::rename(file, file.with_extension("damaged"))
                .map_err(|e| crate::paths::failed(&e, file))?;
            for part in ["-wal", "-shm"] {
                let mut name = file.as_os_str().to_owned();
                name.push(part);
                let _ = std::fs::remove_file(name);
            }
            connect(file)
        }
        result => result,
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
        };
        let (a, b, digest) = match effect {
            Effect::Created { stamp, .. } | Effect::Moved { stamp, .. } => {
                let (items, bytes, digest) = self::stamp(*stamp);
                (items, bytes, Some(digest))
            }
            Effect::Recycled { .. } => (0, 0, None),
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
        _ => return Err(rusqlite::Error::IntegralValueOutOfRange(at, kind)),
    })
}

/// Reads the columns `volume` and `file`, which begin at column `at`.
pub fn file_id(row: &Row<'_>, at: usize) -> rusqlite::Result<Option<FileId>> {
    let volume: Option<i64> = row.get(at)?;
    let file: Option<[u8; 16]> = row.get(at + 1)?;
    Ok(volume.zip(file).map(|(volume, file)| FileId {
        volume: volume.cast_unsigned(),
        file: u128::from_le_bytes(file),
    }))
}
