//! Pictures and facts on the disk, in one SQLite database.
//!
//! Everything here can be lost at any time: a miss only costs decoding again. So no error
//! reaches the caller. A damaged database is replaced by a new one, and while the disk cannot
//! be written, nothing is stored.

use super::facts::{Facts, State, Version};
use super::isolated::Encoding;
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Row, params};
use std::hash::{DefaultHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Another number means that an older or newer version of the application made the tables.
const TABLES: i32 = 2;
const DEFAULT_LIMIT: u64 = 1 << 30;
/// Pictures that wait to be written. Further ones are not stored.
const MOST_QUEUED: usize = 64 << 20;
/// Written in one transaction.
const BATCH: usize = 16 << 20;
/// Collects what arrives in quick succession.
const GATHER: Duration = Duration::from_millis(50);
/// After a failed write, such as on a full disk.
const REST: Duration = Duration::from_secs(60);
/// The first reader waits this long for the database to be opened.
const OPENING: Duration = Duration::from_millis(500);
const IDLE_READERS: usize = 4;
/// Facts are short, but there may be one for every file that was ever seen.
const MOST_FACTS: i64 = 500_000;
/// A codec may be installed later, so files without a picture are looked at again.
const DAYS_WITHOUT_PICTURE: i64 = 7;

/// Stands for a path. The path itself is not stored, so that the cache does not tell which
/// files there were.
pub type Key = [u8; 16];

pub fn key_of(path: &Path) -> Key {
    let hash = |seed: u8| {
        let mut hasher = DefaultHasher::new();
        hasher.write_u8(seed);
        hasher.write(path.as_os_str().as_encoded_bytes());
        hasher.finish().to_le_bytes()
    };
    let mut key = [0; 16];
    key[..8].copy_from_slice(&hash(1));
    key[8..].copy_from_slice(&hash(2));
    key
}

/// Of something that belongs to a file beside its picture.
pub fn key_of_part(path: &Path, kind: &str, number: u32) -> Key {
    // No file has such a name.
    key_of(&path.join(format!("\0{kind}\0{number}")))
}

/// A picture as it goes to the interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub encoding: Encoding,
    pub bytes: Vec<u8>,
}

enum Job {
    Facts(Key, Version, Facts),
    Picture(Key, Version, u32, Arc<Stored>),
    /// A picture was shown today.
    Used(i64),
    /// A reader found the database damaged.
    Damaged,
    Limit,
    Clear,
    /// Answers when everything before it is done.
    Reached(Sender<()>),
}

pub struct Cache {
    shared: Arc<Shared>,
    /// `None` after the end.
    jobs: Mutex<Option<Sender<Job>>>,
}

struct Shared {
    file: PathBuf,
    /// `None` while there is no usable database. Closed for a moment to replace it.
    readers: RwLock<Option<Mutex<Vec<Connection>>>>,
    opened: Mutex<bool>,
    changed: Condvar,
    limit: AtomicU64,
    queued: AtomicUsize,
}

