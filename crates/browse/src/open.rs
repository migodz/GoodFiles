//! One open listing: what it shows, and how that follows the disk.

use crate::cache::{self, Cache};
use crate::changes::Changes;
use crate::folder::{self, Folder, Updated};
use crate::place::Place;
use crate::read::Identity;
use crate::schedule::{Next, Schedule};
use crate::sort;
use crate::tags::Tags;
use crate::watch::{Listener, Source};
use crate::{is_in, lock, read};
use gf_contracts::browse::{ListingGroups, ListingProgress, ListingSource, PathParams, ViewSpec};
use gf_contracts::library::{GetFolderRecords, GetTags};
use gf_contracts::{
    Empty, ErrorCode, ErrorInfo, ListingId, TimestampMs, listing, path_from_text, path_text,
};
use gf_runtime::{CancelToken, Context, Pool, Result, WindowId, perf};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// The shortest time between two looks at a folder, or at tags, that keep changing.
pub const PAUSE: Duration = Duration::from_millis(200);

/// What all listings share.
#[derive(Clone)]
pub struct Services {
    pub source: Arc<dyn Source>,
    /// Time between two checks of a folder: whether it is still there, and whether anything has
    /// changed when not all changes are reported.
    pub check: Duration,
    pub schedule: Schedule,
    /// Nothing is stored without it.
    pub cache: Option<Arc<Cache>>,
    /// For work that no request waits for.
    pub background: Pool,
}

pub struct Open {
    id: ListingId,
    pub window: WindowId,
    path: PathBuf,
    /// As it was when the drive was last there.
    place: Mutex<Place>,
    services: Services,
    listener: Listener,
    watch: Mutex<Option<Watch>>,
    /// Held while the folder is read, so that an older reading cannot replace a newer one.
    pub reading: Mutex<Reading>,
    /// Cancelled when the listing is closed; a reading ends then.
    pub closed: CancelToken,
    pub views: Views,
    asking: Mutex<Asking>,
    /// Held while frames are sent, so that they leave in the order of their revisions.
    pub shown: Mutex<Shown>,
}

struct Watch {
    /// The folder that is watched, wherever it is by now.
    folder: Option<Identity>,
    /// Ends the reports when it is dropped.
    _reports: Box<dyn Send>,
}

/// About the readings so far.
#[derive(Default)]
pub struct Reading {
    /// When the last one that a request asked for began, and what it answered.
    last: Option<(f64, Result<()>)>,
    /// Number of times in a row that the folder could not be read.
    failures: u32,
    /// Of the last whole reading: when it ended, how long it took, and when the folder had
    /// been changed.
    ended: Option<Instant>,
    took: Duration,
    modified: Option<SystemTime>,
    /// When the contents were stored for the time without a connection.
    stored: Option<Instant>,
}

pub struct Shown {
    view: ViewSpec,
    revision: u32,
    pub folder: Folder,
    /// They stay when they are out of date, so that no view waits for the next ones.
    tags: Tags,
    /// See [`parts`].
    parts: Vec<Range<u32>>,
    /// When the rows were last known to be current.
    current_ms: TimestampMs,
    /// They are not stored yet as they are now.
    unsaved: bool,
    /// The user is not logged in. The folder is not read again until a refresh: every attempt
    /// can bring the account closer to being locked.
    refused: bool,
    /// What the window was told: that there is no connection, and why the rows are not current.
    disconnected: bool,
    error: Option<ErrorCode>,
}

impl Shown {
    /// Takes over a folder in which nothing is known by a number yet.
    fn set_folder(&mut self, folder: Folder) -> Updated {
        self.folder = folder;
        Updated {
            entries: self.folder.entries().map(|entry| entry as u32).collect(),
            ..Updated::default()
        }
    }
}

/// About the requests for another view, which run one after another.
#[derive(Default)]
pub struct Views {
    pub arrived: AtomicU32,
    begun: AtomicU32,
    /// Ends the sorting that runs, also when the listing is closed.
    pub sorting: Mutex<CancelToken>,
}

