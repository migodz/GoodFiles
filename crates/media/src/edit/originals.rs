//! Keeps the originals of edited pictures, and knows which files were made of them.
//!
//! The folder holds every original as it was, byte for byte, and a database that says which
//! contents are which edit of which original. Nothing here removes an original: there is no
//! function for it. An exchange that has begun is noted as well, so that a crash leaves
//! nothing behind that the next start does not put in order.

use super::disk::{
    Beside, Contents, Identity, Step, Target, behind_links, failed, identity, put_back,
    random_name, reach, rename_durably,
};
use crate::pictures::Version;
use gf_contracts::media::{EditedImage, ImageEdit};
use gf_contracts::ops::ItemsChanged;
use gf_contracts::{ErrorCode, ErrorInfo, path_from_text, path_text};
use gf_runtime::CancelToken;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A higher number means that a newer version of the application made the tables.
const TABLES: i32 = 1;
const DATABASE: &str = "originals.db";
const BACKUP: &str = "originals.backup.db";
/// Begins the name of an original that is not complete yet.
const PART: &str = "part-";
/// Of one file. More than anybody makes; ends a chain that a damaged database closes to a ring.
const MOST_ORIGINALS: usize = 1000;
/// Another program that looks for viruses or makes backups may hold the database so long.
const BUSY: Duration = Duration::from_secs(2);
const REMEMBERED: usize = 256;

const CREATE: &str = "
    CREATE TABLE originals (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE,
        length INTEGER NOT NULL,
        hash BLOB NOT NULL,
        modified INTEGER NOT NULL,
        width INTEGER NOT NULL,
        height INTEGER NOT NULL,
        created INTEGER NOT NULL,
        previous INTEGER REFERENCES originals (id)
    );
    CREATE INDEX originals_by_length ON originals (length);
    -- Contents that belong to an original. Without an edit, another program made them of it.
    -- `place` is the file that has them, or had them before another program changed it.
    CREATE TABLE files (
        id INTEGER PRIMARY KEY,
        length INTEGER NOT NULL,
        hash BLOB NOT NULL,
        original INTEGER NOT NULL REFERENCES originals (id),
        edit TEXT,
        place TEXT,
        volume BLOB,
        number BLOB
    );
    CREATE INDEX files_by_length ON files (length);
    CREATE INDEX files_by_place ON files (place);
    -- Exchanges and copies that have begun.
    CREATE TABLE pending (
        id INTEGER PRIMARY KEY,
        path TEXT NOT NULL,
        temporary TEXT NOT NULL,
        backup TEXT NOT NULL,
        length INTEGER,
        hash BLOB
    );
    PRAGMA user_version = 1;";

/// An original, and how a file came from it.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub id: i64,
    pub file: PathBuf,
    pub contents: Contents,
    /// When the file was changed last before it was edited.
    pub modified: i64,
    /// As it is shown.
    pub width: u32,
    pub height: u32,
    /// The one before, which another program has changed to this one.
    pub previous: Option<i64>,
    /// See `EditedImage::edit`.
    pub edit: Option<ImageEdit>,
}

impl Kept {
    pub fn described(&self) -> EditedImage {
        EditedImage {
            edit: self.edit.clone(),
            width: self.width,
            height: self.height,
        }
    }
}

