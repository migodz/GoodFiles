//! Keeps the names below one folder up to date: reads them, saves them, and follows changes.

use crate::crawl::{Effort, Excluded, Job, Outcome, Progress, Quiet, crawl, join, lock};
use crate::disk::{self, Change, Watch, Work};
use crate::paths::{below, covers};
use crate::store::{ROOT, Reading, Store, flags, same_name};
use gf_contracts::search::IndexState;
use gf_contracts::{ErrorCode, ErrorInfo, TimestampMs};
use gf_matcher::Name;
use gf_runtime::CancelToken;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::{MAIN_SEPARATOR, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct Setup {
    /// As `path_text` writes it.
    pub path: String,
    /// Where the names are kept while the application does not run.
    pub file: PathBuf,
    pub excluded: Excluded,
    pub paused: bool,
    pub times: Times,
    /// Lets the application start before everything is read. What was saved can be searched at
    /// once.
    pub delay: Duration,
    /// For how long the user has not asked for anything, see `Context::quiet_for`.
    pub quiet_for: Box<dyn Fn() -> Duration + Send>,
    /// Called when [`Location::state`] has changed, at most twice a second.
    pub changed: Box<dyn Fn() + Send>,
}

#[derive(Debug, Clone, Copy)]
pub struct Times {
    /// Changes that arrive in this time are handled together.
    pub gather: Duration,
    /// Between two readings of a folder that is not watched.
    pub check: Duration,
    /// Until a folder that could not be read is tried again.
    pub retry: Duration,
    pub save: Duration,
    /// See [`Setup::delay`].
    pub start: Duration,
}

impl Default for Times {
    fn default() -> Self {
        Self {
            gather: Duration::from_millis(300),
            check: Duration::from_secs(15 * 60),
            retry: Duration::from_secs(60),
            save: Duration::from_secs(30 * 60),
            start: Duration::from_secs(3),
        }
    }
}

#[derive(Debug, Clone)]
pub struct State {
    pub state: IndexState,
    pub items: u32,
    pub progress: Option<f64>,
    pub updated_ms: Option<TimestampMs>,
    /// Set for folders that are not watched.
    pub check: Option<Duration>,
}

/// What a search needs from a location. It outlives the location, which can end meanwhile.
#[derive(Clone)]
pub struct Source {
    pub store: Arc<RwLock<Store>>,
    state: Arc<Mutex<State>>,
}

impl Source {
    #[cfg(test)]
    pub fn of(store: Store) -> Self {
        let state = State {
            state: IndexState::Ready,
            ..State::new()
        };
        Self {
            store: Arc::new(RwLock::new(store)),
            state: Arc::new(Mutex::new(state)),
        }
    }

    /// Whether some names are still missing.
    pub fn is_incomplete(&self) -> bool {
        use IndexState::{Building, NotIndexed, Paused};
        matches!(lock(&self.state).state, NotIndexed | Building | Paused)
    }
}

pub struct Location {
    pub store: Arc<RwLock<Store>>,
    pub path: String,
    pub excluded: Excluded,
    state: Arc<Mutex<State>>,
    messages: Sender<Message>,
    /// Disconnected when the thread has ended.
    ended: Mutex<Receiver<()>>,
    abandoned: Arc<AtomicBool>,
}

enum Message {
    Change(Change),
    Pause(bool),
    Rebuild,
    Stop,
}

impl State {
    pub fn new() -> Self {
        Self {
            state: IndexState::NotIndexed,
            items: 0,
            progress: None,
            updated_ms: None,
            check: None,
        }
    }
}

/// Reading everything is faster than looking at more items than this.
const MOST: usize = 20_000;
/// So many are looked at before something else can be done.
const PART: usize = 256;

/// What was asked for and has changed while something else was done.
#[derive(Default)]
struct Heard {
    /// Something else is to be done.
    next: Option<Step>,
    changes: Vec<Change>,
    /// Some changes are not known.
    lost: bool,
}

/// Makes way for the user while everything is read.
#[derive(Default)]
struct Pace {
    /// Since when the user has been at work.
    waiting: Option<Instant>,
    /// Whether the computer runs on battery, and when that was looked up.
    battery: Option<(bool, Instant)>,
    /// What the processors had done, and when that was looked up.
    work: Option<(Work, Instant)>,
    /// When others needed the processors the last time.
    others: Option<Instant>,
}

impl Pace {
    /// Finds out whether others have work to do: other applications, and the processes that draw
    /// the windows of this one, for example while something moves.
    fn look(&mut self, now: Instant, work: impl FnOnce() -> Option<Work>) {
        /// The system does not count more exactly than in steps of 16 ms.
        const LOOK: Duration = Duration::from_millis(200);
        /// They need one processor of so many.
        const PART: u32 = 8;
        if self.work.is_some_and(|(_, at)| now - at < LOOK) {
            return;
        }
        let Some(work) = work() else {
            return;
        };
        if let Some((last, _)) = self.work.replace((work, now))
            && work.others.saturating_sub(last.others) * PART
                > work.possible.saturating_sub(last.possible)
        {
            self.others = Some(now);
        }
    }

    /// How many threads may read. `quiet_for` is the time since the last request, and `idle` is
    /// that of [`disk::idle_in_front`]: scrolling sends no request.
    fn readers(&mut self, quiet_for: Duration, idle: Option<Duration>) -> usize {
        const QUIET: Duration = Duration::from_millis(300);
        /// Somebody who works all the time gets an index as well.
        const PATIENCE: Duration = Duration::from_secs(3);
        /// A shorter break is part of the same work.
        const BREAK: Duration = Duration::from_secs(1);
        /// Of each period, only the first part is used for that.
        const PERIOD: u128 = 400;
        const USED: u128 = 100;
        const LOOK: Duration = Duration::from_secs(10);
        let others = self.others.map(|at| at.elapsed());
        let times = [idle, others].into_iter().flatten();
        let quiet_for = times.fold(quiet_for, Duration::min);
        if quiet_for >= BREAK {
            self.waiting = None;
        }
        if quiet_for < QUIET {
            let waiting = self.waiting.get_or_insert_with(Instant::now).elapsed();
            let used = waiting.as_millis() % PERIOD < USED;
            return usize::from(waiting >= PATIENCE && used);
        }
        let known = self.battery.filter(|(_, at)| at.elapsed() < LOOK);
        let (battery, _) = *self
            .battery
            .insert(known.unwrap_or_else(|| (disk::on_battery(), Instant::now())));
        if battery { 1 } else { share() }
    }
}

/// What the thread does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Reads everything.
    Read,
    /// The same, as if nothing was known yet.
    Rebuild,
    /// Waits for changes.
    Follow,
    /// Waits until the folder can be reached.
    Retry,
    Paused,
    Stop,
}

