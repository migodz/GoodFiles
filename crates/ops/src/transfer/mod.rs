//! Copies and moves files and folders.
//!
//! One thread walks through the sources and creates folders. Others copy the files, each in
//! groups of its own: write under temporary names, flush, then give all of them their names.
//! A file under its final name is therefore always complete, whenever the work ends. A source
//! is only deleted after its copy has the final name durably.
//!
//! Effects are recorded for items that arrive in a folder that already existed. A new folder is
//! one effect, together with everything inside.

mod commit;
mod conflicts;
mod queue;
#[cfg(test)]
mod tests;
mod walk;

pub use conflicts::{Conflicts, Rest, TOLERANCE, describe};

use crate::control::Control;
use crate::disk::{Disk, Facts, ItemKind};
use crate::effects::{Effect, Recorder, Stamp};
use crate::names::{key, numbered};
use crate::paths::shown;
use crate::trouble::{self, Verdict};
use crate::work::Tools;
use commit::Job;
use gf_contracts::ops::{ChecksumAlgorithm, Difference, FileChecksum, Resolution};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use queue::Queue;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use walk::Walk;

pub struct Transfer<'a> {
    pub disk: &'a dyn Disk,
    pub control: &'a Control,
    pub recorder: &'a dyn Recorder,
    pub watch: &'a dyn Watch,
    pub conflicts: &'a Conflicts,
    pub mode: Mode,
    /// Compares every copy with the original before it gets its name.
    pub verify: bool,
    /// Threads that copy files.
    pub workers: usize,
    /// Sources that nobody knows by their path, and what is below them, are shown with
    /// another one.
    pub names: Option<&'a Names>,
    /// When the sources that come from the recycle bin were deleted, in units of 100 ns since 1601.
    pub deleted: Option<&'a HashMap<PathBuf, i64>>,
    /// For entries that someone confirmed with exactly these facts of their sources. Each is
    /// carried out as decided or fails: with `changed` when a side is not as it was, which is
    /// looked at again right before a file is replaced, and with `noRecycleBin` where the
    /// replaced file would be lost. Nobody is asked.
    pub exact: Option<&'a Confirmed>,
}

/// From the path of a source to the one that is shown.
pub type Names = HashMap<PathBuf, PathBuf>;

/// Sources, as they were confirmed.
pub type Confirmed = HashMap<PathBuf, Facts>;

/// What becomes of the sources, and how the new items are recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// They stay.
    Copy,
    /// They are renamed, or deleted after they were copied to another drive.
    Move,
    /// Like `Move`, for new items that this operation prepared, complete and flushed, under
    /// temporary names, so that nobody knows them by these names.
    Place,
    /// Like `Move`, for items in the recycle bin.
    Restore,
}

/// Follows a transfer. Called on the threads that do the work, so answers must be quick.
pub trait Watch: Send + Sync {
    /// Adds to the work that is known; negative for work that turned out to be unnecessary.
    /// What is done of it is counted in [`Control`].
    fn total(&self, items: i64, bytes: i64);
    fn current(&self, source: &Path);
    fn phase(&self, phase: Phase);
    /// The open conflicts changed.
    fn conflicts(&self);
    /// An item is there; the contents of a new folder may still follow.
    fn created(&self, path: &Path);
    /// An item is back that was deleted from `from`, or a folder that is created again. `deleted`
    /// says when, in units of 100 ns since 1601.
    fn restored(&self, _from: &Path, to: &Path, _deleted: Option<i64>) {
        self.created(to);
    }
    /// What had this name is gone. The item that takes its place is told right after this.
    fn replaced(&self, _path: &Path) {}
    fn moved(&self, from: &Path, to: &Path);
    /// While this is `true`, items exchange their names: what [`Watch::moved`] tells is then
    /// meant all at once and not one after another.
    fn together(&self, _open: bool) {}
    fn removed(&self, path: &Path);
    /// Results of an operation that only reads.
    fn found(&self, _found: Found) {}
}

pub enum Found {
    Checksum(ChecksumAlgorithm, FileChecksum),
    Difference(Difference),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Counting what there is to do.
    Preparing,
    Running,
    /// Only undecided conflicts are left.
    NeedsDecision,
}