/// About the questions to the library. Locked for moments only, also while `shown` is.
#[derive(Default)]
struct Asking {
    /// Number of the last question.
    last: u32,
    /// The one whose answer is in use, 0 for none.
    used: u32,
    /// The first one whose answer is not out of date.
    current: u32,
    /// See [`Open::follow_tags`].
    following: bool,
}

impl Asking {
    /// No answer until now counts any more. Returns the number of the next question.
    fn forget(&mut self) -> u32 {
        self.current = self.last + 1;
        self.current
    }
}

impl Open {
    pub fn new(
        id: ListingId,
        window: WindowId,
        path: PathBuf,
        view: ViewSpec,
        services: Services,
    ) -> Self {
        Self {
            id,
            window,
            place: Mutex::new(Place::Missing),
            path,
            listener: Listener {
                listing: id,
                changes: Arc::default(),
                schedule: services.schedule.clone(),
            },
            services,
            watch: Mutex::default(),
            reading: Mutex::default(),
            closed: CancelToken::new(),
            views: Views::default(),
            asking: Mutex::default(),
            shown: Mutex::new(Shown {
                view,
                revision: 0,
                folder: Folder::default(),
                tags: Tags::default(),
                parts: vec![],
                current_ms: 0,
                unsaved: false,
                refused: false,
                disconnected: false,
                error: None,
            }),
        }
    }

    fn place(&self) -> Place {
        *lock(&self.place)
    }

    pub fn is_network(&self) -> bool {
        self.place() == Place::Network
    }

    /// Shows the folder for the first time. When it cannot be reached or does not answer, its
    /// stored contents are shown, and the answer is when they were read; the folder itself
    /// follows as soon as it is there. Ends when the listing is closed, although the disk may
    /// hold up a thread for longer.
    pub fn start(self: &Arc<Self>, context: &Context) -> Result<Option<TimestampMs>> {
        const LOOK: Duration = Duration::from_millis(20);
        let (send, answer) = mpsc::channel();
        let (open, asked) = (self.clone(), context.clone());
        self.services.background.run(move || {
            let _ = send.send(open.refresh(&asked));
        });
        let patience = Instant::now() + self.services.check / 5;
        let mut stored = false;
        loop {
            match answer.recv_timeout(LOOK) {
                Ok(Ok(())) => return Ok(None),
                Ok(Err(error)) => {
                    let away = matches!(error.code, ErrorCode::Offline | ErrorCode::Unauthorized);
                    let Some(read_at) = away.then(|| self.show_stored(context)).flatten() else {
                        return Err(error);
                    };
                    self.tell(context, &mut lock(&self.shown), &error, false);
                    return Ok(Some(read_at));
                }
                Err(RecvTimeoutError::Disconnected) => return Err(ErrorCode::Internal.into()),
                Err(RecvTimeoutError::Timeout) => {
                    self.closed.check()?;
                    if Instant::now() > patience && !std::mem::replace(&mut stored, true) {
                        let shown = self.show_stored(context);
                        if shown.is_some() {
                            return Ok(shown);
                        }
                    }
                }
            }
        }
    }

    /// Why the folder could not be read. Can take long when its drive does not answer.
    fn explain(&self, error: &std::io::Error) -> ErrorInfo {
        let mut info = ErrorInfo::from_io(error).at(path_text(&self.path));
        if error.raw_os_error().is_some_and(read::is_login) {
            info.code = ErrorCode::Unauthorized;
        }
        if matches!(
            info.code,
            ErrorCode::Offline | ErrorCode::Unauthorized | ErrorCode::AccessDenied
        ) {
            return info;
        }
        let source = &self.services.source;
        // File systems report both in different ways.
        if self.path.is_file() {
            info.code = ErrorCode::NotAFolder;
        } else if (self.place() != Place::Local || source.place(&self.path) == Place::Missing)
            && !source.is_connected(&self.path)
        {
            info.code = ErrorCode::Offline;
        }
        info
    }