struct Worker {
    setup: Setup,
    /// Those of the setup, and where links lead: see [`Excluded::resolved`].
    excluded: Excluded,
    store: Arc<RwLock<Store>>,
    state: Arc<Mutex<State>>,
    messages: Receiver<Message>,
    /// For the watch.
    sender: Sender<Message>,
    watch: Option<Watch>,
    /// Everything was read at least once, possibly before the application was started.
    complete: bool,
    rebuilding: bool,
    /// See [`disk::identity`].
    identity: Option<(u64, u64)>,
    /// Nobody waits for the thread any more, and another one may use the file.
    abandoned: Arc<AtomicBool>,
    /// Differs from what is saved.
    unsaved: bool,
    saved_at: Instant,
    told_at: Option<Instant>,
    /// When everything is to be read again.
    check_at: Option<Instant>,
    /// When everything was read the last time.
    read_at: Option<Instant>,
}

impl Location {
    pub fn start(setup: Setup) -> std::io::Result<Self> {
        let (messages, receiver) = channel();
        let (path, excluded) = (setup.path.clone(), setup.excluded.clone());
        let store = Arc::new(RwLock::new(Store::new(&path)));
        let state = Arc::new(Mutex::new(State::new()));
        let abandoned = Arc::new(AtomicBool::new(false));
        let (alive, ended) = channel();
        let worker = Worker {
            setup,
            store: store.clone(),
            state: state.clone(),
            excluded: Excluded::default(),
            messages: receiver,
            sender: messages.clone(),
            watch: None,
            complete: false,
            rebuilding: false,
            identity: None,
            abandoned: abandoned.clone(),
            unsaved: false,
            saved_at: Instant::now(),
            told_at: None,
            check_at: None,
            read_at: None,
        };
        std::thread::Builder::new()
            .name("search-index".into())
            .spawn(move || {
                worker.run();
                drop::<Sender<()>>(alive);
            })?;
        Ok(Self {
            store,
            path,
            excluded,
            state,
            messages,
            ended: Mutex::new(ended),
            abandoned,
        })
    }

    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }

    pub fn source(&self) -> Source {
        Source {
            store: self.store.clone(),
            state: self.state.clone(),
        }
    }

    pub fn pause(&self, paused: bool) {
        let _ = self.messages.send(Message::Pause(paused));
    }

    /// Reads everything again. What is known can be searched meanwhile.
    pub fn rebuild(&self) {
        let _ = self.messages.send(Message::Rebuild);
    }

    /// Asks the thread to end. Dropping the location waits for that.
    pub fn stop(&self) {
        let _ = self.messages.send(Message::Stop);
    }
}