impl Cache {
    /// Opens the database on a thread of its own, which also does all writing.
    pub fn open(file: PathBuf) -> Self {
        let shared = Arc::new(Shared {
            file,
            readers: RwLock::default(),
            opened: Mutex::default(),
            changed: Condvar::new(),
            limit: AtomicU64::new(DEFAULT_LIMIT),
            queued: AtomicUsize::new(0),
        });
        let (jobs, waiting) = channel();
        let writer = Writer {
            shared: shared.clone(),
            database: None,
            resting: None,
        };
        let thread = std::thread::Builder::new().name("picture cache".into());
        let started = thread.spawn(move || writer.run(&waiting));
        if started.is_err() {
            shared.set_opened();
        }
        Self {
            shared,
            jobs: Mutex::new(started.ok().map(|_| jobs)),
        }
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &*self.lock() {
            let _ = jobs.send(job);
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Sender<Job>>> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Facts about files that have not changed since they were stored, in the same order.
    pub fn facts(&self, files: &[(Key, Version)]) -> Vec<Option<Facts>> {
        let today = today();
        let found = self.read(|database| {
            let mut find = database.prepare_cached(
                "SELECT state, width, height, duration, approximate, day FROM facts
                 WHERE path = ?1 AND size = ?2 AND modified = ?3",
            )?;
            let mut facts = Vec::with_capacity(files.len());
            for (key, version) in files {
                let found = find.query_row(
                    params![key, version.size.cast_signed(), version.modified],
                    |row| {
                        let day: i64 = row.get(5)?;
                        Ok(facts_of(row)?.filter(|facts| {
                            facts.state != State::Nothing || today - day < DAYS_WITHOUT_PICTURE
                        }))
                    },
                );
                facts.push(found.optional()?.flatten());
            }
            Ok(facts)
        });
        found.unwrap_or_else(|| vec![None; files.len()])
    }

    /// The picture with this step or a somewhat larger one, which is quicker to send than the
    /// right one is to decode.
    pub fn picture(&self, key: &Key, version: Version, step: u32) -> Option<Stored> {
        let (id, day, stored) = self
            .read(|database| {
                let mut find = database.prepare_cached(
                    "SELECT id, day, encoding, bytes FROM pictures
                     WHERE path = ?1 AND step BETWEEN ?4 AND ?5 AND size = ?2 AND modified = ?3
                     ORDER BY step LIMIT 1",
                )?;
                let (size, modified) = (version.size.cast_signed(), version.modified);
                let steps = params![key, size, modified, step, step.saturating_mul(4)];
                find.query_row(steps, picture_of).optional()
            })
            .flatten()?;
        self.used(id, day);
        Some(stored)
    }

    /// The largest picture there is, for a file whose contents are not at hand.
    pub fn largest(&self, key: &Key, version: Version) -> Option<Stored> {
        let (id, day, stored) = self
            .read(|database| {
                let mut find = database.prepare_cached(
                    "SELECT id, day, encoding, bytes FROM pictures
                     WHERE path = ?1 AND size = ?2 AND modified = ?3
                     ORDER BY step DESC LIMIT 1",
                )?;
                let file = params![key, version.size.cast_signed(), version.modified];
                find.query_row(file, picture_of).optional()
            })
            .flatten()?;
        self.used(id, day);
        Some(stored)
    }

    pub fn has_picture(&self, key: &Key, version: Version) -> bool {
        let found = self.read(|database| {
            let mut find = database.prepare_cached(
                "SELECT 1 FROM pictures WHERE path = ?1 AND size = ?2 AND modified = ?3",
            )?;
            find.exists(params![key, version.size.cast_signed(), version.modified])
        });
        found.unwrap_or(false)
    }

    /// As it was when it was seen last, for a file that cannot be asked.
    pub fn version(&self, key: &Key) -> Option<Version> {
        let found = self.read(|database| {
            let mut find =
                database.prepare_cached("SELECT size, modified FROM facts WHERE path = ?1")?;
            let version = |row: &Row| {
                Ok(Version {
                    size: row.get::<_, i64>(0)?.cast_unsigned(),
                    modified: row.get(1)?,
                })
            };
            find.query_row(params![key], version).optional()
        });
        found.flatten()
    }

    /// Once a day is enough to know what was not used for long.
    fn used(&self, id: i64, day: i64) {
        if day != today() {
            self.send(Job::Used(id));
        }
    }

    pub fn keep_facts(&self, key: Key, version: Version, facts: Facts) {
        if facts.state != State::Unknown {
            self.send(Job::Facts(key, version, facts));
        }
    }

    pub fn keep_picture(&self, key: Key, version: Version, step: u32, picture: Arc<Stored>) {
        let length = picture.bytes.len();
        let queued = &self.shared.queued;
        if queued.fetch_add(length, Ordering::Relaxed) + length > MOST_QUEUED {
            queued.fetch_sub(length, Ordering::Relaxed);
            return;
        }
        self.send(Job::Picture(key, version, step, picture));
    }

    /// Bytes in use and the most that may be.
    pub fn size(&self) -> (u64, u64) {
        let used = self.read(in_use).unwrap_or(0);
        (used, self.shared.limit.load(Ordering::Relaxed))
    }

    pub fn set_limit(&self, bytes: Option<u64>) {
        let bytes = bytes.unwrap_or(DEFAULT_LIMIT);
        self.shared.limit.store(bytes, Ordering::Relaxed);
        self.send(Job::Limit);
    }

    /// Removes everything and waits until that is done.
    pub fn clear(&self) {
        self.send(Job::Clear);
        self.settle(Duration::from_secs(30));
    }

    /// Waits until everything that was sent is written.
    pub fn settle(&self, limit: Duration) {
        let (reached, answer) = channel();
        self.send(Job::Reached(reached));
        let _ = answer.recv_timeout(limit);
    }

    /// Writes what is left and closes the database.
    pub fn close(&self, limit: Duration) {
        self.settle(limit);
        *self.lock() = None;
    }

    /// `None` when there is no database, or when it is busy for longer than decoding takes.
    fn read<T>(&self, work: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Option<T> {
        self.shared.wait_until_opened();
        let readers = self.shared.readers.try_read().ok()?;
        let readers = readers.as_ref()?;
        let idle = || readers.lock().unwrap_or_else(|e| e.into_inner());
        let known = idle().pop();
        let database = match known {
            Some(database) => database,
            None => reader(&self.shared.file).ok()?,
        };
        let result = work(&database);
        match &result {
            Err(error) if is_damage(error) => self.send(Job::Damaged),
            _ => {
                let mut idle = idle();
                if idle.len() < IDLE_READERS {
                    idle.push(database);
                }
            }
        }
        result.ok()
    }
}

impl Shared {
    fn wait_until_opened(&self) {
        let opened = self.opened.lock().unwrap_or_else(|e| e.into_inner());
        drop(
            self.changed
                .wait_timeout_while(opened, OPENING, |opened| !*opened),
        );
    }

    /// Also after a failure, so that nobody waits a second time.
    fn set_opened(&self) {
        *self.opened.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.changed.notify_all();
    }

    fn set_readers(&self, readers: Option<Mutex<Vec<Connection>>>) {
        *self.readers.write().unwrap_or_else(|e| e.into_inner()) = readers;
    }
}

fn today() -> i64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |time| (time.as_secs() / 86_400).cast_signed())
}

fn facts_of(row: &Row) -> rusqlite::Result<Option<Facts>> {
    let Some(state) = State::from_number(row.get(0)?) else {
        return Ok(None);
    };
    Ok(Some(Facts {
        state,
        width: row.get(1)?,
        height: row.get(2)?,
        duration_ms: row.get(3)?,
        approximate: row.get(4)?,
    }))
}

/// Number, day of the last use and contents.
fn picture_of(row: &Row) -> rusqlite::Result<(i64, i64, Stored)> {
    let encoding = match row.get(2)? {
        0 => Encoding::Jpeg,
        _ => Encoding::Png,
    };
    let bytes = row.get(3)?;
    Ok((row.get(0)?, row.get(1)?, Stored { encoding, bytes }))
}

fn is_damage(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

fn number(database: &Connection, question: &str) -> rusqlite::Result<i64> {
    database.query_row(question, [], |row| row.get(0))
}

/// Pages that were given back are not counted, because the next pictures use them.
fn in_use(database: &Connection) -> rusqlite::Result<u64> {
    let pages = number(database, "PRAGMA page_count")?;
    let unused = number(database, "PRAGMA freelist_count")?;
    let page = number(database, "PRAGMA page_size")?;
    Ok(((pages - unused) * page).max(0).cast_unsigned())
}

fn reader(file: &Path) -> rusqlite::Result<Connection> {
    // Not read-only: the first one has to create the shared memory of the write-ahead log.
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let database = Connection::open_with_flags(file, flags)?;
    database.busy_timeout(Duration::from_millis(50))?;
    database.execute_batch("PRAGMA query_only = ON; PRAGMA cache_size = -512;")?;
    Ok(database)
}

/// Fails with [`is_damage`] for tables that another version made, because they are of no use
/// either.
fn writer(file: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let database = Connection::open_with_flags(file, flags)?;
    // A backup program may hold the file for a moment.
    database.busy_timeout(Duration::from_secs(2))?;
    database.execute_batch(
        "PRAGMA page_size = 8192;
         PRAGMA auto_vacuum = INCREMENTAL;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA journal_size_limit = 16777216;
         PRAGMA cache_size = -2048;",
    )?;
    match number(&database, "PRAGMA user_version")? {
        0 => database.execute_batch(&format!(
            "BEGIN;
             CREATE TABLE facts (
                 id INTEGER PRIMARY KEY,
                 path BLOB NOT NULL UNIQUE,
                 size INTEGER NOT NULL,
                 modified INTEGER NOT NULL,
                 state INTEGER NOT NULL,
                 width INTEGER NOT NULL,
                 height INTEGER NOT NULL,
                 duration INTEGER NOT NULL,
                 approximate INTEGER NOT NULL,
                 day INTEGER NOT NULL
             );
             CREATE TABLE pictures (
                 id INTEGER PRIMARY KEY,
                 path BLOB NOT NULL,
                 step INTEGER NOT NULL,
                 size INTEGER NOT NULL,
                 modified INTEGER NOT NULL,
                 day INTEGER NOT NULL,
                 encoding INTEGER NOT NULL,
                 length INTEGER NOT NULL,
                 bytes BLOB NOT NULL,
                 UNIQUE (path, step)
             );
             CREATE INDEX pictures_by_use ON pictures (day, id, length);
             PRAGMA user_version = {TABLES};
             COMMIT;"
        ))?,
        version if version == i64::from(TABLES) => {}
        _ => {
            let other = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_NOTADB);
            return Err(rusqlite::Error::SqliteFailure(other, None));
        }
    }
    Ok(database)
}

/// The thread that writes.
struct Writer {
    shared: Arc<Shared>,
    database: Option<Connection>,
    /// Nothing is written until then.
    resting: Option<Instant>,
}

impl Writer {
    fn run(mut self, jobs: &Receiver<Job>) {
        self.open();
        while let Ok(job) = jobs.recv() {
            let mut batch = vec![job];
            let mut length = 0;
            let until = Instant::now() + GATHER;
            while length < BATCH {
                match batch.last() {
                    Some(Job::Picture(.., picture)) => length += picture.bytes.len(),
                    Some(Job::Facts(..) | Job::Used(_)) => {}
                    // Somebody waits for these.
                    _ => break,
                }
                let left = until.saturating_duration_since(Instant::now());
                match jobs.recv_timeout(left) {
                    Ok(job) => batch.push(job),
                    Err(_) => break,
                }
            }
            self.write(batch);
        }
        // Waits for readers and lets SQLite put the log into the database.
        self.shared.set_readers(None);
    }

