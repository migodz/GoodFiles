//! Carries out operations in tests, with the real journal.

use crate::control::Control;
use crate::disk::Disk;
use crate::disk::faulty::{Fault, Faulty};
use crate::disk::frail::Frail;
#[cfg(not(windows))]
pub use crate::disk::portable::Portable as Real;
#[cfg(windows)]
pub use crate::disk::windows::WindowsDisk as Real;
use crate::effects::{Aside, Effect, Recorder, Stamp};
use crate::journal::{End, Journal, Reversal, Running, Step};
use crate::reverse::Reverse;
use crate::room::{Contents, Room};
use crate::transfer::{Conflicts, Entry, Mode, Phase, Transfer, Watch};
use crate::work::{Tools, Work};
use gf_contracts::ops::{OperationKind, OperationSummary, Origin, Resolution};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// A folder of its own for each test, with a recycle bin and a journal beside it.
pub struct Place {
    all: PathBuf,
    /// The folders directly inside pretend to be drives.
    pub drives: bool,
    pub bin: bool,
    /// The limit of the recycle bin, which deletes the oldest items when it is exceeded.
    pub limit: Option<u64>,
}

impl Place {
    pub fn new() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let temp = std::env::temp_dir().canonicalize().unwrap();
        let all = temp.join(format!("gf-ops-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&all);
        fs::create_dir_all(all.join("files")).unwrap();
        fs::create_dir_all(all.join("bin")).unwrap();
        Self {
            all,
            drives: false,
            bin: true,
            limit: None,
        }
    }

    pub fn at(&self, path: &str) -> PathBuf {
        let files = self.all.join("files");
        path.split('/')
            .fold(files, |folder, name| crate::paths::item(&folder, name))
    }

    /// Something of the application, not of the user.
    pub fn beside(&self, name: &str) -> PathBuf {
        self.all.join(name)
    }

    /// Creates files, and folders where the path ends with a slash.
    pub fn put(&self, items: &[&str]) {
        for item in items {
            let path = self.at(item);
            if item.ends_with('/') {
                fs::create_dir_all(path).unwrap();
            } else {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, format!("contents of {item}")).unwrap();
            }
        }
    }

    pub fn disk(&self) -> Arc<Faulty<Real>> {
        self.failing(0, Fault::Crash)
    }

    /// One that needs that long to rename something.
    pub fn slow(&self, delay: Duration) -> Arc<Faulty<Real>> {
        Arc::new(
            Faulty::new(self.real(), 0, Fault::Crash)
                .quick()
                .slow(delay),
        )
    }

    /// One that can fill up or disappear.
    pub fn frail(&self) -> Arc<Frail<Real>> {
        Arc::new(Frail::new(self.real()))
    }

    pub fn real(&self) -> Real {
        #[cfg(not(windows))]
        let real = Real::new(self.bin.then(|| self.all.join("bin")));
        #[cfg(windows)]
        let real = Real;
        real
    }

    pub fn failing(&self, at: usize, fault: Fault) -> Arc<Faulty<Real>> {
        let mut disk = Faulty::new(self.real(), at, fault).quick();
        if self.drives {
            disk = disk.with_drives(&self.at(""));
        }
        if let Some(limit) = self.limit {
            let bin = Some(self.all.join("bin"));
            disk = disk.with_bin(bin).with_purging_bin(limit);
        }
        Arc::new(disk)
    }

    pub fn journal_unrecovered(&self, disk: Arc<dyn Disk>) -> Journal {
        Journal::open_quick(&self.all.join("journal.db"), disk).unwrap()
    }

    /// As after a restart.
    pub fn journal(&self, disk: Arc<dyn Disk>) -> Journal {
        let journal = self.journal_unrecovered(disk);
        assert_eq!(journal.recover().unwrap().waiting, 0);
        journal
    }

    /// Undoes everything that can be undone after a restart, if there is something.
    pub fn undo(&self, what: &str) {
        let disk = self.disk();
        let journal = self.journal(disk.clone());
        if let Some(next) = journal.undoable().unwrap() {
            let effects = next.effects.clone();
            let (step, mut work) = reversal(next, false);
            let (result, _) = attempt(&mut work, &disk, &journal, step, None);
            // Only then, because there can be many of them.
            if result != Ok(vec![]) {
                panic!("{what}, {result:?}, {:#?}, {effects:#?}", self.tree());
            }
        }
    }

    /// Everything that the user sees, with contents. Folders have none.
    pub fn tree(&self) -> BTreeMap<String, String> {
        read(&self.at(""))
    }

    /// Contents of all files, also of those in the recycle bin where that belongs to the test.
    pub fn contents(&self) -> Vec<String> {
        let mut all: Vec<String> = self.tree().into_values().collect();
        all.extend(read(&self.all.join("bin")).into_values());
        all.retain(|text| !text.is_empty());
        all.sort();
        all.dedup();
        all
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.all);
    }
}