/// A copy of a file that is about to be edited, complete and on the disk but not noted yet.
/// Removed when it is not used.
pub struct Part {
    pub path: PathBuf,
    pub contents: Contents,
    pub modified: i64,
    pub width: u32,
    pub height: u32,
    pub previous: Option<i64>,
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub enum Source {
    Kept(i64),
    New(Part),
}

/// What an exchange is about to do.
pub struct Plan<'a> {
    pub path: &'a Path,
    pub beside: &'a Beside,
    pub after: Contents,
    /// `None` when the contents are known already or belong to nothing.
    pub made: Option<(Source, &'a ImageEdit)>,
}

/// An exchange that is noted.
pub struct Begun {
    pending: i64,
    file: Option<i64>,
    /// The original, if it is a new one.
    pub original: Option<PathBuf>,
}

pub struct Originals {
    folder: PathBuf,
    state: Mutex<State>,
    /// Raised by every change, so that what was looked up before is looked up again.
    changes: AtomicU64,
    remembered: Mutex<Vec<Remembered>>,
}

struct Remembered {
    path: PathBuf,
    version: Version,
    changes: u64,
    kept: Option<Kept>,
}

#[derive(Default)]
struct State {
    database: Option<Connection>,
    /// Since the last backup.
    changed: bool,
    /// Held as long as the application runs, so that another one that starts leaves the files
    /// of this one alone.
    session: Option<File>,
    begun: bool,
}

/// By which a file is found again. Windows takes names in capital and small letters for the
/// same.
pub fn place_of(path: &Path) -> String {
    let path = path_text(path);
    if !cfg!(windows) {
        return path;
    }
    // The target of a link comes in the long form.
    let path = match path.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned(),
    };
    path.to_lowercase()
}

fn error_of(error: &rusqlite::Error) -> ErrorInfo {
    use rusqlite::ErrorCode as Code;
    let code = match error.sqlite_error_code() {
        Some(Code::DatabaseBusy | Code::DatabaseLocked) => ErrorCode::InUse,
        Some(Code::DiskFull) => ErrorCode::DiskFull,
        Some(Code::ReadOnly | Code::CannotOpen | Code::PermissionDenied) => ErrorCode::AccessDenied,
        _ => ErrorCode::Internal,
    };
    code.into()
}

fn is_damage(error: &rusqlite::Error) -> bool {
    use rusqlite::ErrorCode as Code;
    let code = error.sqlite_error_code();
    matches!(code, Some(Code::DatabaseCorrupt | Code::NotADatabase))
}

impl Originals {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            state: Mutex::default(),
            changes: AtomicU64::new(0),
            remembered: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether any picture was ever edited.
    pub fn exist(&self) -> bool {
        self.folder.join(DATABASE).exists() || self.folder.join(BACKUP).exists()
    }

    /// Copies of what was replaced, for undoing until the application ends.
    fn undo_folder(&self) -> PathBuf {
        self.folder.join("undo")
    }

    fn with<T>(
        &self,
        work: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> Result<T, ErrorInfo> {
        let mut state = self.lock();
        self.begin_session(&mut state)?;
        if state.database.is_none() {
            state.database = Some(open(&self.folder)?);
        }
        let Some(database) = &mut state.database else {
            return Err(ErrorCode::Internal.into());
        };
        let result = work(database);
        if result.as_ref().is_err_and(is_damage) {
            // Opening it again repairs it.
            state.database = None;
        }
        result.map_err(|error| error_of(&error))
    }

    /// Creates the folders, and removes what an earlier run has left in them.
    fn begin_session(&self, state: &mut State) -> Result<(), ErrorInfo> {
        if state.begun {
            return Ok(());
        }
        let create = || {
            std::fs::create_dir_all(self.undo_folder())?;
            File::create(self.folder.join("in-use"))
        };
        let session = create().map_err(|error| failed(&error))?;
        if session.try_lock().is_ok() {
            state.session = Some(session);
            for file in names_in(&self.undo_folder()) {
                let _ = std::fs::remove_file(file);
            }
            for file in names_in(&self.folder) {
                let name = file.file_name().and_then(|name| name.to_str());
                if name.is_some_and(|name| name.starts_with(PART)) {
                    let _ = std::fs::remove_file(file);
                }
            }
        }
        state.begun = true;
        Ok(())
    }

    fn change<T>(
        &self,
        work: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, ErrorInfo> {
        let result = self.with(|database| {
            let work_on = database.transaction()?;
            let result = work(&work_on)?;
            work_on.commit()?;
            Ok(result)
        });
        self.changes.fetch_add(1, Ordering::Relaxed);
        self.lock().changed = true;
        result
    }

    /// Whether looking for the contents of this file may find something: reading them all
    /// takes time.
    pub fn may_know(&self, path: &Path, length: u64) -> Result<bool, ErrorInfo> {
        if !self.exist() {
            return Ok(false);
        }
        self.with(|database| {
            let mut find = database.prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM files WHERE length = ?1)
                     OR EXISTS (SELECT 1 FROM files WHERE place = ?2)",
            )?;
            find.query_row(params![length.cast_signed(), place_of(path)], |row| {
                row.get(0)
            })
        })
    }