/// One item to transfer. `target` is the full new path, not the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub source: PathBuf,
    pub target: PathBuf,
    /// What to do when the name is taken; the conflict rules apply when it is `None`.
    pub decision: Option<Decision>,
}

/// A decision about one name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    pub resolution: Resolution,
    /// The item that has the name. When it is another one by then, the decision does not
    /// count. `None` means whatever has the name, except for items of this operation, which are
    /// not replaced.
    pub about: Option<Facts>,
    /// The item that was to get the name, with the same meaning.
    pub incoming: Option<Facts>,
    /// Follows from a decision for all others, and has the same limits.
    pub for_all: bool,
    /// The user was told that a replaced item is kept, so it must not be lost.
    pub promised: bool,
}

impl Decision {
    /// Whether these two are still the ones that it is about. That does not matter where nothing
    /// is touched.
    fn holds(&self, incoming: &Facts, existing: &Facts) -> bool {
        let is = |now: &Facts, before: Option<Facts>| before.is_none_or(|b| now.is_still(&b));
        match self.resolution {
            Resolution::Skip => true,
            Resolution::KeepBoth if self.for_all => true,
            _ => is(existing, self.about) && is(incoming, self.incoming),
        }
    }
}

impl From<Resolution> for Decision {
    fn from(resolution: Resolution) -> Self {
        Self {
            resolution,
            about: None,
            incoming: None,
            for_all: false,
            promised: false,
        }
    }
}

pub struct Failure {
    pub error: ErrorInfo,
    pub entry: Entry,
}

#[derive(Default)]
pub struct Outcome {
    /// Running their entries again tries only what failed.
    pub failures: Vec<Failure>,
    /// Emptied source folders that could not be deleted yet, to be passed on when the failures
    /// are tried again.
    pub folders: Vec<Opened>,
}

/// A source folder whose contents were transferred one by one.
pub struct Opened {
    source: PathBuf,
    target: PathBuf,
    facts: Facts,
    /// The target takes over the dates of the source.
    created: bool,
    /// Copied to another drive, with nothing inside whose arrival would be waited for.
    empty: bool,
    /// Deleting the source is an effect of its own.
    recorded: bool,
    /// Set for a new folder that is itself the effect.
    root: Option<Arc<Root>>,
}

/// A new folder that is recorded as one effect.
struct Root {
    effect: u64,
    source: PathBuf,
    path: PathBuf,
    stamp: Mutex<Stamp>,
    /// The source folder was deleted.
    gone: AtomicBool,
    /// Keys of items inside that have an effect of their own, see [`Run::is_recorded`].
    apart: Mutex<HashSet<Vec<u16>>>,
}

struct Item {
    source: PathBuf,
    target: PathBuf,
    facts: Facts,
    decision: Option<Decision>,
    /// One of the two files was changed since that was decided, so that only a decision about
    /// this very conflict settles it.
    alone: bool,
    /// The name may be taken.
    probe: bool,
    /// By copying instead of renaming.
    by_copy: bool,
    root: Option<Arc<Root>>,
    /// How often another program took the name in the last moment.
    tries: u8,
    /// How often a step failed for a reason that was over a moment later.
    repeats: u8,
    /// The name that the user was told for keeping both.
    both: Option<PathBuf>,
    /// The source was deleted while the user was asked.
    gone: bool,
    /// The name belongs to another source, which stays.
    meets_source: bool,
    /// Until everything else was done, so that such a source could leave.
    waited: bool,
    /// Items and bytes for which it stands, once they are counted.
    weight: Option<(i64, i64)>,
    share: Share,
}

/// Bytes that are still to be copied to the drive of an item, as far as they are known.
type Share = Arc<AtomicI64>;

impl Item {
    /// Something that may meet another one under its name.
    fn new(entry: Entry, facts: Facts, by_copy: bool) -> Self {
        Self {
            source: entry.source,
            target: entry.target,
            facts,
            decision: entry.decision,
            alone: false,
            probe: true,
            by_copy,
            root: None,
            tries: 0,
            repeats: 0,
            both: None,
            gone: false,
            meets_source: false,
            waited: false,
            weight: None,
            share: Share::default(),
        }
    }

    /// Notes that the source was changed. Returns how many more bytes there are to copy.
    fn set_facts(&mut self, facts: Facts) -> i64 {
        let more = bytes(&facts) - bytes(&self.facts);
        self.facts = facts;
        if !self.by_copy {
            return 0;
        }
        if let Some(weight) = &mut self.weight {
            weight.1 += more;
        }
        more
    }