fn read(root: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut open = vec![root.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            let name = name.replace(std::path::MAIN_SEPARATOR, "/");
            if path.is_dir() {
                found.insert(format!("{name}/"), String::new());
                open.push(path);
            } else {
                found.insert(name, fs::read_to_string(path).unwrap());
            }
        }
    }
    found
}

/// Checks each of these in a thread of its own, because most of the time goes into waiting for the
/// disk. In all tests together only as many at once as there are processors: others that measure
/// time run beside them. Returns how many there were.
pub fn side_by_side<T: Send>(
    items: impl IntoIterator<Item = T>,
    check: impl Fn(T) + Sync,
) -> usize {
    static RUNNING: Mutex<usize> = Mutex::new(0);
    static ENDED: Condvar = Condvar::new();
    struct Turn;
    impl Turn {
        fn wait() -> Self {
            let most = std::thread::available_parallelism().map_or(4, |count| count.get());
            let running = RUNNING.lock().unwrap();
            let mut running = ENDED.wait_while(running, |count| *count >= most).unwrap();
            *running += 1;
            Self
        }
    }
    impl Drop for Turn {
        fn drop(&mut self) {
            // Also after a check that failed. Nothing panics while this is locked.
            *RUNNING.lock().unwrap() -= 1;
            ENDED.notify_one();
        }
    }
    let check = &check;
    std::thread::scope(|scope| {
        let start = |item| {
            scope.spawn(move || {
                let _turn = Turn::wait();
                check(item);
            })
        };
        let threads: Vec<_> = items.into_iter().map(start).collect();
        threads.len()
    })
}

/// Counts and notes what an operation reports.
#[derive(Default)]
pub struct Notes {
    total: AtomicI64,
    /// Items that were left as they are.
    pub skipped: AtomicU64,
    pub moved: Mutex<Vec<(PathBuf, PathBuf)>>,
    pub entry: String,
    /// Cancelled as soon as an item moved.
    cancel: Option<Arc<Control>>,
}

impl Watch for Notes {
    fn total(&self, items: i64, _: i64) {
        self.total.fetch_add(items, Ordering::Relaxed);
    }
    fn current(&self, _: &Path) {}
    fn phase(&self, _: Phase) {}
    fn conflicts(&self) {}
    fn created(&self, _: &Path) {}
    fn moved(&self, from: &Path, to: &Path) {
        let mut moved = self.moved.lock().unwrap();
        moved.push((from.to_owned(), to.to_owned()));
        if let Some(control) = &self.cancel {
            control.cancel();
        }
    }
    fn removed(&self, _: &Path) {}
}

/// The journal, until the power fails.
struct Recording<'a> {
    running: &'a Running,
    disk: &'a Faulty<Real>,
}

impl Recording<'_> {
    fn check(&self) -> Result<()> {
        if self.disk.crashed() {
            Err(ErrorCode::Internal.into())
        } else {
            Ok(())
        }
    }
}

impl Recorder for Recording<'_> {
    fn prefix(&self) -> &str {
        self.running.prefix()
    }
    fn staging(&self, folder: &Path) -> Result<()> {
        self.check()?;
        self.running.staging(folder)
    }
    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        self.check()?;
        let ids = self.running.announce(changes)?;
        if self.disk.crashed() {
            // Nothing was written, because the power failed before.
            let nothing: Vec<_> = ids.iter().map(|id| (*id, None)).collect();
            self.running.settle(&nothing)?;
        }
        self.check()?;
        Ok(ids)
    }
    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
        self.check()?;
        self.running.settle(results)
    }
    fn reversed(&self, effects: &[u64]) -> Result<()> {
        self.check()?;
        self.running.reversed(effects)
    }
    fn kept(&self, effect: u64, stamp: Stamp) -> Result<()> {
        self.check()?;
        self.running.kept(effect, stamp)
    }
    fn set_aside(&self, places: &[Aside]) -> Result<()> {
        self.check()?;
        self.running.set_aside(places)
    }
    fn nothing_aside(&self) -> Result<()> {
        self.check()?;
        self.running.nothing_aside()
    }
    fn refine(&self, effect: u64, parts: &[Effect]) -> Result<Vec<u64>> {
        self.check()?;
        self.running.refine(effect, parts)
    }
}

/// One attempt. After a crash the journal is left as it was then.
pub fn attempt(
    work: &mut dyn Work,
    disk: &Faulty<Real>,
    journal: &Journal,
    step: Step,
    rest: Option<Resolution>,
) -> (Result<Vec<ErrorInfo>>, Notes) {
    let control = Arc::new(Control::new(Arc::default()));
    carry_out(
        work,
        disk,
        journal,
        step,
        &asking(step, rest),
        &control,
        None,
    )
}