    /// Nothing when the folder has been read meanwhile, or never before.
    pub fn show_stored(&self, context: &Context) -> Option<TimestampMs> {
        let stored = self.services.cache.as_ref()?.read(&self.path)?;
        let mut shown = self.with_tags(context, None, false);
        if shown.revision > 0 || self.closed.is_cancelled() {
            return None;
        }
        {
            let mut place = lock(&self.place);
            match *place {
                // The letter belongs to another drive now.
                Place::Local => return None,
                Place::Missing => *place = stored.place,
                Place::Removable | Place::Network => {}
            }
        }
        let Updated { entries, .. } = shown.set_folder(stored.folder);
        shown.tags.forget_entries();
        shown.current_ms = stored.read_at;
        shown.disconnected = true;
        self.send(context, &mut shown, &entries);
        Some(stored.read_at)
    }

    /// Stores the contents, if they are worth it and have changed.
    pub fn store(&self) {
        let Some(cache) = &self.services.cache else {
            return;
        };
        let stored = {
            let mut shown = lock(&self.shown);
            if !std::mem::take(&mut shown.unsaved) {
                return;
            }
            cache::encode(&self.path, shown.current_ms, self.place(), &shown.folder)
        };
        if let Some(stored) = stored {
            // When that fails there is nothing to show without a connection, as before.
            let _ = cache.write(&self.path, &stored);
        }
    }

    /// Time until the contents are to be stored: soon at first, then once a minute.
    fn store_after(&self, reading: &Reading) -> Option<Duration> {
        let wait = |stored: Instant| (self.services.check * 12).saturating_sub(stored.elapsed());
        let unsaved = lock(&self.shown).unsaved;
        unsaved.then(|| reading.stored.map_or(Duration::ZERO, wait))
    }

    pub fn path_of(&self, entry: u32) -> Option<PathBuf> {
        Some(self.path.join(lock(&self.shown).folder.name(entry)?))
    }

    /// Ends all work for the listing, and lets go of the folder.
    pub fn close(self: &Arc<Self>) {
        self.closed.cancel();
        lock(&self.views.sorting).cancel();
        self.listener.schedule.remove(self.id);
        let open = self.clone();
        // A drive that does not answer can hold this up, and the thread of the window does not
        // wait for that.
        self.services.background.run(move || {
            open.unwatch();
            open.store();
        });
    }

    pub fn contains(&self, item: &Path) -> bool {
        is_in(item, &self.path)
    }

    /// Shows the folder as it is now. A reading that began after the request arrived answers
    /// it as well, so of many refreshes one runs and one more follows for all that wait.
    pub fn refresh(&self, context: &Context) -> Result<()> {
        let mut reading = lock(&self.reading);
        if let Some((began_ms, result)) = &reading.last
            && *began_ms > context.arrived_ms()
        {
            return result.clone();
        }
        let began_ms = perf::now_ms();
        let result = self.read(context, &mut reading, &self.take_changes(), true);
        reading.last = Some((began_ms, result.clone()));
        if let Some(again) = self.next(&reading) {
            self.listener.schedule.after(self.id, again);
        }
        result
    }

    /// An operation of this application has finished with these items; `None` stands for the
    /// place that an item came from or went to when there is none. Tells folders that are not
    /// watched, so that their next check does not have to find it.
    pub fn operated(&self, moves: &[(Option<PathBuf>, Option<PathBuf>)]) {
        if self.is_watched() {
            return;
        }
        let here = |path: &Option<PathBuf>| {
            let path = path.as_ref().filter(|path| self.contains(path))?;
            Some(folder::units(path.file_name()?))
        };
        let (mut renamed, mut touched) = (vec![], vec![]);
        for (from, to) in moves {
            match (here(from), here(to)) {
                (Some(from), Some(to)) => renamed.push((from, to)),
                (Some(name), None) | (None, Some(name)) => touched.push(name),
                (None, None) => {}
            }
        }
        if renamed.is_empty() && touched.is_empty() {
            return;
        }
        self.listener.tell(|changes| {
            changes.rename_at_once(&renamed);
            touched.iter().for_each(|name| changes.touch(name));
        });
    }