    fn into_entry(self) -> Entry {
        Entry {
            source: self.source,
            target: self.target,
            decision: self.decision,
        }
    }
}

fn bytes(facts: &Facts) -> i64 {
    if facts.kind == ItemKind::File {
        facts.size as i64
    } else {
        0
    }
}

/// Shared by all threads of a transfer.
struct Run<'a> {
    with: &'a Transfer<'a>,
    queue: Queue<Job>,
    /// Items for which something changed and that are to be looked at again.
    again: Mutex<Vec<Item>>,
    failures: Mutex<Vec<Failure>>,
    temporary: AtomicU32,
    /// Copies that were given up and could not be deleted yet.
    left: Mutex<Vec<PathBuf>>,
    staged: Mutex<HashSet<PathBuf>>,
    /// Large files are copied one at a time, which hard disks need and others do not mind.
    large: Mutex<()>,
    /// Hashes of the names whose items are being replaced.
    replacing: Mutex<HashSet<u64>>,
    replaced: Condvar,
    /// What was added to the work that is known.
    items: AtomicI64,
    bytes: AtomicI64,
    over: AtomicBool,
    /// Only finds out what the user decides. What fails then, or has nothing to do, gets its turn
    /// later, and counts then.
    only_asks: bool,
}

/// How often a step is made again whose trouble is over as soon as one looks.
const REPEATS: u8 = 3;

/// Threads that copy files. More bring little even on fast drives.
const WORKERS: usize = 8;

/// Names to try before giving up on a drive that calls every name taken.
const NUMBERS: u32 = 100_000;

impl<'a> Transfer<'a> {
    /// Without verifying.
    pub fn new(tools: &Tools<'a>, mode: Mode) -> Self {
        Self {
            disk: tools.disk,
            control: tools.control,
            recorder: tools.recorder,
            watch: tools.watch,
            conflicts: tools.conflicts,
            mode,
            verify: false,
            workers: WORKERS,
            names: None,
            deleted: None,
            exact: None,
        }
    }

    /// The path of a source for the user.
    fn known(&self, source: &Path) -> PathBuf {
        let found = self.names.and_then(|names| {
            let above = |path: &Path| Some((names.get(path)?, path.to_owned()));
            source.ancestors().find_map(above)
        });
        found.map_or_else(
            || source.to_owned(),
            |(known, path)| match source.strip_prefix(path) {
                Ok(rest) if rest.as_os_str().is_empty() => known.clone(),
                Ok(rest) => known.join(rest),
                Err(_) => source.to_owned(),
            },
        )
    }

    /// `source` can also lie in a folder that was deleted.
    fn deleted_at(&self, source: &Path) -> Option<i64> {
        let deleted = self.deleted?;
        let mut paths = source.ancestors();
        paths.find_map(|path| deleted.get(path).copied())
    }

    /// Whether a name belongs to a copy that this operation has not completed.
    fn is_temporary(&self, name: &OsStr) -> bool {
        name.to_string_lossy().starts_with(self.recorder.prefix())
    }

    /// Whether an item is not there any more. A drive that is gone tells nothing about its items.
    fn is_gone(&self, path: &Path) -> bool {
        let folder = path.parent().unwrap_or(path);
        let gone = |path| {
            let facts = self.disk.facts(path);
            facts.is_err_and(|e| e.kind() == ErrorKind::NotFound)
        };
        gone(path) && self.disk.facts(folder).is_ok()
    }

    /// Whether the sources go away.
    fn moving(&self) -> bool {
        self.mode != Mode::Copy
    }

    /// Says what arrived. `gone` tells whether nothing is left of the source.
    fn arrived(&self, source: &Path, target: &Path, gone: bool) {
        if gone && self.mode == Mode::Move {
            self.watch.moved(source, target);
        } else if self.mode == Mode::Restore {
            self.watch
                .restored(&self.known(source), target, self.deleted_at(source));
        } else {
            self.watch.created(target);
        }
    }