    /// The latest original of a file with these contents. One that is lost does not count.
    pub fn find(
        &self,
        path: &Path,
        identity: Option<Identity>,
        contents: &Contents,
    ) -> Result<Option<Kept>, ErrorInfo> {
        if !self.exist() {
            return Ok(None);
        }
        let place = place_of(path);
        let all = self.with(|database| {
            let mut find = database.prepare_cached(&format!(
                "SELECT {COLUMNS}, files.edit FROM files JOIN originals ON originals.id = original
                 WHERE files.length = ?1 AND files.hash = ?2
                 ORDER BY place IS ?3 DESC, files.id DESC",
            ))?;
            let by_contents = params![contents.length.cast_signed(), contents.hash, place];
            let found = find.query_map(by_contents, |row| self.kept(row))?;
            let mut all = found.collect::<rusqlite::Result<Vec<_>>>()?;
            if let Some((volume, number)) = identity {
                let mut find = database.prepare_cached(&format!(
                    "SELECT {COLUMNS}, NULL FROM files JOIN originals ON originals.id = original
                     WHERE place = ?1 AND volume = ?2 AND number = ?3 ORDER BY files.id DESC",
                ))?;
                let by_place = params![place, volume.to_le_bytes(), number.to_le_bytes()];
                for kept in find.query_map(by_place, |row| self.kept(row))? {
                    all.push(kept?);
                }
            }
            Ok(all)
        })?;
        Ok(all.into_iter().flatten().find(is_there))
    }

    /// `None` for an edit that this version cannot read.
    fn kept(&self, row: &Row) -> rusqlite::Result<Option<Kept>> {
        let edit: Option<String> = row.get(8)?;
        let edit = match edit.map(|edit| serde_json::from_str(&edit)) {
            Some(Err(_)) => return Ok(None),
            Some(Ok(edit)) => Some(edit),
            None => None,
        };
        let name: String = row.get(1)?;
        Ok(Some(Kept {
            id: row.get(0)?,
            file: self.folder.join(name),
            contents: Contents {
                length: row.get::<_, i64>(2)?.cast_unsigned(),
                hash: row.get(3)?,
            },
            modified: row.get(4)?,
            width: row.get(5)?,
            height: row.get(6)?,
            previous: row.get(7)?,
            edit,
        }))
    }

    /// This original and those before it. Lost ones are left out.
    pub fn chain(&self, latest: Kept) -> Result<Vec<Kept>, ErrorInfo> {
        let mut next = latest.previous;
        let mut all = vec![latest];
        while let Some(id) = next
            && all.len() < MOST_ORIGINALS
        {
            let kept = self.with(|database| {
                let question = format!("SELECT {COLUMNS}, NULL FROM originals WHERE id = ?1");
                let found = database.query_row(&question, [id], |row| self.kept(row));
                found.optional()
            })?;
            next = kept.iter().flatten().find_map(|kept| kept.previous);
            all.extend(kept.flatten());
        }
        all.retain(is_there);
        Ok(all)
    }

