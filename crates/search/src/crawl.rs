//! Reads folders with everything below them into a store.

use crate::disk::{self, Found};
use crate::paths;
use crate::store::{self, Id, Reading, Store, flags};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_matcher::Name;
use gf_runtime::CancelToken;
use std::path::MAIN_SEPARATOR;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockWriteGuard};
use std::time::{Duration, Instant};

/// Folders that are left out, with everything below them.
#[derive(Debug, Clone, Default)]
pub struct Excluded(pub Vec<String>);

impl Excluded {
    /// Whether this folder itself is one of them. Paths are as `paths::absolute` writes them.
    pub fn is_start(&self, path: &str) -> bool {
        self.0.iter().any(|folder| paths::is_same(folder, path)) || of_windows(path) == Some("")
    }

    /// Whether this folder is one of them or below one.
    pub fn contains(&self, path: &str) -> bool {
        self.0.iter().any(|folder| paths::covers(folder, path)) || of_windows(path).is_some()
    }

    /// What to leave out while `path` is read, given where links and short names lead now. `None`
    /// when nothing of it is to be shown.
    pub fn resolved(&self, path: &str) -> Option<Self> {
        let mut all = self.clone();
        for folder in &self.0 {
            // A server that does not answer must not hold up what is on a drive.
            if !disk::is_remote(folder) || disk::is_remote(path) {
                all.0.extend(disk::real(folder));
            }
        }
        let mut all = match disk::real(path) {
            Some(there) => all.through(path, &there)?,
            None if all.contains(path) => return None,
            None => all,
        };
        all.0.sort_unstable();
        all.0.dedup();
        Some(all)
    }

    /// The same folders for somebody who reaches `there` through `path`, for example through a
    /// link. `None` when nothing of it is to be shown.
    pub fn through(&self, path: &str, there: &str) -> Option<Self> {
        if self.contains(path) || self.contains(there) {
            return None;
        }
        let inner = self
            .0
            .iter()
            .filter_map(|folder| paths::below(there, folder));
        let inner: Vec<String> = inner.map(|rest| join(path, rest)).collect();
        Some(Self([&self.0[..], &inner].concat()))
    }
}

/// The rest of a path in a folder that Windows keeps for itself on every drive.
fn of_windows(path: &str) -> Option<&str> {
    const ON_DRIVES: [&str; 2] = ["$Recycle.Bin", "System Volume Information"];
    let names = path.get(1..).and_then(|path| path.strip_prefix(":\\"))?;
    let (first, rest) = names.split_once('\\').unwrap_or((names, ""));
    let known = ON_DRIVES.iter().any(|name| store::same_name(first, name));
    known.then_some(rest)
}

/// A folder to read.
pub struct Job {
    pub folder: Id,
    pub path: String,
    /// Also the folders in it that are known already.
    pub deep: bool,
    /// Its part of the whole work.
    part: f64,
}

