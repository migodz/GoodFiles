//! One open listing: what it shows, and how that follows the disk.

use crate::changes::Changes;
use crate::folder::{self, Folder, Updated};
use crate::read::Identity;
use crate::schedule::{Next, Schedule};
use crate::sort;
use crate::tags::Tags;
use crate::watch::{self, Listener, Source};
use crate::{is_in, lock, read};
use gf_contracts::browse::{ListingGroups, ListingProgress, PathParams, ViewSpec};
use gf_contracts::library::{GetFolderRecords, GetTags};
use gf_contracts::{Empty, ErrorCode, ErrorInfo, ListingId, listing, path_from_text, path_text};
use gf_runtime::{CancelToken, Context, Pool, Result, WindowId, perf};
use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

/// The shortest time between two looks at a folder, or at tags, that keep changing.
pub const PAUSE: Duration = Duration::from_millis(200);

pub struct Open {
    id: ListingId,
    pub window: WindowId,
    path: PathBuf,
    remote: bool,
    /// Time between two checks of a folder: whether it is still there, and whether anything has
    /// changed when not all changes are reported.
    check: Duration,
    source: Arc<dyn Source>,
    listener: Listener,
    watch: Mutex<Option<Watch>>,
    /// Held while the folder is read, so that an older reading cannot replace a newer one.
    pub reading: Mutex<Reading>,
    /// Cancelled when the listing is closed; a reading ends then.
    pub closed: CancelToken,
    pub views: Views,
    asking: Mutex<Asking>,
    background: Pool,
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
    /// Why, when it could not be read the last time.
    error: Option<ErrorCode>,
    /// Of the last whole reading: when it ended, how long it took, and when the folder had
    /// been changed.
    ended: Option<Instant>,
    took: Duration,
    modified: Option<SystemTime>,
}

pub struct Shown {
    view: ViewSpec,
    revision: u32,
    pub folder: Folder,
    /// They stay when they are out of date, so that no view waits for the next ones.
    tags: Tags,
    /// See [`parts`].
    parts: Vec<Range<u32>>,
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
        (source, check): (Arc<dyn Source>, Duration),
        schedule: Schedule,
        background: Pool,
    ) -> Self {
        Self {
            id,
            window,
            remote: watch::is_remote(&path),
            path,
            check,
            source,
            listener: Listener {
                listing: id,
                changes: Arc::default(),
                schedule,
            },
            watch: Mutex::default(),
            reading: Mutex::default(),
            closed: CancelToken::new(),
            views: Views::default(),
            asking: Mutex::default(),
            background,
            shown: Mutex::new(Shown {
                view,
                revision: 0,
                folder: Folder::default(),
                tags: Tags::default(),
                parts: vec![],
            }),
        }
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
        self.background.run(move || open.unwatch());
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
        let again = self.next(&reading);
        self.listener.schedule.after(self.id, again);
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
        let gone = self.is_gone();
        if gone {
            self.unwatch();
        }
        let before = reading.error;
        let whole = gone || changes.lost || changes.all || reading.failures > 0;
        let result = if whole || self.must_check(&reading) {
            self.read(context, &mut reading, &changes, false)
        } else {
            self.look(context, &mut reading, &changes)
        };
        if self.closed.is_cancelled() {
            return None;
        }
        if reading.error != before {
            let error = result.err();
            context.emit_to_window(ListingProgress {
                listing: self.id,
                loaded: lock(&self.shown).folder.len() as u32,
                total: None,
                complete: error.is_none(),
                error,
            });
        }
        Some(Next {
            // A folder that takes long to read and changes all the time leaves room for others.
            pause: (now.elapsed() * 2).max(PAUSE),
            again: Some(self.next(&reading)),
        })
    }

    /// Whether everything that happens is reported.
    fn is_watched(&self) -> bool {
        !self.remote && lock(&self.watch).is_some()
    }

    /// Whether the path no longer leads to the folder that is watched. Windows does not report
    /// that a folder itself is moved, for example to the recycle bin.
    fn is_gone(&self) -> bool {
        let watched = lock(&self.watch).as_ref().and_then(|watch| watch.folder);
        !self.remote && watched.is_some_and(|folder| read::identity(&self.path) != Some(folder))
    }

    /// Time until the folder is looked at although nothing was reported.
    fn next(&self, reading: &Reading) -> Duration {
        match reading.failures {
            0 => self.check,
            // More and more rarely, up to half a minute.
            failures => self.check * (1 << failures.min(6)) / 10,
        }
    }

    /// Whether the folder differs from the last reading, or that was long ago. Files that are
    /// written to do not change the time of their folder.
    fn must_check(&self, reading: &Reading) -> bool {
        let limit = (self.check * 12).max(reading.took * 20);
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
        let folder = read::identity(&self.path);
        let reports = self.source.watch(&self.path, self.listener.clone());
        *lock(&self.watch) = reports.ok().map(|reports| Watch {
            folder,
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
        // Before reading, so that nothing is missed in between.
        self.watch();
        let began = Instant::now();
        let modified = (!self.is_watched()).then(|| self.modified()).flatten();
        // More can happen at what counts as the same time. Then the next check reads again.
        let modified = modified.filter(|&time| !is_now(time));
        let found = {
            let _span = perf::span("browse:read");
            read::folder(&self.path, &self.closed)
        };
        self.closed.check()?;
        let found = found.map_err(|e| {
            reading.failures += 1;
            // What is watched is not what the path stands for any more.
            self.unwatch();
            let mut error = ErrorInfo::from_io(&e).at(path_text(&self.path));
            // File systems report this in different ways.
            if self.path.is_file() {
                error.code = ErrorCode::NotAFolder;
            }
            reading.error = Some(error.code);
            error
        })?;
        *reading = Reading {
            last: reading.last.take(),
            failures: 0,
            error: None,
            ended: Some(Instant::now()),
            took: began.elapsed(),
            modified,
        };
        self.show(context, found, changes, answer, true);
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
                self.closed.check()?;
                self.show(context, found, changes, false, false);
                Ok(())
            }
            // The other way tells what is wrong.
            _ => self.read(context, reading, changes, false),
        }
    }

    /// Takes over what was found: the whole folder, or the items that `changes` names.
    fn show(&self, context: &Context, found: Folder, changes: &Changes, answer: bool, whole: bool) {
        let mut shown = self.with_tags(context, None, answer);
        let updated = if shown.folder.is_new() {
            shown.folder = found;
            Updated {
                entries: shown.folder.entries().map(|entry| entry as u32).collect(),
                ..Updated::default()
            }
        } else {
            let asked = (!whole).then_some(&changes.names);
            shown.folder.update(&found, &changes.renames, asked)
        };
        let Shown { folder, tags, .. } = &mut *shown;
        if updated.moved {
            tags.forget_entries();
        } else {
            tags.look_up_again(folder, &updated.entries);
        }
        if !answer && !updated.removed && updated.entries.is_empty() {
            return;
        }
        shown.revision += 1;
        let Shown { folder, parts, .. } = &mut *shown;
        let numbers = updated.entries.iter().map(|&entry| folder.number(entry));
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
        let _ = self.send_order(context, &mut shown);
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
        self.background.run(move || {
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
                self.background.run(move || drop(old));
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