    /// Looks at what has changed since the last time. Nothing when the listing is closed.
    pub fn follow(&self, context: &Context) -> Option<Next> {
        let mut reading = lock(&self.reading);
        if self.closed.is_cancelled() {
            return None;
        }
        let now = Instant::now();
        // All at once and before anything else: what is reported from here on is left for the
        // next time.
        let changes = {
            let mut changes = lock(&self.listener.changes);
            if let Some(until) = changes.not_before.filter(|until| *until > now) {
                return Some(Next {
                    pause: PAUSE,
                    again: Some(until - now),
                });
            }
            std::mem::take(&mut *changes)
        };
        if lock(&self.shown).refused {
            return Some(Next {
                pause: PAUSE,
                again: None,
            });
        }
        let gone = self.is_gone();
        if gone {
            self.unwatch();
        }
        let whole = gone || changes.lost || changes.all || reading.failures > 0;
        let result = if whole || self.must_check(&reading) {
            self.read(context, &mut reading, &changes, false)
        } else {
            self.look(context, &mut reading, &changes)
        };
        if self.closed.is_cancelled() {
            return None;
        }
        if result.is_ok() {
            lock(&self.shown).current_ms = now_ms();
        }
        if self.store_after(&reading) == Some(Duration::ZERO) {
            self.store();
            reading.stored = Some(Instant::now());
        }
        Some(Next {
            // A folder that takes long to read and changes all the time leaves room for others.
            pause: (now.elapsed() * 2).max(PAUSE),
            again: self.next(&reading),
        })
    }

    /// `answered` when the window learns about the error in another way.
    fn failed(
        &self,
        context: &Context,
        reading: &mut Reading,
        shown: &mut Shown,
        error: &ErrorInfo,
        answered: bool,
    ) {
        reading.failures += 1;
        if error.code == ErrorCode::Unauthorized {
            shown.refused = true;
        }
        self.tell(context, shown, error, answered);
    }

    /// Tells the window that its rows are not current, once for each reason.
    fn tell(&self, context: &Context, shown: &mut Shown, error: &ErrorInfo, answered: bool) {
        if shown.revision == 0 {
            // The answer to `browse.open` tells.
            return;
        }
        let offline = error.code == ErrorCode::Offline;
        if self.place() != Place::Local && (offline || error.code == ErrorCode::Unauthorized) {
            if !std::mem::replace(&mut shown.disconnected, true) {
                context.emit_to_window(ListingSource {
                    listing: self.id,
                    cached_at_ms: Some(shown.current_ms),
                });
            }
            if offline {
                // That says it all.
                return;
            }
        }
        if shown.error.replace(error.code) != Some(error.code) && !answered {
            self.progress(context, shown.folder.len(), Some(error.clone()));
        }
    }

    fn tell_current(&self, context: &Context, shown: &mut Shown) {
        shown.refused = false;
        shown.current_ms = now_ms();
        if std::mem::take(&mut shown.disconnected) {
            context.emit_to_window(ListingSource {
                listing: self.id,
                cached_at_ms: None,
            });
        }
        if shown.error.take().is_some() {
            self.progress(context, shown.folder.len(), None);
        }
    }

    fn progress(&self, context: &Context, loaded: usize, error: Option<ErrorInfo>) {
        context.emit_to_window(ListingProgress {
            listing: self.id,
            loaded: loaded as u32,
            total: None,
            complete: error.is_none(),
            error,
        });
    }

    /// Whether everything that happens is reported.
    fn is_watched(&self) -> bool {
        !self.is_network() && lock(&self.watch).is_some()
    }

    /// Whether the path no longer leads to the folder that is watched. Windows does not report
    /// that a folder itself is moved, for example to the recycle bin.
    fn is_gone(&self) -> bool {
        let watched = lock(&self.watch).as_ref().and_then(|watch| watch.folder);
        watched.is_some_and(|folder| read::identity(&self.path) != Some(folder))
    }