/// Carries something out for a user who agreed that files are lost which the recycle bin does not
/// take.
pub fn attempt_agreed(
    work: &mut dyn Work,
    disk: &Faulty<Real>,
    journal: &Journal,
) -> (Result<Vec<ErrorInfo>>, Notes) {
    let control = Arc::new(Control::new(Arc::default()));
    let conflicts = asking(Step::Do, Some(Resolution::Replace)).agreed();
    carry_out(work, disk, journal, Step::Do, &conflicts, &control, None)
}

/// Carries something out while a test decides about the conflicts.
pub fn attempt_deciding(
    work: &mut dyn Work,
    disk: &Faulty<Real>,
    journal: &Journal,
    conflicts: &Conflicts,
) -> (Result<Vec<ErrorInfo>>, Notes) {
    let control = Arc::new(Control::new(Arc::default()));
    carry_out(work, disk, journal, Step::Do, conflicts, &control, None)
}

fn asking(step: Step, rest: Option<Resolution>) -> Conflicts {
    let conflicts = Conflicts::new(rest);
    match step {
        Step::Do => conflicts.asking_first(),
        _ => conflicts,
    }
}

/// One attempt that is cancelled after the first change.
pub fn cancelled(work: &mut dyn Work, disk: &Faulty<Real>, journal: &Journal) -> Notes {
    let control = Arc::new(Control::new(Arc::default()));
    let cancel = Some(control.clone());
    let conflicts = asking(Step::Do, None);
    let (result, notes) = carry_out(work, disk, journal, Step::Do, &conflicts, &control, cancel);
    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
    notes
}

/// One attempt that is cancelled at a step of the disk.
pub fn cancelled_at(
    work: &mut dyn Work,
    disk: &Faulty<Real>,
    journal: &Journal,
    step: Step,
    rest: Option<Resolution>,
    at: usize,
) -> (Result<Vec<ErrorInfo>>, Notes) {
    let control = Arc::new(Control::new(Arc::default()));
    let cancel = control.clone();
    disk.at_step(at, move || cancel.cancel());
    carry_out(
        work,
        disk,
        journal,
        step,
        &asking(step, rest),
        &control,
        None,
    )
}

fn carry_out(
    work: &mut dyn Work,
    disk: &Faulty<Real>,
    journal: &Journal,
    step: Step,
    conflicts: &Conflicts,
    control: &Control,
    cancel: Option<Arc<Control>>,
) -> (Result<Vec<ErrorInfo>>, Notes) {
    let summary = OperationSummary {
        kind: OperationKind::Arrange,
        origin: Origin::User,
        source: None,
        target: None,
        chosen_items: 0,
        sample: None,
        sample_kind: None,
    };
    let running = journal.begin(&summary, step).unwrap();
    let notes = Notes {
        entry: running.entry().to_string(),
        cancel,
        ..Notes::default()
    };
    let recorder = Recording {
        running: &running,
        disk,
    };
    let contents = Contents::default();
    let room = Room::new(disk, &recorder, control, &contents);
    let result = work.run(&Tools {
        disk: &room,
        control,
        recorder: &recorder,
        watch: &notes,
        conflicts,
    });
    room.close();
    notes.skipped.store(control.skipped(), Ordering::Relaxed);
    if !disk.crashed() && journal.writes_left() > 0 {
        if result.is_ok() && !disk.reached() {
            let total = notes.total.load(Ordering::Relaxed);
            assert_eq!(control.items() as i64, total, "progress");
        }
        if disk.reached() {
            // What the fault left unfinished is finished as in the application.
            let finished = running.finish_unless(End::Done, 1, || disk.crashed());
            if finished.is_err() && !disk.crashed() {
                assert_eq!(journal.recover().unwrap().waiting, 0);
            }
        } else {
            let finished = running.finish_unless(End::Done, 1, || disk.crashed());
            assert!(finished.is_ok() || disk.crashed(), "{finished:?}");
        }
    }
    (result, notes)
}

/// The step for a reversal, and its work.
pub fn reversal(reversal: Reversal, redo: bool) -> (Step, Reverse) {
    let step = if redo { Step::Redo } else { Step::Undo };
    let work = Reverse::new(reversal.effects).redoing(redo);
    (step(reversal.entry), work)
}

/// Copies or moves with the transfer engine.
pub struct Transferring {
    pub mode: Mode,
    pub entries: Vec<Entry>,
}

impl Work for Transferring {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let transfer = Transfer {
            workers: 1,
            ..Transfer::new(tools, self.mode)
        };
        let outcome = transfer.run(std::mem::take(&mut self.entries), vec![]);
        let failures = outcome.failures.into_iter();
        Ok(failures.map(|failure| failure.error).collect())
    }
}