impl Job {
    pub fn new(folder: Id, path: String, deep: bool) -> Self {
        Self {
            folder,
            path,
            deep,
            part: 1.0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Effort {
    pub threads: usize,
    /// Lets everything else go first.
    pub quiet: Option<Quiet>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quiet {
    Processor,
    ProcessorAndDisk,
}

#[derive(Debug, Clone, Default)]
pub struct Progress {
    /// Estimate from 0 to 1.
    pub done: f64,
    /// Files and folders seen.
    pub items: u32,
    pub folder: String,
    /// Folders that could not be read.
    pub skipped: u32,
}

#[derive(Default)]
pub struct Outcome {
    pub reading: Reading,
    pub progress: Progress,
    /// Why the first folder could not be read.
    pub error: Option<ErrorInfo>,
}

struct Listing {
    job: Job,
    found: Vec<Found>,
    result: std::io::Result<()>,
}

/// What the readers do next. The last folder found is read first, which keeps this short.
#[derive(Default)]
struct Queue {
    jobs: Mutex<Jobs>,
    more: Condvar,
}

#[derive(Default)]
struct Jobs {
    waiting: Vec<Job>,
    /// How many readers may work.
    allowed: usize,
    ended: bool,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn join(folder: &str, name: &str) -> String {
    let mut path = String::with_capacity(folder.len() + 1 + name.len());
    path.push_str(folder);
    if !folder.ends_with(MAIN_SEPARATOR) {
        path.push(MAIN_SEPARATOR);
    }
    path.push_str(name);
    path
}

impl Queue {
    /// `reader` is the number of the one that asks.
    fn take(&self, reader: usize) -> Option<Job> {
        let mut jobs = lock(&self.jobs);
        loop {
            if jobs.ended {
                return None;
            }
            if reader < jobs.allowed
                && let Some(job) = jobs.waiting.pop()
            {
                return Some(job);
            }
            jobs = self.more.wait(jobs).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn add(&self, new: Vec<Job>) {
        if !new.is_empty() {
            lock(&self.jobs).waiting.extend(new);
            self.more.notify_all();
        }
    }

    fn allow(&self, readers: usize) {
        let mut jobs = lock(&self.jobs);
        if jobs.allowed != readers {
            jobs.allowed = readers;
            self.more.notify_all();
        }
    }

    fn end(&self) {
        lock(&self.jobs).ended = true;
        self.more.notify_all();
    }
}

fn read(queue: &Queue, reader: usize, listings: &SyncSender<Listing>, cancel: &CancelToken) {
    let mut scratch = Name::default();
    while let Some(job) = queue.take(reader) {
        let mut found = vec![];
        let mut result = Ok(());
        if !cancel.is_cancelled() {
            result = disk::read_folder(&job.path, &mut scratch, |item| found.push(item));
        }
        if listings.send(Listing { job, found, result }).is_err() {
            return;
        }
    }
}

/// Reads folders until nothing is left or `cancel` is cancelled. `between` is called between
/// two changes of the store and says how many threads may read from then on. That is at least
/// twenty times a second, but not while a folder with very many items is entered. Does not wait
/// for a drive that does not answer once it is cancelled.
pub fn crawl(
    store: &RwLock<Store>,
    jobs: Vec<Job>,
    effort: Effort,
    excluded: &Excluded,
    cancel: &CancelToken,
    mut between: impl FnMut(&Progress, &mut Reading) -> usize,
) -> Outcome {
    let mut outcome = Outcome::default();
    let mut open = jobs.len();
    let share = 1.0 / open.max(1) as f64;
    let queue = Arc::new(Queue::default());
    queue.allow(between(&outcome.progress, &mut outcome.reading));
    let jobs = jobs.into_iter();
    queue.add(jobs.map(|job| Job { part: share, ..job }).collect());
    let (send, listings) = sync_channel::<Listing>(64);
    for number in 0..effort.threads {
        let (queue, send, cancel) = (queue.clone(), send.clone(), cancel.clone());
        let reader = std::thread::Builder::new().name("search-read".into());
        let _ = reader.spawn(move || {
            if let Some(quiet) = effort.quiet {
                disk::work_quietly(quiet == Quiet::ProcessorAndDisk);
            }
            read(&queue, number, &send, &cancel);
        });
    }
    drop(send);
    while open > 0 && !cancel.is_cancelled() {
        match listings.recv_timeout(Duration::from_millis(50)) {
            Ok(listing) => {
                let mut found = vec![];
                let mut store = Writing::new(store);
                let mut next = Some(listing);
                while let Some(listing) = next {
                    open -= 1;
                    apply(&mut store, listing, excluded, &mut outcome, &mut found);
                    next = match store.is_long() {
                        true => None,
                        false => listings.try_recv().ok(),
                    };
                }
                drop(store);
                open += found.len();
                queue.add(found);
            }
            Err(RecvTimeoutError::Timeout) => {}
            // No reader could be started.
            Err(RecvTimeoutError::Disconnected) => break,
        }
        queue.allow(between(&outcome.progress, &mut outcome.reading));
    }
    queue.end();
    outcome
}

/// Changes a store and lets searches in between now and then.
pub struct Writing<'a> {
    lock: &'a RwLock<Store>,
    store: Option<RwLockWriteGuard<'a, Store>>,
    since: Instant,
}

impl<'a> Writing<'a> {
    pub fn new(lock: &'a RwLock<Store>) -> Self {
        Self {
            lock,
            store: None,
            since: Instant::now(),
        }
    }

    /// Whether searches may have waited long enough.
    fn is_long(&self) -> bool {
        self.since.elapsed() >= Duration::from_millis(4)
    }

    pub fn store(&mut self) -> &mut Store {
        if self.store.is_some() && self.is_long() {
            self.store = None;
            // Searches that wait have to wake up first; otherwise this thread is the next again.
            std::thread::sleep(Duration::from_micros(200));
        }
        self.store.get_or_insert_with(|| {
            let store = self.lock.write().unwrap_or_else(|e| e.into_inner());
            self.since = Instant::now();
            store
        })
    }
}

fn apply(
    store: &mut Writing,
    listing: Listing,
    excluded: &Excluded,
    outcome: &mut Outcome,
    jobs: &mut Vec<Job>,
) {
    let Listing { job, found, result } = listing;
    let progress = &mut outcome.progress;
    if store.store().is_gone(job.folder) {
        progress.done += job.part;
        return;
    }
    match result.map_err(|error| ErrorInfo::from_io(&error)) {
        Ok(()) => outcome.reading.read.insert(job.folder),
        Err(error) => {
            // What was in it is gone, or none of the user's business any more. In other cases
            // it may come back.
            if matches!(error.code, ErrorCode::NotFound | ErrorCode::AccessDenied) {
                outcome.reading.read.insert(job.folder);
            }
            if error.code != ErrorCode::NotFound {
                progress.skipped += 1;
            }
            if job.folder == store::ROOT {
                outcome.error = Some(error.at(&*job.path));
            }
        }
    }
    let first = jobs.len();
    progress.items += found.len() as u32;
    for item in &found {
        let path = item.folder.then(|| join(&job.path, &item.name));
        if path.as_ref().is_some_and(|path| excluded.is_start(path)) {
            continue;
        }
        // In a folder with very many items, searches do not wait until the end.
        let put = store.store().put(job.folder, item);
        outcome.reading.seen.insert(put.id);
        if let Some(path) = path
            && item.flags & flags::LINK == 0
            && (job.deep || put.new)
        {
            jobs.push(Job::new(put.id, path, true));
        }
    }
    let part = job.part / (jobs.len() - first + 1) as f64;
    for new in &mut jobs[first..] {
        new.part = part;
    }
    progress.done += part;
    progress.folder = job.path;
}