    /// The same for the preview, which asks again and again. Reads the contents only when
    /// they may be known.
    pub fn of_file(&self, path: &Path, cancel: &CancelToken) -> Result<Option<Kept>, ErrorInfo> {
        if !self.exist() {
            return Ok(None);
        }
        let look = || {
            let path = behind_links(path)?;
            Ok((Version::of(&std::fs::metadata(&path)?), path))
        };
        let (version, path) = look().map_err(|error| failed(&error))?;
        let path = path.as_path();
        let changes = self.changes.load(Ordering::Relaxed);
        {
            let mut remembered = self.remembered();
            remembered.retain(|one| one.changes == changes);
            let known = |one: &&Remembered| one.path == path && one.version == version;
            if let Some(known) = remembered.iter().find(known) {
                return Ok(known.kept.clone());
            }
        }
        let kept = match self.may_know(path, version.size)? {
            false => None,
            true => {
                let mut file = Target::for_preview(path)?;
                let contents = file.contents(cancel)?;
                file.check_unchanged()?;
                self.find(&file.path, file.identity, &contents)?
            }
        };
        let mut remembered = self.remembered();
        if remembered.len() >= REMEMBERED {
            remembered.remove(0);
        }
        remembered.push(Remembered {
            path: path.to_owned(),
            version,
            changes,
            kept: kept.clone(),
        });
        Ok(kept)
    }

    fn remembered(&self) -> MutexGuard<'_, Vec<Remembered>> {
        self.remembered.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where a file is copied to before it is edited. It keeps its extension, by which some
    /// decoders are chosen.
    pub fn new_part(&self, path: &Path) -> Result<PathBuf, ErrorInfo> {
        self.new_file(&self.folder, PART, path)
    }

    /// Where the contents go that a file has before it is replaced, until the application ends.
    pub fn new_undo_file(&self, path: &Path) -> Result<PathBuf, ErrorInfo> {
        self.new_file(&self.undo_folder(), "", path)
    }

    fn new_file(&self, folder: &Path, begin: &str, path: &Path) -> Result<PathBuf, ErrorInfo> {
        self.begin_session(&mut self.lock())?;
        let extension = path.extension().and_then(|text| text.to_str());
        let extension = extension.filter(|text| {
            text.len() <= 8 && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
        });
        let name = random_name().ok_or(ErrorCode::Internal)?;
        let name = format!("{begin}{name}.{}", extension.unwrap_or("bin"));
        Ok(folder.join(name))
    }

    /// The same contents, if they are kept already: after undoing an edit and making another.
    pub fn same_as(&self, part: &Part, cancel: &CancelToken) -> Result<Option<Kept>, ErrorInfo> {
        let all = self.with(|database| {
            let mut find = database.prepare_cached(&format!(
                "SELECT {COLUMNS}, NULL FROM originals
                 WHERE length = ?1 AND hash = ?2 AND previous IS ?3",
            ))?;
            let contents = &part.contents;
            let same = params![contents.length.cast_signed(), contents.hash, part.previous];
            let found = find.query_map(same, |row| self.kept(row))?;
            found.collect::<rusqlite::Result<Vec<_>>>()
        })?;
        for kept in all.into_iter().flatten() {
            // The new copy is thrown away for this one, so it has to be what it should be.
            let mut file = match Target::for_reading(&kept.file) {
                Ok(file) => file,
                Err(_) => continue,
            };
            match file.contents(cancel) {
                Ok(contents) if contents == part.contents => return Ok(Some(kept)),
                Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
                _ => {}
            }
        }
        Ok(None)
    }

    /// Notes an exchange before anything happens to the file. When this returns, the original
    /// and the note are on the disk.
    pub fn begin(&self, plan: Plan) -> Result<Begun, ErrorInfo> {
        let (source, edit) = match plan.made {
            Some((source, edit)) => (Some(source), Some(edit)),
            None => (None, None),
        };
        let edit = edit.map(serde_json::to_string).transpose();
        let edit = edit.map_err(|_| ErrorCode::Internal)?;
        let after = &plan.after;
        let note = |original: Option<&Part>, name: &str| {
            reach(Step::Record).map_err(|error| failed(&error))?;
            self.change(|database| {
                let original = match (&source, original) {
                    (_, Some(part)) => Some(insert_original(database, part, name)?),
                    (Some(Source::Kept(id)), _) => Some(*id),
                    _ => None,
                };
                let file = match original {
                    Some(original) => Some(insert_file(database, after, original, &edit)?),
                    None => None,
                };
                let pending = insert_pending(database, plan.path, plan.beside, Some(after))?;
                Ok((pending, file))
            })
        };
        let Some(Source::New(part)) = &source else {
            let (pending, file) = note(None, "")?;
            return Ok(Begun {
                pending,
                file,
                original: None,
            });
        };
        let name = part.path.file_name().and_then(|name| name.to_str());
        let name = name.and_then(|name| name.strip_prefix(PART));
        let name = name.ok_or(ErrorCode::Internal)?;
        let original = self.folder.join(name);
        rename_durably(&part.path, &original).map_err(|error| failed(&error))?;
        match note(Some(part), name) {
            Ok((pending, file)) => Ok(Begun {
                pending,
                file,
                original: Some(original),
            }),
            Err(error) => {
                // Nobody would ever find it. The file of the user was not touched.
                let _ = std::fs::rename(&original, &part.path);
                Err(error)
            }
        }
    }

