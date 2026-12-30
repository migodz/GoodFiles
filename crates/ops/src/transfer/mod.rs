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

pub use conflicts::{Conflicts, TOLERANCE, describe};

use crate::control::Control;
use crate::disk::{Disk, Facts, ItemKind};
use crate::effects::{Effect, Recorder, Stamp};
use crate::names::numbered;
use crate::paths::shown;
use crate::work::Tools;
use commit::Job;
use gf_contracts::ops::{ChecksumAlgorithm, Difference, FileChecksum, Resolution};
use gf_contracts::{ErrorCode, ErrorInfo};
use queue::Queue;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32};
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
}

impl From<Resolution> for Decision {
    fn from(resolution: Resolution) -> Self {
        Self {
            resolution,
            about: None,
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
}

struct Item {
    source: PathBuf,
    target: PathBuf,
    facts: Facts,
    decision: Option<Decision>,
    /// The name may be taken.
    probe: bool,
    /// By copying instead of renaming.
    by_copy: bool,
    root: Option<Arc<Root>>,
    /// How often another program took the name in the last moment.
    tries: u8,
}

/// Shared by all threads of a transfer.
struct Run<'a> {
    with: &'a Transfer<'a>,
    queue: Queue<Job>,
    /// Items for which something changed and that are to be looked at again.
    again: Mutex<Vec<Item>>,
    failures: Mutex<Vec<Failure>>,
    temporary: AtomicU32,
    staged: Mutex<HashSet<PathBuf>>,
    /// Large files are copied one at a time, which hard disks need and others do not mind.
    large: Mutex<()>,
    /// Hashes of the names whose items are being replaced.
    replacing: Mutex<HashSet<u64>>,
    replaced: Condvar,
}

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

    /// Whether the sources go away.
    fn moving(&self) -> bool {
        self.mode != Mode::Copy
    }

    /// Says what arrived. `gone` tells whether nothing is left of the source.
    fn arrived(&self, source: &Path, target: &Path, gone: bool) {
        if gone && self.mode == Mode::Move {
            self.watch.moved(source, target);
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
        let run = Run {
            with: self,
            queue: Queue::new(),
            again: Mutex::default(),
            failures: Mutex::default(),
            temporary: AtomicU32::new(0),
            staged: Mutex::default(),
            large: Mutex::default(),
            replacing: Mutex::default(),
            replaced: Condvar::new(),
        };
        let folders = std::thread::scope(|scope| {
            // Lets the threads end, also when this one panics.
            let closing = Closing(&run.queue);
            for _ in 0..self.workers.max(1) {
                scope.spawn(|| run.work());
            }
            let mut walk = Walk::new(&run, folders);
            walk.prepare(entries);
            walk.go();
            drop(closing);
            walk.finish()
        });
        Outcome {
            failures: std::mem::take(&mut lock(&run.failures)),
            folders,
        }
    }
}

struct Closing<'a>(&'a Queue<Job>);

impl Drop for Closing<'_> {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Run<'_> {
    /// Items and bytes for which an item stands.
    fn weigh(&self, item: &Item) -> (i64, i64) {
        let bytes = |facts: &Facts| {
            if facts.kind == ItemKind::File {
                facts.size as i64
            } else {
                0
            }
        };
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
                sum = (sum.0 + 1, sum.1 + bytes(&facts));
                if facts.is_folder() {
                    folders.push(folder.join(name));
                }
            }
        }
        sum
    }

    /// Leaves an item where it is.
    fn skip(&self, item: Item) {
        let (items, bytes) = self.weigh(&item);
        self.with.watch.total(1 - items, -bytes);
        self.with.control.finished_item();
    }

    fn fail(&self, item: Item, error: ErrorInfo) {
        if error.code == ErrorCode::Cancelled {
            return;
        }
        let (items, bytes) = self.weigh(&item);
        self.with.watch.total(1 - items, -bytes);
        self.fail_alone(item, error);
    }

    fn fail_alone(&self, item: Item, error: ErrorInfo) {
        let entry = Entry {
            source: item.source,
            target: item.target,
            decision: item.decision,
        };
        self.report(error, entry);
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
        item.tries += 1;
        item.probe = true;
        if item.tries > 3 {
            let error = ErrorInfo::new(ErrorCode::AlreadyExists).at(shown(&item.target));
            self.fail(item, error);
        } else {
            lock(&self.again).push(item);
        }
    }

    /// The next name that seems to be free. Whether it is shows when it is used.
    fn free_name(&self, wanted: &Path, folder: bool, number: &mut u32) -> PathBuf {
        loop {
            let name = numbered(wanted.file_name().unwrap_or_default(), folder, *number);
            let path = wanted.with_file_name(name);
            *number += 1;
            if self.with.disk.facts(&path).is_err() {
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
    /// folder now is recorded.
    fn again(&self) -> Self {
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