    /// The effect of an arrival; `moved` as wanted, or as it turned out.
    fn arrival(&self, source: &Path, target: &Path, stamp: Stamp, moved: bool) -> Effect {
        let (source, path) = (source.to_owned(), target.to_owned());
        match self.mode {
            Mode::Move if moved => Effect::Moved {
                from: source,
                to: path,
                stamp,
            },
            Mode::Copy | Mode::Move => Effect::Created {
                path,
                source: Some(source),
                stamp,
            },
            Mode::Place | Mode::Restore => Effect::Created {
                path,
                source: None,
                stamp,
            },
        }
    }

    /// Returns when everything is done, failed or cancelled. `folders` come from the outcome
    /// whose failures are tried again.
    pub fn run(&self, entries: Vec<Entry>, folders: Vec<Opened>) -> Outcome {
        let run = Run::new(self);
        let done = || {
            let control = self.control;
            (control.items() as i64, control.bytes() as i64)
        };
        let before = done();
        let folders = std::thread::scope(|scope| {
            // Lets the threads end, also when this one panics.
            let closing = Closing(&run);
            for _ in 0..self.workers.max(1) {
                scope.spawn(|| run.work());
            }
            scope.spawn(|| run.follow_conflicts());
            let mut walk = Walk::new(&run, folders);
            walk.prepare(entries);
            walk.clear_the_way();
            walk.go();
            drop(closing);
            // The copies are complete now, and every folder was counted when it was opened.
            let now = done();
            walk.count_again(now.0 - before.0, now.1 - before.1);
            walk.finish()
        });
        run.clear_left();
        Outcome {
            failures: std::mem::take(&mut lock(&run.failures)),
            folders,
        }
    }
}

impl Transfer<'_> {
    /// Compares the targets of these entries with what has their names, and waits until the user
    /// has decided about all that are taken. Returns all with the decisions. For operations that
    /// have to do something else before the transfer begins; does nothing once anything was
    /// written, see [`Conflicts::asking_first`].
    pub fn ask_first(&self, entries: Vec<Entry>) -> Result<Vec<Entry>> {
        if !self.conflicts.asks_first() {
            return Ok(entries);
        }
        if entries.is_empty() {
            self.conflicts.begin();
            return Ok(entries);
        }
        let run = Run {
            only_asks: true,
            ..Run::new(self)
        };
        let mut settled = std::thread::scope(|scope| {
            let _closing = Closing(&run);
            scope.spawn(|| run.follow_conflicts());
            Walk::new(&run, vec![]).ask_about(entries)
        });
        self.control.check()?;
        let failures = std::mem::take(&mut *lock(&run.failures)).into_iter();
        settled.extend(failures.map(|failure| failure.entry));
        Ok(settled)
    }
}

/// Lets the threads end.
struct Closing<'a, 'b>(&'a Run<'b>);

impl Drop for Closing<'_, '_> {
    fn drop(&mut self) {
        self.0.queue.close();
        self.0.over.store(true, Ordering::Relaxed);
        self.0.with.conflicts.wake();
    }
}

impl<'a> Run<'a> {
    fn new(with: &'a Transfer<'a>) -> Self {
        Self {
            with,
            queue: Queue::new(),
            again: Mutex::default(),
            failures: Mutex::default(),
            temporary: AtomicU32::new(0),
            left: Mutex::default(),
            staged: Mutex::default(),
            large: Mutex::default(),
            replacing: Mutex::default(),
            replaced: Condvar::new(),
            items: AtomicI64::new(0),
            bytes: AtomicI64::new(0),
            over: AtomicBool::new(false),
            only_asks: false,
        }
    }

    /// Adds to the work that is known, see [`Watch::total`].
    fn total(&self, item: &Item, items: i64, bytes: i64) {
        item.share.fetch_add(bytes, Ordering::Relaxed);
        self.count(items, bytes);
    }