    /// Notes a copy, of which a crash leaves at most a temporary file.
    pub fn begin_copy(&self, path: &Path, beside: &Beside) -> Result<Begun, ErrorInfo> {
        let pending = self.change(|database| insert_pending(database, path, beside, None))?;
        Ok(Begun {
            pending,
            file: None,
            original: None,
        })
    }

    pub fn end_copy(&self, begun: &Begun) {
        // When it stays, the next start finds nothing to remove.
        let _ = self.change(|database| forget(database, begun.pending));
    }

    /// Nothing has happened to the file. The original stays: trying again uses it.
    pub fn abandon(&self, begun: &Begun) {
        let _ = self.change(|database| {
            if let Some(file) = begun.file {
                database.execute("DELETE FROM files WHERE id = ?1", [file])?;
            }
            forget(database, begun.pending)
        });
    }

    /// The file has its new contents. A failure changes nothing for the user, and the next
    /// start does the same again.
    pub fn finish(&self, begun: &Begun, path: &Path, beside: &Beside, after: &Contents) {
        let identity = identity(path);
        let _ = reach(Step::Finish).is_ok()
            && self
                .change(|database| {
                    settle(database, path, identity, after)?;
                    if !beside.temporary.exists() && !beside.backup.exists() {
                        forget(database, begun.pending)?;
                    }
                    Ok(())
                })
                .is_ok();
    }