    /// Time until the folder is looked at although nothing was reported.
    fn next(&self, reading: &Reading) -> Option<Duration> {
        if lock(&self.shown).refused {
            return None;
        }
        let check = self.services.check;
        let look = match reading.failures {
            0 => check,
            // More and more rarely, up to half a minute.
            failures => check * (1 << failures.min(6)) / 10,
        };
        Some(self.store_after(reading).unwrap_or(look).min(look))
    }

    /// Whether the folder differs from the last reading, or that was long ago. Files that are
    /// written to do not change the time of their folder.
    fn must_check(&self, reading: &Reading) -> bool {
        let limit = (self.services.check * 12).max(reading.took * 20);
        !self.is_watched()
            && (reading.ended.is_none_or(|ended| ended.elapsed() > limit)
                || self.modified() != reading.modified)
    }

    fn modified(&self) -> Option<SystemTime> {
        std::fs::metadata(&self.path).ok()?.modified().ok()
    }

    /// Watches the folder unless it does. Without that it is checked from time to time.
    fn watch(&self) {
        if lock(&self.watch).is_some() {
            return;
        }
        // Before watching: when the folder is exchanged in between, the next check finds out.
        let folder = (!self.is_network()).then(|| read::identity(&self.path));
        let source = &self.services.source;
        let reports = source.watch(&self.path, self.listener.clone());
        *lock(&self.watch) = reports.ok().map(|reports| Watch {
            folder: folder.flatten(),
            _reports: reports,
        });
        if self.closed.is_cancelled() {
            self.unwatch();
        }
    }

    fn unwatch(&self) {
        // Not dropped while it is locked: that can wait for reports that arrive now.
        let watch = lock(&self.watch).take();
        drop(watch);
    }

    fn take_changes(&self) -> Changes {
        std::mem::take(&mut *lock(&self.listener.changes))
    }

    /// Reads the whole folder. `changes` were reported until now, so that this reading sees
    /// them; they only tell which items were renamed. With `answer` the interface waits for the
    /// order even when nothing has changed.
    fn read(
        &self,
        context: &Context,
        reading: &mut Reading,
        changes: &Changes,
        answer: bool,
    ) -> Result<()> {
        if changes.lost {
            self.unwatch();
        }
        let source = &self.services.source;
        // Another drive can have the letter by now.
        let place = source.place(&self.path);
        if place != Place::Missing {
            *lock(&self.place) = place;
        }
        // Before reading, so that nothing is missed in between.
        self.watch();
        let began = Instant::now();
        let modified = (!self.is_watched()).then(|| self.modified()).flatten();
        // More can happen at what counts as the same time. Then the next check reads again.
        let modified = modified.filter(|&time| !is_now(time));
        let found = {
            let _span = perf::span("browse:read");
            source.read(&self.path, &self.closed)
        };
        self.closed.check()?;
        let found = found.map_err(|e| {
            // What is watched is not what the path stands for any more.
            self.unwatch();
            let error = self.explain(&e);
            self.failed(context, reading, &mut lock(&self.shown), &error, answer);
            error
        })?;
        *reading = Reading {
            last: reading.last.take(),
            failures: 0,
            ended: Some(Instant::now()),
            took: began.elapsed(),
            modified,
            stored: reading.stored,
        };
        let mut shown = self.with_tags(context, None, answer);
        self.show(context, &mut shown, found, changes, answer, true);
        self.tell_current(context, &mut shown);
        drop(shown);
        self.closed.check()
    }