    fn open(&mut self) {
        if let Some(folder) = self.shared.file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let mut database = writer(&self.shared.file);
        if database.as_ref().is_err_and(is_damage) {
            drop(database);
            self.remove_files();
            database = writer(&self.shared.file);
        }
        match database {
            Ok(database) => {
                self.database = Some(database);
                self.shared.set_readers(Some(Mutex::default()));
            }
            Err(_) => self.resting = Some(Instant::now() + REST),
        }
        self.shared.set_opened();
    }

    /// Fails while another program keeps the files open; then the old ones stay.
    fn remove_files(&self) {
        for suffix in ["", "-wal", "-shm"] {
            let mut file = self.shared.file.clone().into_os_string();
            file.push(suffix);
            let _ = std::fs::remove_file(file);
        }
    }

    /// Much quicker than emptying the tables, which touches every page.
    fn replace(&mut self) {
        self.shared.set_readers(None);
        self.database = None;
        self.remove_files();
        self.resting = None;
        self.open();
    }

    fn write(&mut self, batch: Vec<Job>) {
        let mut entries = Vec::with_capacity(batch.len());
        let mut length = 0;
        let mut last = None;
        for job in batch {
            match job {
                Job::Facts(..) | Job::Used(_) => entries.push(job),
                Job::Picture(.., ref picture) => {
                    length += picture.bytes.len();
                    entries.push(job);
                }
                other => last = Some(other),
            }
        }
        if self.resting.is_none_or(|until| Instant::now() >= until) {
            self.resting = None;
            if self.database.is_none() {
                self.open();
            }
            let trim = matches!(last, Some(Job::Limit));
            if !entries.is_empty() || trim {
                match self.store(&entries, length as u64) {
                    Err(error) if is_damage(&error) => self.replace(),
                    // Such as a full disk. What is stored can still be read.
                    Err(_) => self.resting = Some(Instant::now() + REST),
                    Ok(()) => {}
                }
            }
        }
        self.shared.queued.fetch_sub(length, Ordering::Relaxed);
        match last {
            Some(Job::Clear) => {
                self.replace();
                self.empty();
            }
            Some(Job::Damaged) => self.replace(),
            Some(Job::Reached(reached)) => drop(reached.send(())),
            _ => {}
        }
    }