    /// Puts in order what the crash of an earlier run has left. Locations may take long to
    /// answer, and nobody waits for this.
    pub fn recover(&self) {
        if !self.exist() {
            return;
        }
        let pending = self.with(|database| {
            let mut find = database
                .prepare("SELECT id, path, temporary, backup, length, hash FROM pending")?;
            let path = |text: String| path_from_text(&text);
            let rows = find.query_map([], |row| {
                let length: Option<i64> = row.get(4)?;
                let hash: Option<[u8; 32]> = row.get(5)?;
                let beside = Beside {
                    temporary: path(row.get(2)?),
                    backup: path(row.get(3)?),
                };
                let after = length.zip(hash).map(|(length, hash)| Contents {
                    length: length.cast_unsigned(),
                    hash,
                });
                Ok((row.get(0)?, path(row.get(1)?), beside, after))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        });
        if self.lock().session.is_none() {
            // The other one may be in the middle of it.
            return;
        }
        for (id, path, beside, after) in pending.unwrap_or_default() {
            self.recover_one(id, &path, &beside, after.as_ref());
        }
    }

    fn recover_one(&self, id: i64, path: &Path, beside: &Beside, after: Option<&Contents>) {
        if !Beside::is_own(&beside.temporary) || !Beside::is_own(&beside.backup) {
            return;
        }
        let missing = |path: &Path| {
            let found = std::fs::symlink_metadata(path);
            found.is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        };
        // A drive that is not connected has no folder either. It may come back.
        if path.parent().is_none_or(|folder| !folder.is_dir()) {
            return;
        }
        if missing(path) && !missing(&beside.backup) && !put_back(path, &beside.backup) {
            return;
        }
        for file in [&beside.temporary, &beside.backup] {
            let _ = std::fs::remove_file(file);
            if !missing(file) {
                return;
            }
        }
        let has_changed = || {
            let after = after?;
            let mut file = Target::for_preview(path).ok()?;
            let changed = file.version.size == after.length
                && file.contents(&CancelToken::new()).ok()? == *after;
            changed.then_some((file.path.clone(), file.identity, after))
        };
        let changed = has_changed();
        let _ = self.change(|database| {
            if let Some((path, identity, after)) = &changed {
                settle(database, path, *identity, after)?;
            }
            forget(database, id)
        });
    }

    /// Follows what `ops` does to the files.
    #[allow(dead_code)]
    pub fn follow(&self, _changed: &ItemsChanged) {}

    /// Copies the database, so that a damaged one can be replaced. For when nothing else is
    /// to be done.
    pub fn back_up(&self) {
        if !std::mem::take(&mut self.lock().changed) {
            return;
        }
        let part = self.folder.join("originals.backup.part");
        let _ = std::fs::remove_file(&part);
        let copied = self.with(|database| {
            database.execute("VACUUM INTO ?1", [path_text(&part)])?;
            Ok(())
        });
        let replace = || -> io::Result<()> {
            File::options().write(true).open(&part)?.sync_all()?;
            std::fs::rename(&part, self.folder.join(BACKUP))
        };
        let _ = copied.is_ok() && replace().is_ok();
    }

    /// Closes the database.
    pub fn close(&self) {
        self.back_up();
        self.lock().database = None;
    }
}

const COLUMNS: &str = "originals.id, originals.name, originals.length, originals.hash,
    originals.modified, originals.width, originals.height, originals.previous";

fn is_there(kept: &Kept) -> bool {
    let found = std::fs::metadata(&kept.file);
    found.is_ok_and(|found| found.is_file() && found.len() == kept.contents.length)
}

fn insert_original(database: &Connection, part: &Part, name: &str) -> rusqlite::Result<i64> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |time| time.as_secs().cast_signed());
    let contents = &part.contents;
    database.execute(
        "INSERT INTO originals (name, length, hash, modified, width, height, created, previous)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            name,
            contents.length.cast_signed(),
            contents.hash,
            part.modified,
            part.width,
            part.height,
            now,
            part.previous
        ],
    )?;
    let id = database.last_insert_rowid();
    if let Some(previous) = part.previous {
        // For when this one is restored.
        insert_file(database, contents, previous, &None)?;
    }
    Ok(id)
}

fn insert_pending(
    database: &Connection,
    path: &Path,
    beside: &Beside,
    after: Option<&Contents>,
) -> rusqlite::Result<i64> {
    database.execute(
        "INSERT INTO pending (path, temporary, backup, length, hash) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            path_text(path),
            path_text(&beside.temporary),
            path_text(&beside.backup),
            after.map(|after| after.length.cast_signed()),
            after.map(|after| after.hash)
        ],
    )?;
    Ok(database.last_insert_rowid())
}

fn insert_file(
    database: &Connection,
    contents: &Contents,
    original: i64,
    edit: &Option<String>,
) -> rusqlite::Result<i64> {
    database.execute(
        "INSERT INTO files (length, hash, original, edit) VALUES (?1, ?2, ?3, ?4)",
        params![contents.length.cast_signed(), contents.hash, original, edit],
    )?;
    Ok(database.last_insert_rowid())
}

fn forget(database: &Connection, pending: i64) -> rusqlite::Result<()> {
    database.execute("DELETE FROM pending WHERE id = ?1", [pending])?;
    Ok(())
}