    fn count(&self, items: i64, bytes: i64) {
        self.items.fetch_add(items, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
        self.with.watch.total(items, bytes);
    }

    /// Counts bytes of an item that were copied, or have to be copied again when `more` is
    /// negative.
    fn copied(&self, item: &Item, more: i64) {
        item.share.fetch_sub(more, Ordering::Relaxed);
        if more < 0 {
            self.with.control.forget(more.unsigned_abs());
        }
    }

    fn follow_conflicts(&self) {
        let with = self.with;
        with.conflicts.follow(&self.over, || {
            let free = |wanted: &Path, folder: bool| self.free_name(wanted, folder, &mut 2);
            let renewed = with.conflicts.renew(with.disk, free);
            if renewed.bytes != 0 {
                self.count(0, renewed.bytes);
            }
            if renewed.changed {
                with.watch.conflicts();
            }
        });
    }

    /// Whether a step that failed can be made again: when the reason passes, after the operation
    /// has waited for that.
    fn passes(&self, item: &mut Item, error: &ErrorInfo) -> bool {
        let with = self.with;
        let left = item.share.load(Ordering::Relaxed);
        let needed = left.max(bytes(&item.facts)).max(1).cast_unsigned();
        let folder = item.target.parent().unwrap_or(&item.target);
        let source = Some(&*item.source);
        let verdict = trouble::judge(with.disk, with.control, error, source, folder, needed);
        self.follow(verdict, &mut item.repeats)
    }

    /// Waits if that helps, and returns whether to make the step again.
    fn follow(&self, verdict: Verdict, repeats: &mut u8) -> bool {
        match verdict {
            Verdict::Fails => false,
            Verdict::Again => {
                *repeats += 1;
                *repeats <= REPEATS && self.with.control.check().is_ok()
            }
            Verdict::Waits(reason) => self.with.control.halt(reason).is_ok(),
        }
    }

    /// Makes a step for a folder at the end again as long as [`Run::passes`] would.
    fn persist<T>(
        &self,
        folder: &Opened,
        mut step: impl FnMut() -> std::io::Result<T>,
    ) -> std::io::Result<T> {
        let (source, target) = (Some(&*folder.source), &*folder.target);
        let mut repeats = 0;
        loop {
            let error = match step() {
                Err(error) => error,
                done => return done,
            };
            let info = ErrorInfo::from_io(&error);
            let verdict =
                trouble::judge(self.with.disk, self.with.control, &info, source, target, 1);
            if !self.follow(verdict, &mut repeats) {
                return Err(error);
            }
        }
    }

    /// Fails an item, or has it looked at again when the reason passes.
    fn fail_or_repeat(&self, mut item: Item, error: ErrorInfo) {
        if self.passes(&mut item, &error) {
            item.probe = true;
            lock(&self.again).push(item);
        } else {
            self.fail(item, error);
        }
    }

    /// Items and bytes for which an item stands.
    fn weigh(&self, item: &Item) -> (i64, i64) {
        if let Some(weight) = item.weight {
            return weight;
        }
        let mut sum = (1, if item.by_copy { bytes(&item.facts) } else { 0 });
        let mut folders = vec![];
        if item.by_copy && item.facts.is_folder() {
            folders.push(item.source.clone());
        }
        while let Some(folder) = folders.pop() {
            if self.with.control.check().is_err() {
                break;
            }
            // What cannot be read is reported when its turn comes.
            for (name, facts) in self.with.disk.list(&folder).unwrap_or_default() {
                if self.with.is_temporary(&name) {
                    continue;
                }
                sum = (sum.0 + 1, sum.1 + bytes(&facts));
                if facts.is_folder() {
                    folders.push(folder.join(name));
                }
            }
        }
        sum
    }

    /// Leaves an item where it is, because of a decision.
    fn skip(&self, item: Item) {
        if !self.only_asks && !self.with.conflicts.is_silent() {
            self.with.control.skipped_items(1);
        }
        self.leave(item);
    }

    /// Leaves an item where it is.
    fn leave(&self, item: Item) {
        if self.only_asks {
            return self.leave_out(item);
        }
        let (items, bytes) = self.weigh(&item);
        self.total(&item, 1 - items, -bytes);
        self.with.control.finished_item();
    }

    fn fail(&self, item: Item, error: ErrorInfo) {
        if error.code == ErrorCode::Cancelled {
            return;
        }
        if self.only_asks {
            return self.leave_out(item);
        }
        let (items, bytes) = self.weigh(&item);
        self.total(&item, 1 - items, -bytes);
        self.fail_alone(item, error);
    }

    fn leave_out(&self, item: Item) {
        lock(&self.failures).push(Failure {
            error: ErrorCode::Cancelled.into(),
            entry: item.into_entry(),
        });
    }

    fn fail_alone(&self, item: Item, error: ErrorInfo) {
        self.report(error, item.into_entry());
    }

    fn report(&self, mut error: ErrorInfo, entry: Entry) {
        let source = shown(&entry.source);
        let prefix = self.with.recorder.prefix();
        // Paths of prepared and unfinished copies say nothing to the user.
        if (error.path.as_ref()).is_none_or(|path| *path == source || path.contains(prefix)) {
            error.path = Some(shown(&self.with.known(&entry.source)));
        }
        self.with.control.finished_item();
        lock(&self.failures).push(Failure { error, entry });
    }

    /// The name was free a moment ago and is taken now.
    fn look_again(&self, mut item: Item) {
        let with = self.with;
        item.tries += 1;
        item.probe = true;
        if item.tries > 3
            && with.exact.is_none()
            && !with.conflicts.is_silent()
            && with.disk.facts(&item.target).is_ok()
        {
            // Another item each time, about which only the user can decide.
            item.tries = 0;
            item.decision = None;
            item.alone = true;
        }
        if item.tries > 3 {
            let error = ErrorInfo::new(ErrorCode::AlreadyExists).at(shown(&item.target));
            self.fail(item, error);
        } else {
            lock(&self.again).push(item);
        }
    }

    /// The name for an item that is kept beside another one: `told` to the user, if possible.
    fn name_beside(
        &self,
        told: Option<PathBuf>,
        wanted: &Path,
        folder: bool,
        number: &mut u32,
    ) -> PathBuf {
        let told = told.filter(|path| self.with.disk.facts(path).is_err());
        told.unwrap_or_else(|| self.free_name(wanted, folder, number))
    }

    /// The next name that seems to be free. Whether it is shows when it is used.
    fn free_name(&self, wanted: &Path, folder: bool, number: &mut u32) -> PathBuf {
        loop {
            let name = numbered(wanted.file_name().unwrap_or_default(), folder, *number);
            let path = wanted.with_file_name(name);
            *number += 1;
            if !self.with.conflicts.is_promised(&path) && self.with.disk.facts(&path).is_err() {
                return path;
            }
        }
    }

    /// The disk is changed already, so a record that cannot be completed is left to the check
    /// that follows a crash.
    fn settle(&self, results: Vec<(u64, Option<Effect>)>) {
        if !results.is_empty() {
            let _ = self.with.recorder.settle(&results);
        }
    }
}

impl Root {
    fn new(effect: u64, item: &Item) -> Self {
        Self {
            effect,
            source: item.source.clone(),
            path: item.target.clone(),
            stamp: Mutex::default(),
            gone: AtomicBool::new(false),
            apart: Mutex::default(),
        }
    }