    /// After the files could not be removed, because another program keeps them open.
    fn empty(&mut self) {
        let Some(database) = &mut self.database else {
            return;
        };
        let any = "SELECT EXISTS (SELECT 1 FROM facts) OR EXISTS (SELECT 1 FROM pictures)";
        if number(database, any).is_ok_and(|any| any != 0) {
            let _ = database.execute_batch("DELETE FROM pictures; DELETE FROM facts;");
            let _ = shrink(database);
        }
    }

    fn store(&mut self, entries: &[Job], length: u64) -> rusqlite::Result<()> {
        let limit = self.shared.limit.load(Ordering::Relaxed);
        let Some(database) = &mut self.database else {
            return Ok(());
        };
        // First, so that the file never grows beyond the limit.
        make_room(database, limit, length)?;
        let today = today();
        let transaction = database.transaction()?;
        for entry in entries {
            match entry {
                Job::Facts(key, version, facts) => {
                    let (size, modified) = (version.size.cast_signed(), version.modified);
                    let mut outdated = transaction.prepare_cached(
                        "DELETE FROM pictures
                         WHERE path = ?1 AND (size <> ?2 OR modified <> ?3)",
                    )?;
                    outdated.execute(params![key, size, modified])?;
                    let mut add = transaction.prepare_cached(
                        "INSERT OR REPLACE INTO facts
                         (path, size, modified, state, width, height, duration, approximate, day)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    )?;
                    add.execute(params![
                        key,
                        size,
                        modified,
                        facts.state.number(),
                        facts.width,
                        facts.height,
                        facts.duration_ms,
                        facts.approximate,
                        today,
                    ])?;
                }
                // One that is larger than everything else together would push it out.
                Job::Picture(.., picture) if picture.bytes.len() as u64 > limit / 8 => {}
                Job::Picture(key, version, step, picture) => {
                    let mut add = transaction.prepare_cached(
                        "INSERT OR REPLACE INTO pictures
                         (path, size, modified, step, day, encoding, length, bytes)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    )?;
                    add.execute(params![
                        key,
                        version.size.cast_signed(),
                        version.modified,
                        step,
                        today,
                        i64::from(picture.encoding == Encoding::Png),
                        picture.bytes.len() as i64,
                        picture.bytes,
                    ])?;
                }
                Job::Used(id) => {
                    let mut used =
                        transaction.prepare_cached("UPDATE pictures SET day = ?2 WHERE id = ?1")?;
                    used.execute(params![id, today])?;
                }
                _ => {}
            }
        }
        transaction.execute(
            "DELETE FROM facts WHERE id <= (SELECT MAX(id) FROM facts) - ?1",
            [MOST_FACTS],
        )?;
        transaction.commit()
    }
}

/// Removes the pictures that were not used for longest until 90 % of the limit are left,
/// unless `more` bytes fit anyway. Short transactions, so that the log stays short.
fn make_room(database: &mut Connection, limit: u64, more: u64) -> rusqlite::Result<()> {
    // Keys and indexes take a little more than the pictures themselves.
    let more = more + more / 16;
    if in_use(database)? + more <= limit {
        return Ok(());
    }
    let target = (limit / 10 * 9).saturating_sub(more);
    loop {
        let excess = in_use(database)?.saturating_sub(target);
        if excess == 0 {
            break;
        }
        let transaction = database.transaction()?;
        let mut freed = 0;
        {
            let mut oldest = transaction
                .prepare_cached("SELECT id, length FROM pictures ORDER BY day, id LIMIT 64")?;
            let mut remove = transaction.prepare_cached("DELETE FROM pictures WHERE id = ?1")?;
            let oldest = oldest.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            for picture in oldest.collect::<rusqlite::Result<Vec<(i64, i64)>>>()? {
                remove.execute([picture.0])?;
                freed += picture.1.max(1).cast_unsigned();
                if freed >= excess {
                    break;
                }
            }
        }
        transaction.commit()?;
        if freed == 0 {
            break;
        }
    }
    shrink(database)
}

/// Gives unused pages back to the disk, some at a time.
fn shrink(database: &Connection) -> rusqlite::Result<()> {
    while number(database, "PRAGMA freelist_count")? > 0 {
        let before = number(database, "PRAGMA page_count")?;
        // Every step moves one page.
        let mut pages = database.prepare_cached("PRAGMA incremental_vacuum(1000)")?;
        let mut rows = pages.query([])?;
        while rows.next()?.is_some() {}
        if number(database, "PRAGMA page_count")? >= before {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: Version = Version {
        size: 5,
        modified: 7,
    };
    const FACTS: Facts = Facts {
        state: State::Picture,
        width: 40,
        height: 30,
        duration_ms: 12,
        approximate: true,
    };
    const PATIENCE: Duration = Duration::from_secs(20);

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("gf-cache-{}-{name}", std::process::id());
            Self(std::env::temp_dir().join(name))
        }

        fn file(&self) -> PathBuf {
            self.0.join("cache").join("pictures.db")
        }

        /// The thread that writes ends after its cache. Until SQLite removes the log, which is
        /// the last thing it does, changes to the file may be overwritten.
        fn wait_until_closed(&self) {
            let log = self.0.join("cache").join("pictures.db-wal");
            let start = Instant::now();
            while log.exists() {
                assert!(start.elapsed() < PATIENCE, "the database stays open");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn picture(length: usize) -> Arc<Stored> {
        Arc::new(Stored {
            encoding: Encoding::Jpeg,
            bytes: vec![7; length],
        })
    }

    fn key(number: u32) -> Key {
        key_of(Path::new(&format!("/{number}")))
    }

    #[test]
    fn what_was_stored_is_found_after_a_restart_until_the_file_changes() {
        let folder = Folder::new("restart");
        let cache = Cache::open(folder.file());
        cache.keep_facts(key(1), VERSION, FACTS);
        cache.keep_picture(key(1), VERSION, 256, picture(20_000));
        cache.keep_facts(key(2), VERSION, Facts::without_picture(State::Unknown));
        cache.close(PATIENCE);

        let cache = Cache::open(folder.file());
        let changed = Version { size: 6, ..VERSION };
        let files = [(key(1), VERSION), (key(2), VERSION), (key(1), changed)];
        assert_eq!(cache.facts(&files), [Some(FACTS), None, None]);
        let found = |version, step| cache.picture(&key(1), version, step);
        assert_eq!(found(VERSION, 256).as_ref(), Some(&*picture(20_000)));
        assert!(found(VERSION, 128).is_some(), "a larger one is good enough");
        assert!(
            found(VERSION, 32).is_none(),
            "but not one that is far larger"
        );
        assert!(found(VERSION, 512).is_none());
        assert!(found(changed, 256).is_none());

        cache.keep_facts(key(1), changed, FACTS);
        cache.settle(PATIENCE);
        assert!(found(VERSION, 256).is_none());
        assert_eq!(cache.facts(&files), [None, None, Some(FACTS)]);
    }

    #[test]
    fn a_file_that_is_not_at_hand_has_its_largest_picture() {
        let folder = Folder::new("largest");
        let cache = Cache::open(folder.file());
        cache.keep_facts(key(1), VERSION, FACTS);
        for (step, length) in [(256, 10), (1024, 30), (512, 20)] {
            cache.keep_picture(key(1), VERSION, step, picture(length));
        }
        cache.keep_facts(key(2), VERSION, FACTS);
        cache.settle(PATIENCE);
        assert_eq!(cache.version(&key(1)), Some(VERSION));
        assert_eq!(
            cache.largest(&key(1), VERSION),
            Some((*picture(30)).clone())
        );
        assert!(cache.has_picture(&key(1), VERSION));
        let changed = Version { size: 6, ..VERSION };
        assert!(cache.largest(&key(1), changed).is_none());
        assert!(!cache.has_picture(&key(1), changed));
        assert!(!cache.has_picture(&key(2), VERSION));
        assert_eq!(cache.version(&key(3)), None);
    }

    #[test]
    fn the_oldest_pictures_make_room_for_new_ones() {
        let folder = Folder::new("limit");
        let limit = 4 << 20;
        let cache = Cache::open(folder.file());
        cache.set_limit(Some(limit));
        for number in 0..200 {
            cache.keep_picture(key(number), VERSION, 256, picture(50_000));
            if number % 20 == 0 {
                cache.settle(PATIENCE);
                assert!(cache.size().0 <= limit);
            }
        }
        cache.settle(PATIENCE);
        let (used, most) = cache.size();
        assert_eq!(most, limit);
        assert!(used <= limit && used > limit / 2, "{used}");
        assert!(std::fs::metadata(folder.file()).unwrap().len() <= limit);
        let kept = |number| cache.picture(&key(number), VERSION, 256).is_some();
        assert!(kept(199) && kept(160) && !kept(0));

        cache.set_limit(Some(limit / 4));
        cache.settle(PATIENCE);
        assert!(cache.size().0 <= limit / 4);
        assert!(kept(199));
    }

    #[test]
    fn a_picture_that_is_used_again_stays_longer() {
        let folder = Folder::new("used");
        let cache = Cache::open(folder.file());
        for number in 0..40 {
            cache.keep_picture(key(number), VERSION, 256, picture(50_000));
        }
        cache.settle(PATIENCE);
        let database = Connection::open(folder.file()).unwrap();
        database.execute("UPDATE pictures SET day = 5", []).unwrap();
        assert!(cache.picture(&key(3), VERSION, 256).is_some());
        cache.settle(PATIENCE);
        cache.set_limit(Some(1 << 20));
        cache.settle(PATIENCE);
        assert!(cache.picture(&key(3), VERSION, 256).is_some());
        assert!(cache.picture(&key(4), VERSION, 256).is_none());
    }

    #[test]
    fn clearing_leaves_an_empty_database_that_works() {
        let folder = Folder::new("clear");
        let cache = Cache::open(folder.file());
        for number in 0..40 {
            cache.keep_facts(key(number), VERSION, FACTS);
            cache.keep_picture(key(number), VERSION, 256, picture(50_000));
        }
        cache.settle(PATIENCE);
        assert!(cache.size().0 > 2_000_000);
        cache.clear();
        assert!(cache.size().0 < 200_000);
        assert_eq!(cache.facts(&[(key(1), VERSION)]), [None]);
        cache.keep_facts(key(1), VERSION, FACTS);
        cache.settle(PATIENCE);
        assert_eq!(cache.facts(&[(key(1), VERSION)]), [Some(FACTS)]);
    }

    #[test]
    fn a_damaged_or_foreign_database_is_replaced() {
        let folder = Folder::new("damaged");
        std::fs::create_dir_all(folder.file().parent().unwrap()).unwrap();
        let works = |cache: &Cache| {
            cache.keep_facts(key(1), VERSION, FACTS);
            cache.settle(PATIENCE);
            assert_eq!(cache.facts(&[(key(1), VERSION)]), [Some(FACTS)]);
        };
        std::fs::write(folder.file(), "not a database ".repeat(1000)).unwrap();
        let cache = Cache::open(folder.file());
        works(&cache);
        cache.close(PATIENCE);
        drop(cache);

        folder.wait_until_closed();
        let database = Connection::open(folder.file()).unwrap();
        database.execute_batch("PRAGMA user_version = 99").unwrap();
        drop(database);
        let cache = Cache::open(folder.file());
        assert_eq!(cache.facts(&[(key(1), VERSION)]), [None]);
        works(&cache);
    }

    #[test]
    fn damage_that_a_reader_finds_is_repaired() {
        let folder = Folder::new("reader");
        let cache = Cache::open(folder.file());
        for number in 0..400 {
            cache.keep_facts(key(number), VERSION, FACTS);
            cache.keep_picture(key(number), VERSION, 256, picture(9_000));
        }
        cache.close(PATIENCE);
        drop(cache);
        folder.wait_until_closed();
        // The first page stays, so that opening does not notice.
        let mut contents = std::fs::read(folder.file()).unwrap();
        contents[8192..].fill(0xA5);
        std::fs::write(folder.file(), contents).unwrap();

        let cache = Cache::open(folder.file());
        assert_eq!(cache.facts(&[(key(1), VERSION)]), [None]);
        cache.settle(PATIENCE);
        cache.keep_facts(key(1), VERSION, FACTS);
        cache.settle(PATIENCE);
        assert_eq!(cache.facts(&[(key(1), VERSION)]), [Some(FACTS)]);
    }

    #[test]
    fn a_place_that_cannot_be_written_turns_the_cache_off() {
        let folder = Folder::new("nowhere");
        std::fs::create_dir_all(&folder.0).unwrap();
        std::fs::write(folder.0.join("cache"), "a file where the folder should be").unwrap();
        let cache = Cache::open(folder.file());
        cache.keep_facts(key(1), VERSION, FACTS);
        cache.keep_picture(key(1), VERSION, 256, picture(10));
        cache.settle(PATIENCE);
        assert_eq!(cache.facts(&[(key(1), VERSION)]), [None]);
        assert_eq!(cache.size().0, 0);
        cache.clear();
    }

    #[test]
    fn a_file_without_a_picture_is_looked_at_again_after_a_week() {
        let folder = Folder::new("week");
        let cache = Cache::open(folder.file());
        let nothing = Facts::without_picture(State::Nothing);
        cache.keep_facts(key(1), VERSION, nothing);
        cache.keep_facts(key(2), VERSION, FACTS);
        cache.settle(PATIENCE);
        let files = [(key(1), VERSION), (key(2), VERSION)];
        assert_eq!(cache.facts(&files), [Some(nothing), Some(FACTS)]);
        let database = Connection::open(folder.file()).unwrap();
        database
            .execute("UPDATE facts SET day = day - 7", [])
            .unwrap();
        assert_eq!(cache.facts(&files), [None, Some(FACTS)]);
    }
}