/// Notes which file has these contents now. Others that were in its place are gone, and the
/// system may give their numbers to new files.
fn settle(
    database: &Connection,
    path: &Path,
    identity: Option<Identity>,
    contents: &Contents,
) -> rusqlite::Result<()> {
    let place = place_of(path);
    let contents = (contents.length.cast_signed(), contents.hash);
    let own = database.query_row(
        "SELECT id, place FROM files WHERE length = ?1 AND hash = ?2
         ORDER BY place IS ?3 DESC, place IS NULL DESC, id DESC LIMIT 1",
        params![contents.0, contents.1, place],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?)),
    );
    let own = own.optional()?;
    database.execute(
        "UPDATE files SET place = NULL, volume = NULL, number = NULL WHERE place = ?1",
        [&place],
    )?;
    let Some((mut id, before)) = own else {
        return Ok(());
    };
    if before.is_some_and(|before| before != place) {
        // Another file has the same contents and keeps its line.
        database.execute(
            "INSERT INTO files (length, hash, original, edit)
             SELECT length, hash, original, edit FROM files WHERE id = ?1",
            [id],
        )?;
        id = database.last_insert_rowid();
    }
    database.execute(
        "UPDATE files SET place = ?2, volume = ?3, number = ?4 WHERE id = ?1",
        params![
            id,
            place,
            identity.map(|(volume, _)| volume.to_le_bytes()),
            identity.map(|(_, number)| number.to_le_bytes())
        ],
    )?;
    Ok(())
}

fn names_in(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}

fn open(folder: &Path) -> Result<Connection, ErrorInfo> {
    let file = folder.join(DATABASE);
    if !file.exists() && folder.join(BACKUP).exists() {
        restore(folder)?;
    }
    match open_file(&file) {
        Err(error) if is_damage(&error) => {
            set_aside(folder)?;
            restore(folder)?;
            open_file(&file).map_err(|error| error_of(&error))
        }
        opened => opened.map_err(|error| error_of(&error)),
    }
}

/// Keeps the damaged database for somebody who may be able to read it.
fn set_aside(folder: &Path) -> Result<(), ErrorInfo> {
    let number = random_name().ok_or(ErrorCode::Internal)?;
    // Without its log, the new database would take in the pages of the old one.
    for end in ["-wal", "-shm", ""] {
        let from = folder.join(format!("{DATABASE}{end}"));
        let to = folder.join(format!("originals.damaged-{number}.db{end}"));
        match std::fs::rename(from, to) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(failed(&error)),
            _ => {}
        }
    }
    Ok(())
}

/// Without a usable backup, the next step creates an empty database. The originals stay in
/// the folder.
fn restore(folder: &Path) -> Result<(), ErrorInfo> {
    let backup = folder.join(BACKUP);
    if !backup.exists() || !open_file(&backup).is_ok_and(|backup| backup.close().is_ok()) {
        return Ok(());
    }
    let part = folder.join("originals.restored.part");
    let copy = || {
        std::fs::copy(&backup, &part)?;
        File::options().write(true).open(&part)?.sync_all()?;
        std::fs::rename(&part, folder.join(DATABASE))
    };
    copy().map_err(|error| failed(&error))
}

/// Fails with [`is_damage`] for one that cannot be trusted.
fn open_file(file: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let database = Connection::open_with_flags(file, flags)?;
    database.busy_timeout(BUSY)?;
    let sound: String = database.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if sound != "ok" {
        let damaged = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT);
        return Err(rusqlite::Error::SqliteFailure(damaged, None));
    }
    // Every change is on the disk before the file of the user is touched.
    database.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;",
    )?;
    let tables = || database.query_row("PRAGMA user_version", [], |row| row.get::<_, i32>(0));
    match tables()? {
        TABLES => {}
        0 => {
            database.execute_batch("BEGIN IMMEDIATE;")?;
            // Another process may have been quicker.
            if tables()? == 0 {
                database.execute_batch(CREATE)?;
            }
            database.execute_batch("COMMIT;")?;
        }
        // Only a newer version of the application knows what is in it.
        _ => {
            let newer = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN);
            return Err(rusqlite::Error::SqliteFailure(newer, None));
        }
    }
    Ok(database)
}

/// A copy that is removed when no task can be undone with it any more.
pub struct Spare {
    pub path: PathBuf,
    owned: bool,
}

impl Spare {
    pub fn copy(path: PathBuf) -> Arc<Self> {
        Arc::new(Self { path, owned: true })
    }

    /// An original stays.
    pub fn kept(path: PathBuf) -> Arc<Self> {
        Arc::new(Self { path, owned: false })
    }
}

impl Drop for Spare {
    fn drop(&mut self) {
        if self.owned {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