impl Drop for Location {
    fn drop(&mut self) {
        /// A server that does not answer must not hold up the end of the application.
        const PATIENCE: Duration = Duration::from_secs(2);
        self.stop();
        let ended = lock(&self.ended).recv_timeout(PATIENCE);
        if ended == Err(RecvTimeoutError::Timeout) {
            self.abandoned.store(true, Ordering::Relaxed);
        }
    }
}

/// Whether the user no longer excludes something that was left out.
fn is_missing(store: &Store, excluded: &Excluded) -> bool {
    let mut left_out = store.left_out.iter();
    left_out.any(|folder| !excluded.contains(folder))
}

/// Removes the names of excluded folders. Whether there were any.
fn remove_excluded(store: &mut Store, excluded: &Excluded) -> bool {
    let mut removed = false;
    for folder in &excluded.0 {
        if let Some(id) = store.find(folder).filter(|&id| id != ROOT) {
            store.remove(id);
            store.chosen = None;
            removed = true;
        }
        if covers(store.root(), folder) && !store.left_out.contains(folder) {
            store.left_out.push(folder.clone());
        }
    }
    store.settle();
    removed
}

fn now_ms() -> TimestampMs {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as TimestampMs)
}

/// Splits a relative path into its folder and its name.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once(MAIN_SEPARATOR).unwrap_or(("", path))
}

fn processors() -> usize {
    std::thread::available_parallelism().map_or(4, Into::into)
}

/// How many threads may read while the user does nothing. Not everything that keeps a window busy
/// is known here.
pub fn share() -> usize {
    (processors() / 4).max(1)
}

/// How a location is read of which nothing is known yet.
pub fn first_effort() -> Effort {
    Effort {
        // The threads mostly wait for the drive.
        threads: processors().div_ceil(2).clamp(4, 8),
        quiet: Some(Quiet::Processor),
    }
}

impl Worker {
    fn run(mut self) {
        let mut step = self.begin();
        loop {
            step = match step {
                Step::Read => self.read(),
                Step::Rebuild => {
                    self.rebuilding = true;
                    self.setup.paused = false;
                    Step::Read
                }
                Step::Follow => self.follow(),
                Step::Retry => {
                    self.watch = None;
                    let until = Instant::now() + self.setup.times.retry;
                    self.wait(Some(until)).unwrap_or(Step::Read)
                }
                Step::Paused => {
                    self.watch = None;
                    self.tell(match self.complete {
                        true => IndexState::Ready,
                        false => IndexState::Paused,
                    });
                    self.wait(None).unwrap_or(Step::Paused)
                }
                Step::Stop => break,
            }
        }
        self.watch = None;
        self.save();
    }

    /// Finds out what is excluded. False when that is everything.
    fn leave_out(&mut self) -> bool {
        let excluded = self.setup.excluded.resolved(&self.setup.path);
        let some = excluded.is_some();
        self.excluded = excluded.unwrap_or_default();
        some
    }