    /// Looks only at the items that something was reported about.
    fn look(&self, context: &Context, reading: &mut Reading, changes: &Changes) -> Result<()> {
        if changes.names.is_empty() {
            return Ok(());
        }
        let found = {
            let _span = perf::span("browse:look");
            read::items(&self.path, &changes.names, &self.closed)
        };
        let short = |found: &Folder| {
            let known = found.entries().map(|entry| found.units(entry));
            let known: HashSet<_> = known.collect();
            let mut missing = changes
                .names
                .iter()
                .filter(|name| !known.contains(&name[..]));
            missing.any(|name| is_short(name))
        };
        match found {
            Ok(found) if !short(&found) => {
                let mut shown = self.with_tags(context, None, false);
                self.closed.check()?;
                self.show(context, &mut shown, found, changes, false, false);
                Ok(())
            }
            // The other way tells what is wrong.
            _ => self.read(context, reading, changes, false),
        }
    }

    /// Takes over what was found: the whole folder, or the items that `changes` names.
    fn show(
        &self,
        context: &Context,
        shown: &mut Shown,
        found: Folder,
        changes: &Changes,
        answer: bool,
        whole: bool,
    ) {
        let updated = if shown.folder.is_new() {
            shown.set_folder(found)
        } else {
            let asked = (!whole).then_some(&changes.names);
            shown.folder.update(&found, &changes.renames, asked)
        };
        if updated.moved {
            shown.tags.forget_entries();
        } else {
            shown.tags.look_up_again(&shown.folder, &updated.entries);
        }
        if !answer && !updated.removed && updated.entries.is_empty() {
            return;
        }
        shown.unsaved = self.place() != Place::Local;
        self.send(context, shown, &updated.entries);
    }

    /// Sends these entries and the order.
    fn send(&self, context: &Context, shown: &mut Shown, entries: &[u32]) {
        shown.revision += 1;
        let Shown { folder, parts, .. } = shown;
        let numbers = entries.iter().map(|&entry| folder.number(entry));
        for part in self::parts(numbers, folder.given(), parts) {
            context.send_frame(listing::encode_entries(
                self.id,
                shown.revision,
                part.start,
                true,
                &shown.folder.rows(part),
            ));
        }
        // When a view overtakes this, it shows the new rows.
        let _ = self.send_order(context, shown);
    }

    /// A request for another view has arrived. It makes what the ones before it do useless.
    pub fn expect_view(&self) {
        self.views.arrived.fetch_add(1, Ordering::Relaxed);
        lock(&self.views.sorting).cancel();
    }

    /// Fails with `cancelled` when the next request has already arrived.
    pub fn set_view(self: &Arc<Self>, context: &Context, view: ViewSpec) -> Result<()> {
        self.views.begun.fetch_add(1, Ordering::Relaxed);
        if self.is_overtaken() {
            return Err(ErrorCode::Cancelled.into());
        }
        let mut shown = self.with_tags(context, Some(&view), false);
        shown.view = view;
        shown.revision += 1;
        let sent = self.send_order(context, &mut shown);
        drop(shown);
        self.follow_tags(context);
        sent
    }

    fn is_overtaken(&self) -> bool {
        // Other modules do not announce their requests, so more can have begun.
        self.views.arrived.load(Ordering::Relaxed) > self.views.begun.load(Ordering::Relaxed)
    }

    /// Tags were changed.
    pub fn tags_changed(self: &Arc<Self>, context: &Context) {
        lock(&self.asking).forget();
        self.follow_tags(context);
    }

    /// Reads the tags again if they are out of date. However often they change, one thread does
    /// this for a listing, and most of the time it rests.
    fn follow_tags(self: &Arc<Self>, context: &Context) {
        {
            let mut asking = lock(&self.asking);
            if asking.used >= asking.current || asking.following {
                return;
            }
            asking.following = true;
        }
        let (open, context) = (Arc::downgrade(self), context.downgrade());
        self.services.background.run(move || {
            // Neither the listing nor the application waits for the end of a pause.
            let update = || open.upgrade()?.update_tags(&context.upgrade()?);
            while let Some(pause) = update() {
                std::thread::sleep(pause);
            }
        });
    }