    /// Notes that an item in it is an effect of its own.
    fn set_apart(&self, path: &Path) {
        lock(&self.apart).insert(key(path.as_os_str()));
    }

    fn add(&self, path: &Path, facts: &Facts) {
        let below = path.strip_prefix(&self.path).unwrap_or(path);
        lock(&self.stamp).add(Stamp::of(below, facts));
    }
}

impl Opened {
    fn new(item: &Item, root: Option<Arc<Root>>, created: bool, empty: bool) -> Self {
        Self {
            source: item.source.clone(),
            target: item.target.clone(),
            facts: item.facts,
            created,
            empty: empty && item.by_copy,
            recorded: item.root.is_none(),
            root,
        }
    }

    pub fn source(&self) -> &Path {
        &self.source
    }

    pub fn target(&self) -> &Path {
        &self.target
    }

    /// Notes that the source, or a folder around it, got another name.
    pub fn follow(&mut self, from: &Path, to: &Path) {
        if let Ok(below) = self.source.strip_prefix(from)
            && !below.as_os_str().is_empty()
        {
            self.source = to.join(below);
        } else if self.source == from {
            to.clone_into(&mut self.source);
        }
    }

    /// For another attempt. The effect of the first one is complete, so what happens to the
    /// folder now is recorded. Several attempts can have the same folder: the last one deletes it.
    pub fn again(&self) -> Self {
        Self {
            source: self.source.clone(),
            target: self.target.clone(),
            facts: self.facts,
            created: self.created,
            empty: self.empty,
            recorded: true,
            root: None,
        }
    }

    fn removal(&self) -> Effect {
        Effect::FolderRemoved {
            path: self.source.clone(),
            attributes: self.facts.attributes,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