    /// Loads what is known, and leaves the first moments to the user.
    fn begin(&mut self) -> Step {
        const QUIET: Duration = Duration::from_secs(1);
        let began = Instant::now();
        if !self.load() {
            return Step::Read;
        }
        if self.setup.paused {
            // Links may lead somewhere else than before.
            return match self.choose() {
                true => Step::Paused,
                false => Step::Read,
            };
        }
        let delay = self.setup.delay;
        while began.elapsed() < delay
            || began.elapsed() < delay * 5 && (self.setup.quiet_for)() < QUIET
        {
            if let Some(step) = self.wait(Some(Instant::now() + delay / 20)) {
                return step;
            }
        }
        Step::Read
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, Store> {
        self.store.write().unwrap_or_else(|e| e.into_inner())
    }

    fn find(&self, path: &str) -> Option<u32> {
        let store = self.store.read().unwrap_or_else(|e| e.into_inner());
        let mut names = path.split(MAIN_SEPARATOR).filter(|name| !name.is_empty());
        names.try_fold(ROOT, |folder, name| store.child(folder, name))
    }

    fn tell(&mut self, state: IndexState) {
        self.tell_progress(state, None);
    }

    fn tell_reading(&mut self, progress: &Progress) {
        let state = match (self.complete, self.rebuilding) {
            (false, _) => IndexState::Building,
            (true, true) => IndexState::Rebuilding,
            (true, false) => IndexState::Updating,
        };
        self.tell_progress(state, Some(progress.done.min(1.0)));
    }

    fn tell_progress(&mut self, state: IndexState, progress: Option<f64>) {
        let store = self.store.read().unwrap_or_else(|e| e.into_inner());
        let items = store.len() as u32;
        drop(store);
        let mut known = lock(&self.state);
        let new = known.state != state;
        if !new && known.items == items && known.progress == progress {
            return;
        }
        known.state = state;
        known.items = items;
        known.progress = progress;
        drop(known);
        let pause = match state {
            IndexState::Building | IndexState::Rebuilding | IndexState::Updating => {
                Duration::from_millis(500)
            }
            _ => Duration::from_secs(5),
        };
        if new || self.told_at.is_none_or(|at| at.elapsed() >= pause) {
            self.told_at = Some(Instant::now());
            (self.setup.changed)();
        }
    }

    /// What a message leads to. Changes are not followed here.
    fn step_after(&mut self, message: Message) -> Option<Step> {
        match message {
            Message::Change(_) => None,
            Message::Pause(paused) if paused == self.setup.paused => None,
            Message::Pause(paused) => {
                self.setup.paused = paused;
                Some(if paused { Step::Paused } else { Step::Read })
            }
            Message::Rebuild => Some(Step::Rebuild),
            Message::Stop => Some(Step::Stop),
        }
    }

    /// Waits for a message that asks for something else. `None` when the time is over.
    fn wait(&mut self, until: Option<Instant>) -> Option<Step> {
        loop {
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            let message = match left {
                Some(left) => self.messages.recv_timeout(left).ok()?,
                None => match self.messages.recv() {
                    Ok(message) => message,
                    Err(_) => return Some(Step::Stop),
                },
            };
            if let Some(step) = self.step_after(message) {
                return Some(step);
            }
        }
    }

    fn effort(&self) -> Effort {
        if disk::on_battery() {
            return Effort {
                threads: 1,
                quiet: Some(Quiet::ProcessorAndDisk),
            };
        }
        // The user waits for the first reading.
        if !self.complete || self.rebuilding {
            return first_effort();
        }
        Effort {
            threads: 2,
            quiet: Some(Quiet::Processor),
        }
    }

    /// Starts to watch the folder, unless it is watched or cannot be.
    fn watch(&mut self) {
        let mut check = None;
        if self.watch.is_none() {
            let sender = self.sender.clone();
            let started = disk::can_watch(&self.setup.path).then(|| {
                Watch::start(&self.setup.path, move |change| {
                    let _ = sender.send(Message::Change(change));
                })
            });
            self.watch = started.and_then(Result::ok);
            if self.watch.is_none() {
                check = Some(self.setup.times.check);
            }
        }
        lock(&self.state).check = check;
    }

    /// Takes the messages that have arrived.
    fn listen(&mut self, heard: &mut Heard) {
        while let Ok(message) = self.messages.try_recv() {
            match message {
                Message::Change(Change::Lost) => heard.lost = true,
                Message::Change(Change::Ended) => {
                    self.watch = None;
                    heard.lost = true;
                }
                Message::Change(_) if heard.changes.len() >= MOST => heard.lost = true,
                Message::Change(change) => heard.changes.push(change),
                message => heard.next = self.step_after(message).or(heard.next),
            }
        }
    }

    /// Reads folders and listens meanwhile. When something else is to be done, the folders are
    /// not read to the end. The changes have to be looked at again.
    fn crawl(&mut self, jobs: Vec<Job>, effort: Effort, whole: bool) -> (Outcome, Heard) {
        let cancel = CancelToken::new();
        let mut heard = Heard::default();
        let mut pace = Pace::default();
        // So many have been looked at.
        let mut done = 0;
        let mut look_at = Instant::now() + self.setup.times.gather;
        let (store, excluded) = (self.store.clone(), self.excluded.clone());
        let between = |progress: &Progress, reading: &mut Reading| {
            self.listen(&mut heard);
            if heard.next.is_some() {
                cancel.cancel();
            } else if look_at <= Instant::now() && done < heard.changes.len() {
                // Now, because reading may take a while, and once more at the end, because a
                // folder may have been read before the change and be entered after it.
                let end = heard.changes.len().min(done + PART);
                self.look_at(&heard.changes[done..end], Some(reading));
                done = end;
                if done == heard.changes.len() {
                    look_at = Instant::now() + self.setup.times.gather;
                }
            }
            if whole {
                self.tell_reading(progress);
            }
            pace.look(Instant::now(), disk::work);
            let readers = pace.readers((self.setup.quiet_for)(), disk::idle_in_front());
            // Few folders are read so soon that nobody has to wait for them.
            if whole { readers } else { readers.max(1) }
        };
        let outcome = crawl(&store, jobs, effort, &excluded, &cancel, between);
        (outcome, heard)
    }

    /// Finds out what is excluded now, removes it, and whether something else is missing. False
    /// when everything is excluded.
    fn choose(&mut self) -> bool {
        if !self.leave_out() {
            return false;
        }
        let mut store = self.store.write().unwrap_or_else(|e| e.into_inner());
        self.complete &= !is_missing(&store, &self.excluded);
        let removed = remove_excluded(&mut store, &self.excluded);
        if self.complete {
            store.chosen = Some(self.setup.excluded.0.clone());
        } else if !store.left_out.contains(&self.setup.path) {
            // For the next start, should the file be saved before everything was read.
            store.left_out.push(self.setup.path.clone());
        }
        if removed {
            store.compact();
            drop(store);
            // The names go from the file too.
            let _ = self.save_to_file();
        }
        true
    }

    /// For a location that is excluded with everything in it.
    fn show_nothing(&mut self) -> Step {
        let mut store = Store::new(&self.setup.path);
        store.left_out.push(self.setup.path.clone());
        store.chosen = Some(self.setup.excluded.0.clone());
        *self.write() = store;
        (self.watch, self.complete, self.unsaved) = (None, true, true);
        self.save();
        self.tell(IndexState::Ready);
        loop {
            // A link may lead somewhere else later.
            let until = Instant::now() + self.setup.times.check;
            match self.wait(Some(until)) {
                Some(Step::Paused) => {}
                Some(step) => return step,
                None if !self.choose() => {}
                None if self.setup.paused => return Step::Paused,
                None => return Step::Read,
            }
        }
    }

    /// Reads everything, and finds out what has changed since the last time.
    fn read(&mut self) -> Step {
        if !self.choose() {
            return self.show_nothing();
        }
        // First, so that nothing is missed that changes while the folders are read.
        self.watch();
        self.identity = disk::identity(&self.setup.path);
        let jobs = vec![Job::new(ROOT, self.setup.path.clone(), true)];
        let (outcome, heard) = self.crawl(jobs, self.effort(), true);
        if let Some(next) = heard.next {
            return next;
        }
        let step = self.finish(outcome);
        if step != Step::Follow {
            return step;
        }
        self.read_at = Some(Instant::now());
        let check = lock(&self.state).check;
        self.check_at = check
            .map(|check| if disk::on_battery() { check * 4 } else { check })
            .map(|after| Instant::now() + after);
        if heard.lost {
            self.lost();
        }
        let next = self.apply(heard.changes);
        if !self.setup.file.exists() {
            self.save();
        }
        next.unwrap_or(step)
    }

    /// Removes what is no longer there, if the folder itself still is.
    fn finish(&mut self, outcome: Outcome) -> Step {
        let root = disk::read_item(&self.setup.path, "", &mut Name::default());
        let error = root.err().map(|error| ErrorInfo::from_io(&error));
        if let Some(error) = outcome.error.or(error) {
            self.tell(match error.code {
                ErrorCode::AccessDenied | ErrorCode::NotAFolder => IndexState::Failed,
                _ => IndexState::Offline,
            });
            return Step::Retry;
        }
        let mut store = self.write();
        store.remove_unseen(&outcome.reading);
        store.settle();
        let left_out = self.excluded.0.iter();
        let left_out = left_out.filter(|folder| covers(&self.setup.path, folder));
        store.left_out = left_out.cloned().collect();
        store.chosen = Some(self.setup.excluded.0.clone());
        if store.is_sparse() {
            store.compact();
        } else if !self.complete || self.rebuilding {
            store.shrink();
        }
        drop(store);
        self.complete = true;
        self.rebuilding = false;
        self.unsaved = true;
        lock(&self.state).updated_ms = Some(now_ms());
        self.tell(IndexState::Ready);
        Step::Follow
    }

    /// Follows changes until something else is to be done.
    fn follow(&mut self) -> Step {
        let mut changes = vec![];
        let mut apply_at = None;
        // Windows does not say when the watched folder itself gets another name.
        let mut look_at = Instant::now() + self.setup.times.retry;
        loop {
            let save_at = self.unsaved.then(|| self.saved_at + self.setup.times.save);
            let times = [apply_at, self.check_at, save_at];
            let next = times.into_iter().flatten().fold(look_at, Instant::min);
            let left = next.saturating_duration_since(Instant::now());
            match self.messages.recv_timeout(left) {
                Ok(Message::Change(Change::Ended)) => {
                    self.watch = None;
                    return Step::Read;
                }
                Ok(Message::Change(Change::Lost)) => self.lost(),
                Ok(Message::Change(_)) if changes.len() >= MOST => self.lost(),
                Ok(Message::Change(change)) => {
                    changes.push(change);
                    apply_at = apply_at.or(Some(Instant::now() + self.setup.times.gather));
                }
                Ok(message) => {
                    if let Some(step) = self.step_after(message) {
                        return step;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Step::Stop,
            }
            let now = Instant::now();
            if self.check_at.is_some_and(|at| at <= now) {
                return Step::Read;
            }
            if look_at <= now {
                look_at = now + self.setup.times.retry;
                // Also when another folder has taken its place.
                if disk::identity(&self.setup.path) != self.identity {
                    self.watch = None;
                    return Step::Read;
                }
            }
            if apply_at.is_some_and(|at| at <= now) {
                apply_at = None;
                if let Some(step) = self.apply(std::mem::take(&mut changes)) {
                    return step;
                }
                lock(&self.state).updated_ms = Some(now_ms());
                self.tell(IndexState::Ready);
            }
            if save_at.is_some_and(|at| at <= now) {
                self.save();
            }
        }
    }

    /// Plans to read everything again: at once, but not again and again.
    fn lost(&mut self) {
        let earliest = self.read_at.map(|at| at + self.setup.times.retry);
        let at = earliest.map_or(Instant::now(), |at| at.max(Instant::now()));
        self.check_at = Some(self.check_at.map_or(at, |known| known.min(at)));
    }

    /// Brings what has changed up to date, and what changes meanwhile. Something else can be
    /// asked for before that ends; what was not read then is found when everything is read.
    fn apply(&mut self, mut changes: Vec<Change>) -> Option<Step> {
        while !changes.is_empty() {
            // Each folder is read once, however many of its items have changed.
            let mut folders = BTreeMap::<_, bool>::new();
            let mut heard = Heard::default();
            for part in changes.chunks(PART) {
                for job in self.look_at(part, None) {
                    *folders.entry(job.folder).or_default() |= job.deep;
                }
                self.listen(&mut heard);
                if heard.next.is_some() {
                    break;
                }
            }
            // A folder may have been moved or removed by a later change.
            let store = self.store.read().unwrap_or_else(|e| e.into_inner());
            let all_of = |id| folders.get(&id) == Some(&true);
            let jobs: Vec<Job> = folders
                .iter()
                .filter(|&(&id, _)| !store.is_gone(id) && !store.is_below(id, all_of))
                .map(|(&id, &deep)| Job::new(id, store.path(id), deep))
                .collect();
            drop(store);
            if !jobs.is_empty() && heard.next.is_none() {
                let (outcome, mut later) = self.crawl(jobs, self.effort(), false);
                self.write().remove_unseen(&outcome.reading);
                self.unsaved = true;
                heard.changes.append(&mut later.changes);
                heard.lost |= later.lost;
                heard.next = later.next;
            }
            let mut store = self.write();
            store.settle();
            if store.is_sparse() {
                store.compact();
            }
            drop(store);
            if heard.lost {
                self.lost();
            }
            if heard.next.is_some() {
                return heard.next;
            }
            changes = heard.changes;
        }
        None
    }

    /// Looks at the items that have changed. Only what is there now counts, because more may
    /// have happened since. `reading` is set while everything is read: what is missing then is
    /// left to a second call after that.
    /// Returns the folders that have to be read.
    fn look_at(&mut self, changes: &[Change], mut reading: Option<&mut Reading>) -> Vec<Job> {
        /// With more changes in one folder, all of it is read.
        const MOST: usize = 32;
        // The names in each folder, and whether what is below them has to be read again.
        let mut folders = BTreeMap::<&str, BTreeMap<&str, bool>>::new();
        let mut look = |path, replaced| {
            let (folder, name) = split(path);
            *folders.entry(folder).or_default().entry(name).or_default() |= replaced;
        };
        for change in changes {
            match change {
                Change::Touched(path) => look(path, false),
                // If something is there, it is another one.
                Change::Gone(path) => look(path, true),
                Change::Renamed { from, to } => {
                    // While everything is read, folders are looked for under their old names.
                    if reading.is_none() {
                        self.rename(from, to);
                    }
                    look(from, true);
                    // The old name may have been in use when it was read.
                    look(to, true);
                }
                Change::Lost | Change::Ended => {}
            }
        }
        let mut jobs = vec![];
        let mut scratch = Name::default();
        // Sorted, so that a new folder comes before what is in it.
        for (folder, names) in folders {
            // Otherwise it is new and will be read, is left out, or is gone.
            let Some(id) = self.find(folder) else {
                if reading.is_none()
                    && let Some(folder) = self.long(folder)
                    && let Some(id) = self.find(&folder)
                {
                    jobs.push(Job::new(id, join(&self.setup.path, &folder), false));
                }
                continue;
            };
            let path = match folder {
                "" => self.setup.path.clone(),
                folder => join(&self.setup.path, folder),
            };
            let mut whole = names.len() > MOST && reading.is_none();
            for (name, replaced) in names {
                if whole && !replaced {
                    continue;
                }
                let found = (id, &*path);
                whole |= !self.look(found, name, replaced, &mut jobs, &mut reading, &mut scratch);
            }
            if whole {
                jobs.push(Job::new(id, path, false));
            }
        }
        jobs
    }

    /// The usual names of a folder that is there under short ones, as in `PROGRA~1`.
    fn long(&self, folder: &str) -> Option<String> {
        if !folder.contains('~') || self.excluded.contains(&join(&self.setup.path, folder)) {
            return None;
        }
        let there = disk::real(&join(&self.setup.path, folder))?;
        let long = below(&disk::real(&self.setup.path)?, &there)?.to_owned();
        (long != folder).then_some(long)
    }

    /// Moves an entry with everything below it.
    fn rename(&mut self, from: &str, to: &str) {
        let (folder, name) = split(to);
        let (Some(id), Some(parent)) = (self.find(from), self.find(folder)) else {
            return;
        };
        let mut store = self.write();
        // Something else is there: what is known is out of date.
        if store.child(parent, name).is_none_or(|known| known == id)
            && !self.excluded.is_start(&join(&store.path(parent), name))
        {
            store.rename(id, parent, name);
        }
    }

    /// Brings one item up to date. False when its folder has to be read.
    fn look(
        &mut self,
        (folder, path): (u32, &str),
        name: &str,
        replaced: bool,
        jobs: &mut Vec<Job>,
        reading: &mut Option<&mut Reading>,
        scratch: &mut Name,
    ) -> bool {
        let path = join(path, name);
        if name.is_empty() || self.excluded.is_start(&path) {
            return true;
        }
        let found = disk::read_item(&path, name, scratch);
        let store = self.store.clone();
        let mut store = store.write().unwrap_or_else(|e| e.into_inner());
        let known = store.child(folder, name);
        match found {
            Ok(found) => {
                match known {
                    // The same item under a name that it no longer has.
                    Some(id) if store.name(id) != name => return false,
                    // Possibly a short name, as in `PROGRA~1`.
                    None if name.contains('~') => return false,
                    None if found.folder && reading.is_some() => return true,
                    // Its folder may have been read before it came back.
                    Some(id)
                        if found.folder
                            && reading.as_ref().is_some_and(|now| !now.seen.contains(id)) =>
                    {
                        return true;
                    }
                    _ => {}
                }
                let put = store.put(folder, &found);
                if let Some(reading) = reading {
                    reading.seen.insert(put.id);
                }
                if (put.new || replaced) && found.folder && found.flags & flags::LINK == 0 {
                    jobs.push(Job::new(put.id, path, true));
                }
                self.unsaved = true;
            }
            Err(error) => {
                // The folder may have become a file.
                let gone = [ErrorCode::NotFound, ErrorCode::NotAFolder];
                if let Some(id) = known.filter(|&id| store.name(id) == name)
                    && gone.contains(&ErrorInfo::from_io(&error).code)
                {
                    store.remove(id);
                    self.unsaved = true;
                }
            }
        }
        true
    }

    /// Makes what was saved available. False when the user excluded all of it.
    fn load(&mut self) -> bool {
        let store = File::open(&self.setup.file).and_then(|file| {
            let length = file.metadata()?.len();
            Store::read(&mut BufReader::with_capacity(1 << 16, file), length)
        });
        // Damaged, or of another version: everything is read again.
        let store = store
            .ok()
            .filter(|store| same_name(store.root(), &self.setup.path));
        // With the same choice nothing is in it that the user excluded. Finding out where links
        // lead now can take long, for example when a drive has to start.
        let same = store
            .as_ref()
            .is_some_and(|store| store.chosen.as_ref() == Some(&self.setup.excluded.0));
        if !same && !self.leave_out() {
            return false;
        }
        let Some(mut store) = store else {
            return true;
        };
        self.complete = same || !is_missing(&store, &self.excluded);
        // Before anybody can search it.
        let removed = !same && remove_excluded(&mut store, &self.excluded);
        if self.complete {
            store.chosen = Some(self.setup.excluded.0.clone());
        }
        if removed {
            store.compact();
        }
        let known = std::mem::replace(&mut *self.write(), store);
        drop(known);
        if removed {
            // At once, although everything is read again soon: the names go from the file too.
            let _ = self.save_to_file();
        }
        self.tell(match self.complete {
            true => IndexState::Ready,
            false => IndexState::NotIndexed,
        });
        true
    }

    fn save(&mut self) {
        if !std::mem::take(&mut self.unsaved) || !self.complete {
            return;
        }
        self.saved_at = Instant::now();
        // The names of other folders are left as they are: without a file, all is read again.
        let _ = self.save_to_file();
    }

    fn save_to_file(&self) -> std::io::Result<()> {
        if self.abandoned.load(Ordering::Relaxed) {
            return Ok(());
        }
        let file = &self.setup.file;
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = file.with_extension("new");
        let mut writer = BufWriter::with_capacity(1 << 16, File::create(&new)?);
        let store = self.store.read().unwrap_or_else(|e| e.into_inner());
        store.write(&mut writer)?;
        drop(store);
        writer.flush()?;
        drop(writer);
        if self.abandoned.load(Ordering::Relaxed) {
            return Ok(());
        }
        std::fs::rename(new, file)
    }
}

#[cfg(test)]
mod tests;