    /// Shows the rows with their present tags, and returns how long to rest then. Nothing when
    /// the tags are up to date or the view does not need them.
    fn update_tags(&self, context: &Context) -> Option<Duration> {
        let began = Instant::now();
        {
            let shown = lock(&self.shown);
            let mut asking = lock(&self.asking);
            if asking.used >= asking.current
                || !sort::needs_tags(&shown.view)
                || self.closed.is_cancelled()
            {
                asking.following = false;
                return None;
            }
        }
        let mut shown = self.with_tags(context, None, true);
        if sort::needs_tags(&shown.view) {
            shown.revision += 1;
            // When a view overtakes this, it shows the new tags.
            let _ = self.send_order(context, &mut shown);
        }
        Some((began.elapsed() * 2).max(PAUSE))
    }

    /// Locks what is shown. When this view needs tags, or without one the view that is shown,
    /// they are there then: with `current` as they are from now on, otherwise as they were last
    /// known. The library is asked once at most, however often the tags change meanwhile.
    fn with_tags(
        &self,
        context: &Context,
        view: Option<&ViewSpec>,
        current: bool,
    ) -> MutexGuard<'_, Shown> {
        let mut shown = lock(&self.shown);
        let wanted = if current {
            lock(&self.asking).forget()
        } else {
            1
        };
        // Whether the view needs them is known for certain only now: others can change it while
        // the library is asked.
        while sort::needs_tags(view.unwrap_or(&shown.view)) {
            let number = {
                let mut asking = lock(&self.asking);
                if asking.used >= wanted {
                    break;
                }
                asking.last += 1;
                asking.last
            };
            drop(shown);
            let tags = self.ask_for_tags(context);
            shown = lock(&self.shown);
            // An answer that was overtaken does not replace a newer one.
            if number > lock(&self.asking).used {
                lock(&self.asking).used = number;
                let old = std::mem::replace(&mut shown.tags, tags);
                // This takes a while when there are many, and nobody has to wait for it.
                self.services.background.run(move || drop(old));
            }
        }
        shown
    }

    /// Without an answer the items have no tags.
    fn ask_for_tags(&self, context: &Context) -> Tags {
        let _span = perf::span("browse:tags");
        let params = PathParams {
            path: path_text(&self.path),
        };
        let list = context.call::<GetTags>(Empty {});
        let records = context.call::<GetFolderRecords>(params);
        let list = list.map(|list| list.tags).unwrap_or_default();
        let records = records.map(|records| records.items).unwrap_or_default();
        let items = records.into_iter().map(|record| {
            let path = path_from_text(&record.path);
            let name = path.file_name().map(folder::units);
            (name.unwrap_or_default(), record.tags)
        });
        Tags::new(list.into_iter().map(|tag| tag.id).collect(), items)
    }

    /// Fails when the listing is closed, or when a request for another view has arrived, which
    /// sends an order itself.
    fn send_order(&self, context: &Context, shown: &mut Shown) -> Result<()> {
        let cancel = CancelToken::new();
        *lock(&self.views.sorting) = cancel.clone();
        // The token that was cancelled may have been the one before.
        self.closed.check()?;
        if self.is_overtaken() {
            return Err(ErrorCode::Cancelled.into());
        }
        let Shown {
            view, folder, tags, ..
        } = shown;
        if sort::needs_tags(view) {
            let _span = perf::span("browse:tags");
            tags.look_up(folder);
        }
        let order = {
            let _span = perf::span("browse:sort");
            sort::order(folder, view, tags, &cancel)
        };
        let order = order.ok_or(ErrorCode::Cancelled)?;
        if shown.view.group.is_some() {
            context.emit_to_window(ListingGroups {
                listing: self.id,
                revision: shown.revision,
                groups: order.groups,
            });
        }
        context.send_frame(listing::encode_order(
            self.id,
            shown.revision,
            shown.folder.len() as u32,
            true,
            &order.rows,
        ));
        Ok(())
    }
}

fn now_ms() -> TimestampMs {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |time| time.as_millis() as TimestampMs)
}

/// Whether the time of a file can still be the present one. Some file systems store it in steps of
/// two seconds.
fn is_now(time: SystemTime) -> bool {
    const STEP: Duration = Duration::from_secs(2);
    let since = SystemTime::now().duration_since(time);
    // The clock of a server can be ahead.
    since.unwrap_or_else(|error| error.duration()) <= STEP
}

/// Whether this can be the second name that Windows gives to items with long names. Reports can
/// contain it instead of the name.
fn is_short(name: &[u16]) -> bool {
    let tilde = name.iter().position(|&unit| unit == u16::from(b'~'));
    let digit = |unit: &u16| (u16::from(b'0')..=u16::from(b'9')).contains(unit);
    name.len() <= 12 && tilde.is_some_and(|at| name.get(at + 1).is_some_and(digit))
}

/// The numbers that a frame can contain begin at a multiple of this. So a later frame can take
/// the place of any earlier one without carrying the numbers of the whole folder.
const BLOCK: u32 = 1 << 14;

/// The frames that carry the entries with these numbers, all of them below `end`. The interface
/// searches its frames one by one, so there must not be many. `sent` are the small ones that it
/// has; a frame takes the place of those that it covers.
fn parts(
    numbers: impl Iterator<Item = u32>,
    end: u32,
    sent: &mut Vec<Range<u32>>,
) -> Vec<Range<u32>> {
    /// Entries between two others that are sent along to save a frame.
    const GAP: u32 = 64;
    const AT_ONCE: usize = 16;
    const ALL: usize = 64;
    let mut parts: Vec<Range<u32>> = vec![];
    for number in numbers {
        match parts.last_mut() {
            Some(last) if number - last.end <= GAP && number / BLOCK == last.start / BLOCK => {
                last.end = number + 1;
            }
            _ => parts.push(number..number + 1),
        }
    }
    sent.retain(|old| {
        let covers = |new: &Range<u32>| new.start <= old.start && old.end <= new.end;
        !parts.iter().any(covers)
    });
    sent.extend(
        parts
            .iter()
            .filter(|part| part.len() < BLOCK as usize)
            .cloned(),
    );
    if parts.len() > AT_ONCE || sent.len() > ALL {
        let blocks: BTreeSet<u32> = (parts.iter().chain(&*sent))
            .map(|part| part.start / BLOCK * BLOCK)
            .collect();
        parts = blocks
            .into_iter()
            .map(|start| start..end.min(start + BLOCK))
            .collect();
        sent.clear();
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_for_changes_stay_few() {
        let mut sent = vec![];
        let mut parts = |numbers: &[u32]| super::parts(numbers.iter().copied(), 40_000, &mut sent);
        assert_eq!(parts(&[3, 5, 60, 900]), [3..61, 900..901]);
        // Replaces the first one.
        assert_eq!(parts(&[1, 2, 61]), [1..62; 1]);
        let mut held = 2;
        for number in (1000..).step_by(100) {
            held += 1;
            let sent = parts(&[number]);
            if sent != [number..number + 1; 1] {
                // One that takes the place of all.
                assert_eq!((held, sent.len(), &sent[0]), (65, 1, &(0..BLOCK)));
                break;
            }
        }
        assert_eq!(parts(&[7]), [7..8; 1]);
        let far: Vec<u32> = (10_000..30_000).step_by(1000).collect();
        assert_eq!(parts(&far), [0..BLOCK, BLOCK..2 * BLOCK]);
        // Later frames can replace these.
        let new: Vec<u32> = (0..40_000).collect();
        assert_eq!(parts(&new), [0..BLOCK, BLOCK..2 * BLOCK, 2 * BLOCK..40_000]);
        assert_eq!(parts(&[]), []);
    }

    #[test]
    fn short_names_are_told_from_others() {
        for (name, short) in [
            ("PROGRA~1", true),
            ("ABCDEF~2.TXT", true),
            ("~$报告.docx", false),
            ("~WRL0001.tmp", false),
            ("a long name ~1.txt", false),
            ("a~", false),
        ] {
            assert_eq!(is_short(&folder::units(name.as_ref())), short, "{name}");
        }
    }
}
