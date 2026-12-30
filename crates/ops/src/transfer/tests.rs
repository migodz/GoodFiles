use super::*;
use crate::disk::faulty::{Fault, Faulty};
#[cfg(not(windows))]
use crate::disk::portable::Portable;
use crate::stamp::stamp_of;
use gf_contracts::ops::ConflictDecision;
use gf_runtime::Result;
use std::fs;
use std::io::{ErrorKind, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

const PREFIX: &str = "~gf-test-";

#[cfg(not(windows))]
type Real = Portable;
#[cfg(windows)]
type Real = crate::disk::windows::WindowsDisk;

fn real() -> Real {
    #[cfg(not(windows))]
    return Portable::new(None);
    #[cfg(windows)]
    return crate::disk::windows::WindowsDisk;
}

/// Creates a symbolic link, unless the user has no right to do that.
fn link(to: impl AsRef<Path>, at: &Path, _folder: bool) -> bool {
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::{symlink_dir, symlink_file};
        const NOT_HELD: i32 = 1314;
        let made = if _folder {
            symlink_dir(to, at)
        } else {
            symlink_file(to, at)
        };
        if let Err(e) = made {
            assert_eq!(e.raw_os_error(), Some(NOT_HELD), "{e}");
            return false;
        }
    }
    true
}

/// A folder of its own for each test.
struct Place(PathBuf);

impl Place {
    fn new() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("gf-transfer-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("bin")).unwrap();
        Self(folder)
    }

    fn at(&self, path: &str) -> PathBuf {
        let names = path.split('/').filter(|name| !name.is_empty());
        names.fold(self.0.clone(), |folder, name| folder.join(name))
    }

    /// Creates a file, and its folders.
    fn put(&self, path: &str, text: &str) {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.at(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn text_or_none(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.at(path)).ok()
    }

    fn has(&self, path: &str) -> bool {
        fs::symlink_metadata(self.at(path)).is_ok()
    }

    /// Paths and contents of all files below a folder.
    fn files(&self, folder: &str) -> Vec<(PathBuf, String)> {
        let mut found = vec![];
        let mut folders = vec![self.at(folder)];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten() {
                let path = entry.unwrap().path();
                if fs::symlink_metadata(&path).unwrap().is_dir() {
                    folders.push(path);
                } else {
                    found.push((path.clone(), fs::read_to_string(&path).unwrap_or_default()));
                }
            }
        }
        found.sort();
        found
    }

    fn disk(&self) -> Faulty<Real> {
        self.failing(0, Fault::Crash)
    }

    fn failing(&self, at: usize, fault: Fault) -> Faulty<Real> {
        Faulty::new(real(), at, fault)
            .with_bin(Some(self.at("bin")))
            .quick()
    }

    /// The folders `a` and `b` are drives.
    fn drives(&self) -> Faulty<Real> {
        self.disk().with_drives(&self.0)
    }

    /// Like [`Place::put`], with a date so many minutes ago.
    fn put_old(&self, path: &str, text: &str, minutes: u64) {
        self.put(path, text);
        let date = SystemTime::now() - Duration::from_secs(60 * minutes);
        let file = fs::File::options().write(true).open(self.at(path));
        file.unwrap().set_modified(date).unwrap();
    }

    fn entry(&self, source: &str, target: &str) -> Entry {
        Entry {
            source: self.at(source),
            target: self.at(target),
            decision: None,
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Follows a transfer and keeps its records.
#[derive(Default)]
struct Notes {
    items: AtomicI64,
    bytes: AtomicI64,
    staged: Mutex<Vec<PathBuf>>,
    /// Announced effects, and what became of them.
    effects: Mutex<Vec<(Effect, Option<Option<Effect>>)>>,
    seen: Mutex<Vec<String>>,
    phases: Mutex<Vec<Phase>>,
}

impl Notes {
    fn done(&self) -> Vec<Effect> {
        let effects = lock(&self.effects);
        effects.iter().filter_map(|(_, e)| e.clone()?).collect()
    }

    fn note(&self, what: &str, path: &Path) {
        let name = path.file_name().unwrap().to_string_lossy();
        lock(&self.seen).push(format!("{what} {name}"));
    }
}

impl Watch for Notes {
    fn total(&self, items: i64, bytes: i64) {
        self.items.fetch_add(items, Ordering::Relaxed);
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
    }
    fn current(&self, _: &Path) {}
    fn phase(&self, phase: Phase) {
        lock(&self.phases).push(phase);
    }
    fn conflicts(&self) {}
    fn created(&self, path: &Path) {
        self.note("created", path);
    }
    fn moved(&self, _: &Path, to: &Path) {
        self.note("moved", to);
    }
    fn removed(&self, path: &Path) {
        self.note("removed", path);
    }
}

struct Records<'a> {
    notes: &'a Notes,
    lost: &'a (dyn Fn() -> bool + Sync),
}

impl Records<'_> {
    fn check(&self) -> Result<()> {
        if (self.lost)() {
            return Err(ErrorCode::Internal.into());
        }
        Ok(())
    }
}

impl Recorder for Records<'_> {
    fn prefix(&self) -> &str {
        PREFIX
    }
    fn staging(&self, folder: &Path) -> Result<()> {
        self.check()?;
        lock(&self.notes.staged).push(folder.to_owned());
        Ok(())
    }
    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        self.check()?;
        let mut all = lock(&self.notes.effects);
        let first = all.len() as u64;
        all.extend(changes.iter().map(|(effect, _)| (effect.clone(), None)));
        Ok((first..all.len() as u64).collect())
    }
    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
        self.check()?;
        let mut all = lock(&self.notes.effects);
        for (id, result) in results {
            let slot = &mut all[*id as usize].1;
            assert!(slot.is_none(), "settled twice");
            *slot = Some(result.clone());
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Way {
    mode: Mode,
    verify: bool,
    rest: Option<Resolution>,
    workers: usize,
}

const COPY: Way = Way {
    mode: Mode::Copy,
    verify: false,
    rest: None,
    workers: 2,
};
const MOVE: Way = Way {
    mode: Mode::Move,
    ..COPY
};

impl Way {
    fn rest(self, rest: Resolution) -> Self {
        Self {
            rest: Some(rest),
            ..self
        }
    }

    fn run(self, disk: &dyn Disk, entries: Vec<Entry>) -> (Outcome, Notes) {
        self.run_again(disk, &Conflicts::new(self.rest), entries, vec![])
    }

    fn run_again(
        self,
        disk: &dyn Disk,
        conflicts: &Conflicts,
        entries: Vec<Entry>,
        folders: Vec<Opened>,
    ) -> (Outcome, Notes) {
        let notes = Notes::default();
        let control = Control::new(Arc::default());
        let lost = || false;
        let outcome = self.run_with(&control, disk, conflicts, entries, folders, &notes, &lost);
        let (items, bytes) = (control.items() as i64, control.bytes() as i64);
        assert_eq!(items, notes.items.load(Ordering::Relaxed), "items");
        assert_eq!(bytes, notes.bytes.load(Ordering::Relaxed), "bytes");
        (outcome, notes)
    }

    #[allow(clippy::too_many_arguments, reason = "a test says all of it")]
    fn run_with(
        self,
        control: &Control,
        disk: &dyn Disk,
        conflicts: &Conflicts,
        entries: Vec<Entry>,
        folders: Vec<Opened>,
        notes: &Notes,
        lost: &(dyn Fn() -> bool + Sync),
    ) -> Outcome {
        let outcome = Transfer {
            disk,
            control,
            recorder: &Records { notes, lost },
            watch: notes,
            conflicts,
            mode: self.mode,
            verify: self.verify,
            workers: self.workers,
            names: None,
            exact: None,
        }
        .run(entries, folders);
        if !lost() {
            let effects = lock(&notes.effects);
            assert!(effects.iter().all(|(_, e)| e.is_some()), "all settled");
        }
        outcome
    }
}

/// Returns the new date.
fn make_old(place: &Place, folder: &str) -> i64 {
    let folder = place.at(folder);
    let disk = place.disk();
    let facts = disk.facts(&folder).unwrap();
    let old = Facts {
        modified: 126_444_736_000_000_000,
        ..facts
    };
    disk.finish_folder(&folder, &old).unwrap();
    disk.facts(&folder).unwrap().modified
}

fn codes(outcome: &Outcome) -> Vec<ErrorCode> {
    outcome.failures.iter().map(|f| f.error.code).collect()
}

/// Every stamp that was recorded is what the disk says.
fn check_stamps(place: &Place, notes: &Notes) {
    let control = Control::new(Arc::default());
    for effect in notes.done() {
        if let Effect::Created { path, stamp, .. }
        | Effect::Moved {
            to: path, stamp, ..
        } = effect
        {
            let now = stamp_of(&place.disk(), &path, &mut || control.check()).unwrap();
            assert_eq!(now, stamp, "{}", path.display());
        }
    }
}

fn no_temporary_files(place: &Place) {
    let left = place.files("");
    let left: Vec<_> = left
        .iter()
        .filter(|(path, _)| path.to_string_lossy().contains(PREFIX))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_folder_is_copied_with_everything_inside() {
    let place = Place::new();
    place.put("from/照片/a.txt", "a");
    place.put("from/照片/deep/b.txt", "bb");
    fs::create_dir_all(place.at("from/照片/empty")).unwrap();
    fs::create_dir(place.at("to")).unwrap();
    let from = place.at("from");
    let links = link("a.txt", &place.at("from/照片/link"), false)
        && link(&from, &place.at("from/照片/root"), true);
    let old = make_old(&place, "from/照片");

    let entry = place.entry("from/照片", "to/照片");
    let (outcome, notes) = COPY.run(&place.disk(), vec![entry]);
    assert!(outcome.failures.is_empty() && !notes.done().is_empty());
    assert_eq!(place.text("to/照片/deep/b.txt"), "bb");
    assert!(place.at("to/照片/empty").is_dir());
    // Links stay links and are not followed.
    if links {
        let link = |name: &str| fs::read_link(place.at(name)).unwrap();
        assert_eq!(link("to/照片/link"), Path::new("a.txt"));
        assert_eq!(link("to/照片/root"), link("from/照片/root"));
    }
    assert_eq!(place.text("from/照片/a.txt"), "a");
    let new = place.disk().facts(&place.at("to/照片")).unwrap();
    assert!(new.modified > old, "a copied folder counts as changed now");
    assert_eq!(notes.done().len(), 1);
    assert_eq!(*lock(&notes.seen), ["created 照片"]);
    check_stamps(&place, &notes);
    no_temporary_files(&place);
}

#[test]
fn many_small_files_are_copied_in_parallel() {
    let place = Place::new();
    for i in 0..2000 {
        place.put(&format!("from/{}/{i}.txt", i % 7), &format!("text {i}"));
    }
    fs::create_dir(place.at("to")).unwrap();
    let way = Way { workers: 8, ..COPY };
    let entry = place.entry("from", "to/copy");
    let (outcome, notes) = way.run(&place.disk(), vec![entry]);
    assert!(outcome.failures.is_empty());
    let texts = |folder| {
        let files = place.files(folder).into_iter();
        files.map(|(_, text)| text).collect::<Vec<_>>()
    };
    assert_eq!(texts("from"), texts("to/copy"));
    check_stamps(&place, &notes);
}

#[test]
fn moving_renames_on_one_drive_and_copies_to_another() {
    for drives in [false, true] {
        let place = Place::new();
        place.put("a/folder/x.txt", "x");
        place.put("a/one.txt", "one");
        let old = make_old(&place, "a/folder");
        fs::create_dir(place.at("b")).unwrap();
        let mut disk = place.disk();
        if drives {
            disk = disk.with_drives(&place.0);
        }
        let entries = vec![
            place.entry("a/folder", "b/folder"),
            place.entry("a/one.txt", "b/one.txt"),
        ];
        let (outcome, notes) = MOVE.run(&disk, entries);
        let new = place.disk().facts(&place.at("b/folder")).unwrap();
        assert_eq!(new.modified, old, "a moved folder keeps its date");
        assert!(outcome.failures.is_empty());
        assert_eq!(place.text("b/folder/x.txt"), "x");
        assert_eq!(place.text("b/one.txt"), "one");
        assert_eq!(fs::read_dir(place.at("a")).unwrap().count(), 0);
        let mut seen = lock(&notes.seen).clone();
        seen.sort();
        assert_eq!(seen, ["moved folder", "moved one.txt"]);
        let copied = notes.bytes.load(Ordering::Relaxed);
        assert_eq!(copied, if drives { 4 } else { 0 });
        assert_eq!(notes.done().len(), 2);
        if drives {
            check_stamps(&place, &notes);
        }
    }
}

#[test]
fn a_folder_cannot_go_into_itself_or_replace_the_folder_that_contains_it() {
    let place = Place::new();
    place.put("a/b/a/x.txt", "x");
    let mut targets = vec!["a/b/copy", "a/copy"];
    if link(place.at("a/b"), &place.at("way"), true) {
        targets.push("way/copy");
    }
    // Drives that do not number their items leave only the paths.
    for (way, numbers) in [(COPY, true), (MOVE, true), (COPY, false), (MOVE, false)] {
        let disk = if numbers {
            place.disk()
        } else {
            place.disk().unnumbered()
        };
        for target in &targets {
            let (outcome, _) = way.run(&disk, vec![place.entry("a", target)]);
            assert_eq!(codes(&outcome), [ErrorCode::Unsupported], "{target}");
        }
        let mut entry = place.entry("a/b/a", "a");
        entry.decision = Some(Resolution::Replace.into());
        let (outcome, _) = way.run(&disk, vec![entry]);
        assert_eq!(codes(&outcome), [ErrorCode::Unsupported]);
    }
    assert_eq!(place.files("a").len(), 1);
}

#[test]
fn a_copy_beside_the_original_gets_a_number_and_a_move_there_does_nothing() {
    let place = Place::new();
    place.put("a.txt", "a");
    place.put("a (2).txt", "other");
    place.put("f/x", "x");
    let entries = || vec![place.entry("a.txt", "a.txt"), place.entry("f", "f")];
    let (outcome, notes) = MOVE.run(&place.disk(), entries());
    assert!(outcome.failures.is_empty() && notes.done().is_empty());
    let (outcome, notes) = COPY.run(&place.disk(), entries());
    assert!(outcome.failures.is_empty());
    assert_eq!(place.text("a (3).txt"), "a");
    assert_eq!(place.text("a (2).txt"), "other");
    assert_eq!(place.text("f (2)/x"), "x");
    check_stamps(&place, &notes);
}

/// Sources and an existing target with the same names.
fn conflicting() -> Place {
    let place = Place::new();
    place.put("a/f/new.txt", "incoming new");
    place.put("a/f/same.txt", "incoming same");
    place.put("a/f/sub/x.txt", "incoming x");
    place.put("b/f/same.txt", "existing same");
    place.put("b/f/sub/y.txt", "existing y");
    place
}

#[test]
fn decisions_for_all_conflicts() {
    use Resolution::{KeepBoth, KeepNewer, Merge, Replace, Skip};
    let old = SystemTime::now() - Duration::from_secs(60);
    for way in [COPY, MOVE] {
        for (rest, newer) in [
            (Replace, true),
            (KeepBoth, true),
            (Skip, true),
            (KeepNewer, true),
            (KeepNewer, false),
        ] {
            let place = conflicting();
            let older = if newer {
                "b/f/same.txt"
            } else {
                "a/f/same.txt"
            };
            let file = fs::File::options().write(true).open(place.at(older));
            file.unwrap().set_modified(old).unwrap();
            let entry = place.entry("a/f", "b/f");
            let (outcome, notes) = way.rest(rest).run(&place.disk(), vec![entry]);
            assert!(outcome.failures.is_empty());
            check_stamps_of_files(&place, &notes);
            assert_eq!(place.text("b/f/sub/y.txt"), "existing y");
            match rest {
                Replace | KeepNewer | Merge => {
                    let taken = rest == Replace || newer;
                    let text = if taken {
                        "incoming same"
                    } else {
                        "existing same"
                    };
                    assert_eq!(place.text("b/f/same.txt"), text);
                    assert_eq!(place.text("b/f/sub/x.txt"), "incoming x");
                    // What was replaced is in the recycle bin.
                    assert_eq!(place.files("bin").len(), usize::from(taken));
                    assert_eq!(place.has("a/f"), !(way.mode == Mode::Move) || !taken);
                }
                KeepBoth => {
                    assert_eq!(place.text("b/f (2)/same.txt"), "incoming same");
                    assert_eq!(place.text("b/f/same.txt"), "existing same");
                    assert!(!place.has("b/f/new.txt"));
                }
                Skip => {
                    assert!(!place.has("b/f/new.txt") && place.has("a/f/new.txt"));
                    assert!(notes.done().is_empty());
                }
            }
        }
    }
}

fn check_stamps_of_files(place: &Place, notes: &Notes) {
    for effect in notes.done() {
        if let Effect::Created { path, stamp, .. }
        | Effect::Moved {
            to: path, stamp, ..
        } = effect
        {
            let facts = place.disk().facts(&path).unwrap();
            if !facts.is_folder() {
                assert_eq!(Stamp::of(Path::new(""), &facts), stamp);
            }
        }
    }
}

#[test]
fn the_user_is_asked_and_other_work_goes_on() {
    let place = conflicting();
    place.put("a/free.txt", "free");
    place.put("a/f/big.txt", "same text");
    place.put("b/f/big.txt", "same text");
    // A file where a folder arrives.
    place.put("a/mixed/x.txt", "mixed");
    place.put("b/mixed", "a file");
    let disk = place.disk();
    let control = Control::new(Arc::default());
    let conflicts = Conflicts::new(None);
    let notes = Notes::default();
    let lost = || false;
    let transfer = Transfer {
        disk: &disk,
        control: &control,
        recorder: &Records {
            notes: &notes,
            lost: &lost,
        },
        watch: &notes,
        conflicts: &conflicts,
        mode: Mode::Copy,
        verify: true,
        workers: 2,
        names: None,
        exact: None,
    };
    let until = |what: &dyn Fn() -> bool| {
        for _ in 0..500 {
            if what() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("nothing happened");
    };
    let asked = |name: &str| {
        let open = conflicts.open(100);
        let found = open.into_iter().find(|c| c.existing.path.ends_with(name));
        found.unwrap()
    };
    let decide = |name: &str, resolution| {
        let conflict = asked(name).id;
        let decision = ConflictDecision {
            conflict,
            resolution,
        };
        conflicts.decide(&[decision], None)
    };
    std::thread::scope(|scope| {
        let entries = vec![
            place.entry("a/f", "b/f"),
            place.entry("a/mixed", "b/mixed"),
            place.entry("a/free.txt", "b/free.txt"),
        ];
        let running = scope.spawn(|| transfer.run(entries, vec![]));
        until(&|| lock(&notes.phases).last() == Some(&Phase::NeedsDecision));
        assert_eq!(place.text("b/free.txt"), "free");
        assert_eq!(conflicts.open(100).len(), 2);
        assert_eq!(conflicts.open(1).len(), 1);

        // Impossible, and leaves everything open.
        let error = decide("mixed", Resolution::Merge).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        decide("f", Resolution::Merge).unwrap();
        until(&|| conflicts.open(9).iter().any(|c| c.identical == Some(true)));
        assert_eq!(place.text("b/f/new.txt"), "incoming new");
        assert_eq!(asked("big.txt").identical, Some(true));

        // Replaces files, but nothing by a folder.
        conflicts.decide(&[], Some(Resolution::Replace)).unwrap();
        until(&|| place.has("b/f/sub/x.txt") && conflicts.open(9).len() == 1);
        assert_eq!(place.text("b/mixed"), "a file");
        decide("mixed", Resolution::Replace).unwrap();
        let outcome = running.join().unwrap();
        assert!(outcome.failures.is_empty());
    });
    assert_eq!(place.text("b/mixed/x.txt"), "mixed");
    assert_eq!(place.text("b/f/same.txt"), "incoming same");
    assert_eq!(place.files("bin").len(), 3);
    assert_eq!(control.items() as i64, notes.items.load(Ordering::Relaxed));
}

#[test]
fn without_a_recycle_bin_files_are_replaced_and_folders_are_not() {
    for way in [COPY, MOVE] {
        let place = conflicting();
        let disk = place.disk().with_bin(None);
        let mut entry = place.entry("a/f", "b/f");
        entry.decision = Some(Resolution::Replace.into());
        let (outcome, notes) = way.run(&disk, vec![entry]);
        assert_eq!(codes(&outcome), [ErrorCode::NoRecycleBin]);
        assert!(notes.done().is_empty());
        assert_eq!(place.files("b").len(), 2);

        let entry = place.entry("a/f/same.txt", "b/f/same.txt");
        let way = way.rest(Resolution::Replace);
        let (outcome, notes) = way.run(&disk, vec![entry]);
        assert!(outcome.failures.is_empty() && notes.done().is_empty());
        assert!(notes.done().is_empty());
        assert_eq!(place.text("b/f/same.txt"), "incoming same");
    }
}

#[test]
fn a_cancelled_transfer_leaves_only_complete_files() {
    let place = Place::new();
    for i in 0..300 {
        place.put(&format!("a/{i}.txt"), "text");
    }
    fs::create_dir(place.at("b")).unwrap();
    let disk = place.drives();
    let control = Control::new(Arc::default());
    control.pause();
    let notes = Notes::default();
    let conflicts = Conflicts::new(None);
    let transfer = Transfer {
        disk: &disk,
        control: &control,
        recorder: &Records {
            notes: &notes,
            lost: &|| false,
        },
        watch: &notes,
        conflicts: &conflicts,
        mode: Mode::Move,
        verify: false,
        workers: 4,
        names: None,
        exact: None,
    };
    std::thread::scope(|scope| {
        let running = scope.spawn(|| transfer.run(vec![place.entry("a", "b/a")], vec![]));
        control.resume();
        while control.items() < 20 && !running.is_finished() {
            std::thread::yield_now();
        }
        control.cancel();
        let start = Instant::now();
        let outcome = running.join().unwrap();
        // Far less than the rest would take, and enough for a busy machine.
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(outcome.failures.is_empty());
    });
    no_temporary_files(&place);
    check_stamps(&place, &notes);
    // Every file is in exactly one place.
    let files = [place.files("a"), place.files("b")].concat();
    assert_eq!(files.len(), 300);
    assert!(files.iter().all(|(_, text)| text == "text"));
}

/// What a test does with the files of [`conflicting`].
struct Case {
    way: Way,
    drives: bool,
    bin: bool,
}

const CASES: [Case; 5] = {
    const REPLACE: Option<Resolution> = Some(Resolution::Replace);
    const ONE: Way = Way {
        workers: 1,
        rest: REPLACE,
        ..COPY
    };
    const MOVING: Way = Way {
        mode: Mode::Move,
        verify: true,
        ..ONE
    };
    const fn case(way: Way, drives: bool, bin: bool) -> Case {
        Case { way, drives, bin }
    }
    [
        case(ONE, false, true),
        case(MOVING, false, true),
        case(MOVING, true, true),
        case(ONE, false, false),
        case(MOVING, true, false),
    ]
};

impl Case {
    /// Files, a new folder and a folder to merge.
    fn place(&self) -> Place {
        let place = conflicting();
        place.put("a/new/deep/z.txt", "incoming z");
        place.put("a/one.txt", "incoming one");
        place
    }

    fn entries(place: &Place) -> Vec<Entry> {
        ["f", "new", "one.txt"]
            .map(|name| place.entry(&format!("a/{name}"), &format!("b/{name}")))
            .into()
    }

    fn disk(&self, place: &Place, at: usize, fault: Fault) -> Faulty<Real> {
        let bin = self.bin.then(|| place.at("bin"));
        let disk = Faulty::new(real(), at, fault).with_bin(bin).quick();
        if self.drives {
            disk.with_drives(&place.0)
        } else {
            disk
        }
    }

    /// Everything is somewhere, and nothing incomplete has a real name.
    fn check(&self, place: &Place, step: usize) {
        let all = place.files("");
        let texts = [
            "incoming new",
            "incoming same",
            "incoming x",
            "incoming z",
            "incoming one",
            "existing y",
        ];
        for text in texts {
            assert!(all.iter().any(|(_, t)| t == text), "step {step}: {text}");
        }
        let replaced = all.iter().any(|(_, text)| text == "existing same");
        assert!(replaced || !self.bin, "step {step}: replaced file");
        for (path, text) in &all {
            let known = texts.contains(&&**text) || text == "existing same";
            assert!(known, "step {step}: {} has {text:?}", path.display());
        }
    }
}

/// What the journal does after a crash.
fn recover(notes: &Notes) {
    let mut folders = lock(&notes.staged).clone();
    let mut new = vec![];
    for (effect, _) in lock(&notes.effects).iter() {
        if let Effect::Created { path, .. } | Effect::Moved { to: path, .. } = effect {
            new.push(path.clone());
        }
    }
    while let Some(folder) = new.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                new.push(path);
            }
        }
        folders.push(folder);
    }
    for folder in folders {
        for entry in fs::read_dir(folder).into_iter().flatten() {
            let entry = entry.unwrap();
            if entry.file_name().to_string_lossy().starts_with(PREFIX) {
                fs::remove_file(entry.path()).unwrap();
            }
        }
    }
}

/// Runs a test for step 1, 2, 3 and so on, several at once, until it returns `false` because
/// the work ended before the step. Returns the number of steps.
fn every_step(test: impl Fn(usize) -> bool + Sync) -> usize {
    let next = AtomicUsize::new(1);
    let end = AtomicBool::new(false);
    let threads = std::thread::available_parallelism().map_or(4, |threads| threads.get() * 2);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while !end.load(Ordering::Relaxed) {
                    if !test(next.fetch_add(1, Ordering::Relaxed)) {
                        end.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let steps = next.into_inner() - threads;
    assert!(steps > 20, "{steps}");
    steps
}

#[test]
fn nothing_is_lost_when_the_power_fails_at_any_step() {
    for case in CASES {
        every_step(|step| {
            let place = case.place();
            let disk = case.disk(&place, step, Fault::Crash);
            let notes = Notes::default();
            let entries = Case::entries(&place);
            let crashed = || disk.crashed();
            let control = Control::new(Arc::default());
            let conflicts = Conflicts::new(case.way.rest);
            case.way.run_with(
                &control,
                &disk,
                &conflicts,
                entries,
                vec![],
                &notes,
                &crashed,
            );
            recover(&notes);
            case.check(&place, step);
            no_temporary_files(&place);
            disk.reached()
        });
    }
}

#[test]
fn a_transfer_can_be_cancelled_at_any_step() {
    for case in CASES {
        every_step(|step| {
            let place = case.place();
            let control = Arc::new(Control::new(Arc::default()));
            let cancel = control.clone();
            let disk = case.disk(&place, step, Fault::Call);
            let disk = disk.calling(move || cancel.cancel());
            let notes = Notes::default();
            let entries = Case::entries(&place);
            let conflicts = Conflicts::new(case.way.rest);
            let lost = || false;
            let way = case.way;
            let outcome = way.run_with(&control, &disk, &conflicts, entries, vec![], &notes, &lost);
            assert_eq!(codes(&outcome), [], "step {step}");
            case.check(&place, step);
            // Without the recovery that follows a crash.
            no_temporary_files(&place);
            check_stamps_of_files(&place, &notes);
            assert!(place.has("b/f/same.txt"), "step {step}");
            for name in ["f/new.txt", "f/same.txt", "new/deep/z.txt", "one.txt"] {
                let sources = usize::from(place.has(&format!("a/{name}")));
                let copies = place.text_or_none(&format!("b/{name}"));
                let copies = usize::from(copies.is_some_and(|text| text.starts_with("incoming")));
                let both = way.mode == Mode::Copy && sources == 1;
                assert!(both || sources + copies == 1, "step {step}: {name}");
            }
            disk.reached()
        });
    }
}

#[test]
fn after_an_error_at_any_step_another_attempt_completes_the_work() {
    for case in CASES {
        for kind in [ErrorKind::PermissionDenied, ErrorKind::StorageFull] {
            every_step(|step| {
                let place = case.place();
                let disk = case.disk(&place, step, Fault::Error(kind));
                let notes = Notes::default();
                let lost = || false;
                // Counting ahead leaves out what cannot be read, so progress is not checked.
                let control = Control::new(Arc::default());
                let entries = Case::entries(&place);
                let way = case.way;
                let conflicts = Conflicts::new(way.rest);
                let first =
                    way.run_with(&control, &disk, &conflicts, entries, vec![], &notes, &lost);
                case.check(&place, step);
                // Replaced or put back, never just gone.
                assert!(place.has("b/f/same.txt"), "step {step}");

                let entries = first.failures.into_iter().map(|f| f.entry).collect();
                let again = Notes::default();
                let conflicts = conflicts.again();
                let folders = first.folders;
                let second =
                    way.run_with(&control, &disk, &conflicts, entries, folders, &again, &lost);
                assert_eq!(codes(&second), [], "step {step}");
                recover(&notes);
                case.check(&place, step);
                no_temporary_files(&place);
                for name in ["f/new.txt", "f/sub/x.txt", "new/deep/z.txt", "one.txt"] {
                    assert!(place.has(&format!("b/{name}")), "step {step}: {name}");
                }
                assert_eq!(place.text("b/f/same.txt"), "incoming same", "step {step}");
                if way.mode == Mode::Move {
                    let left = fs::read_dir(place.at("a")).unwrap().count();
                    assert_eq!(left, 0, "step {step}");
                }
                disk.reached()
            });
        }
    }
}

/// Files with the same name in three folders, and an existing one.
fn same_names() -> (Place, Vec<Entry>) {
    let place = Place::new();
    place.put_old("a/one/x.txt", "first", 3);
    place.put_old("a/two/x.txt", "second", 2);
    place.put_old("a/three/x.txt", "third", 1);
    place.put_old("a/one/f/y.txt", "first y", 3);
    place.put_old("a/two/f/y.txt", "second y", 2);
    fs::create_dir_all(place.at("b/f")).unwrap();
    let entries = ["one/x.txt", "two/x.txt", "three/x.txt", "one/f", "two/f"].map(|source| {
        let name = source.rsplit('/').next().unwrap();
        place.entry(&format!("a/{source}"), &format!("b/{name}"))
    });
    (place, entries.into())
}

#[test]
fn sources_with_the_same_name_never_replace_each_other() {
    for mode in [Mode::Copy, Mode::Move] {
        for rest in [Resolution::Replace, Resolution::KeepNewer] {
            for (drives, bin, workers, numbers) in [
                (false, true, 1, true),
                (true, true, 8, true),
                (true, false, 8, true),
                (true, false, 1, false),
            ] {
                let (place, entries) = same_names();
                place.put_old("b/x.txt", "existing", 60);
                let mut disk = place.disk();
                if drives {
                    disk = place.drives();
                }
                if !bin {
                    disk = disk.with_bin(None);
                }
                if !numbers {
                    disk = disk.unnumbered();
                }
                let way = Way {
                    mode,
                    workers,
                    ..COPY
                };
                let (outcome, notes) = way.rest(rest).run(&disk, entries);
                assert_eq!(codes(&outcome), []);
                let mut texts: Vec<_> = place.files("b").into_iter().map(|(_, t)| t).collect();
                texts.sort();
                assert_eq!(texts, ["first", "first y", "second", "second y", "third"]);
                assert_eq!(place.files("bin").len(), usize::from(bin));
                check_stamps_of_files(&place, &notes);
            }
        }
    }
}

#[test]
fn sources_that_only_differ_in_their_contents_never_replace_each_other() {
    let date = SystemTime::now() - Duration::from_secs(60);
    // Both can be judged before one of them arrives, but need not be.
    for _ in 0..20 {
        let place = Place::new();
        for (path, text) in [("a/x", "one"), ("c/x", "two"), ("b/x", "old")] {
            place.put(path, text);
            let file = fs::File::options().write(true).open(place.at(path));
            file.unwrap().set_modified(date).unwrap();
        }
        // Neither numbers nor sizes and dates tell the files apart.
        let disk = place.disk().unnumbered().with_bin(None);
        let entries = vec![place.entry("a/x", "b/x"), place.entry("c/x", "b/x")];
        let way = COPY.rest(Resolution::Replace);
        let (outcome, _) = way.run(&disk, entries);
        assert_eq!(codes(&outcome), []);
        let mut texts: Vec<_> = place.files("b").into_iter().map(|(_, t)| t).collect();
        texts.sort();
        assert_eq!(texts, ["one", "two"]);
    }
}

#[test]
fn a_new_folder_takes_in_a_second_one_without_losing_files() {
    for rest in [Resolution::Replace, Resolution::KeepNewer] {
        let (place, entries) = same_names();
        fs::remove_dir(place.at("b/f")).unwrap();
        let disk = place.drives().with_bin(None);
        let (outcome, _) = MOVE.rest(rest).run(&disk, entries);
        assert_eq!(codes(&outcome), []);
        assert_eq!(place.files("b").len(), 5);
        assert!(place.files("a").is_empty());
    }
}

#[test]
fn another_attempt_knows_what_the_first_one_brought() {
    let (place, mut entries) = same_names();
    let second = entries.remove(1);
    let conflicts = Conflicts::new(Some(Resolution::Replace));
    let disk = place.drives().with_bin(None);
    let first = entries.remove(0);
    let (outcome, _) = MOVE.run_again(&disk, &conflicts, vec![first], vec![]);
    assert_eq!(codes(&outcome), []);
    let (outcome, _) = MOVE.run_again(&disk, &conflicts.again(), vec![second], vec![]);
    assert_eq!(codes(&outcome), []);
    assert_eq!(place.text("b/x.txt"), "first");
    assert_eq!(place.text("b/x (2).txt"), "second");
}

#[test]
fn a_decision_for_all_stays_one_when_the_work_is_tried_again() {
    let place = Place::new();
    place.put_old("a/x.txt", "incoming", 5);
    place.put_old("b/x.txt", "existing", 60);
    let entries = vec![place.entry("a/x.txt", "b/x.txt")];
    // The copy fails after its name was judged.
    let failing = |at| place.failing(at, Fault::Error(ErrorKind::StorageFull));
    let way = COPY.rest(Resolution::KeepNewer);
    let mut failed = 0;
    for at in 1..12 {
        let disk = failing(at);
        let conflicts = Conflicts::new(way.rest);
        let (outcome, _) = way.run_again(&disk, &conflicts, entries.clone(), vec![]);
        for failure in outcome.failures {
            failed += 1;
            assert_eq!(failure.entry.decision, None);
            // Somebody changes the existing file before the next attempt.
            place.put("b/x.txt", "changed");
            let again = vec![failure.entry];
            let (outcome, _) = way.run_again(&place.disk(), &conflicts.again(), again, vec![]);
            assert!(outcome.failures.is_empty());
            assert_eq!(place.text("b/x.txt"), "changed", "step {at}");
        }
        place.put_old("b/x.txt", "existing", 60);
    }
    assert!(failed > 3);
}

#[test]
fn only_the_file_that_was_judged_is_replaced() {
    for bin in [true, false] {
        for rest in [Resolution::KeepNewer, Resolution::Replace] {
            let place = Place::new();
            place.put_old("a/x.txt", "incoming", 5);
            place.put_old("b/x.txt", "existing", 60);
            let existing = place.at("b/x.txt");
            let changes = AtomicUsize::new(0);
            // The user saves the file while its new version is being copied.
            let disk = place.disk().after_copy(move |_, _| {
                if changes.fetch_add(1, Ordering::Relaxed) == 0 {
                    fs::write(&existing, "work of today").unwrap();
                }
            });
            let disk = if bin { disk } else { disk.with_bin(None) };
            let entry = place.entry("a/x.txt", "b/x.txt");
            let (outcome, _) = COPY.rest(rest).run(&disk, vec![entry]);
            assert!(outcome.failures.is_empty());
            if rest == Resolution::KeepNewer {
                assert_eq!(place.text("b/x.txt"), "work of today");
                assert!(place.files("bin").is_empty());
            } else {
                // Everything was to be replaced, whatever it is.
                assert_eq!(place.text("b/x.txt"), "incoming");
            }
            no_temporary_files(&place);
        }
    }
}

#[test]
fn a_decision_about_one_file_does_not_hold_for_another_one() {
    let place = Place::new();
    place.put("a/x.txt", "incoming");
    place.put("b/x.txt", "existing");
    let about = place.disk().facts(&place.at("b/x.txt")).unwrap();
    place.put("b/x.txt", "somebody else's");
    let mut entry = place.entry("a/x.txt", "b/x.txt");
    entry.decision = Some(Decision {
        resolution: Resolution::Replace,
        about: Some(about),
    });
    // Decided for all others: that is what counts now.
    let way = COPY.rest(Resolution::Skip);
    let (outcome, _) = way.run(&place.disk(), vec![entry.clone()]);
    assert!(outcome.failures.is_empty());
    assert_eq!(place.text("b/x.txt"), "somebody else's");

    let about = place.disk().facts(&place.at("b/x.txt")).unwrap();
    entry.decision = Some(Decision {
        resolution: Resolution::Replace,
        about: Some(about),
    });
    let (outcome, _) = way.run(&place.disk(), vec![entry]);
    assert!(outcome.failures.is_empty());
    assert_eq!(place.text("b/x.txt"), "incoming");
}

/// Changes a copy without changing its size or date.
fn spoil(copy: &Path) {
    let date = fs::metadata(copy).unwrap().modified().unwrap();
    let mut file = fs::File::options().write(true).open(copy).unwrap();
    file.write_all(b"?").unwrap();
    file.set_modified(date).unwrap();
}

#[test]
fn a_wrong_copy_is_removed_and_the_original_stays() {
    fn longer(_: &Path, copy: &Path) {
        let mut file = fs::File::options().append(true).open(copy).unwrap();
        file.write_all(b"more").unwrap();
    }
    fn other(_: &Path, copy: &Path) {
        spoil(copy);
    }
    let verified = |way: Way| Way {
        verify: true,
        ..way
    };
    type Spoil = fn(&Path, &Path);
    let cases: [(Way, Spoil); 4] = [
        (verified(COPY), other),
        (verified(MOVE), other),
        (verified(COPY), longer),
        // Noticed without comparing.
        (MOVE, longer),
    ];
    for (way, spoil) in cases {
        for text in ["text".to_owned(), "large ".repeat(400_000)] {
            let place = Place::new();
            place.put("a/x.txt", &text);
            place.put("a/f/y.txt", &text);
            place.put("b/x.txt", "existing");
            let disk = place.drives().after_copy(spoil);
            let entries = vec![place.entry("a/x.txt", "b/x.txt"), place.entry("a/f", "b/f")];
            let (outcome, notes) = way.rest(Resolution::Replace).run(&disk, entries);
            assert_eq!(codes(&outcome), [ErrorCode::VerificationFailed; 2]);
            assert!(place.text("a/x.txt") == text && place.text("a/f/y.txt") == text);
            assert_eq!(place.text("b/x.txt"), "existing");
            assert_eq!(place.files("b").len(), 1);
            assert!(place.files("bin").is_empty());
            check_stamps_of_files(&place, &notes);
        }
    }
}

#[test]
fn verified_copies_of_links_are_links() {
    let place = Place::new();
    place.put("a/f/x.txt", "x");
    let made = link("x.txt", &place.at("a/f/file"), false)
        && link("missing", &place.at("a/f/nowhere"), false)
        && link("..", &place.at("a/f/folder"), true);
    if !made {
        return;
    }
    let to = |name: &str| fs::read_link(place.at(name)).unwrap();
    let targets = ["file", "nowhere", "folder"].map(|name| to(&format!("a/f/{name}")));
    for mode in [Mode::Copy, Mode::Move] {
        let way = Way {
            mode,
            verify: true,
            ..COPY
        };
        let name = if mode == Mode::Copy { "c" } else { "d" };
        let entry = place.entry("a/f", &format!("b/{name}"));
        fs::create_dir_all(place.at("b")).unwrap();
        let (outcome, notes) = way.run(&place.drives(), vec![entry]);
        assert_eq!(codes(&outcome), []);
        let copied = ["file", "nowhere", "folder"].map(|link| to(&format!("b/{name}/{link}")));
        assert_eq!(copied, targets);
        check_stamps(&place, &notes);
    }
    assert!(!place.has("a/f"));
}

#[test]
fn a_file_that_changes_while_it_moves_stays() {
    let place = Place::new();
    place.put_old("a/x.txt", "before", 5);
    place.put("b/x.txt", "existing");
    let disk = place.drives().after_copy(|original, _| {
        fs::write(original, "the latest version").unwrap();
    });
    let entry = place.entry("a/x.txt", "b/x.txt");
    let (outcome, notes) = MOVE.rest(Resolution::Replace).run(&disk, vec![entry]);
    assert_eq!(codes(&outcome), [ErrorCode::Changed]);
    assert_eq!(place.text("a/x.txt"), "the latest version");
    assert_eq!(place.text("b/x.txt"), "existing");
    assert!(notes.done().is_empty() && place.files("bin").is_empty());
    no_temporary_files(&place);
}

#[test]
fn a_file_that_cannot_be_deleted_is_not_there_twice() {
    let place = Place::new();
    place.put("a/x.txt", "x");
    place.put("a/f/y.txt", "y");
    place.put("b/x.txt", "existing");
    let entries = vec![place.entry("a/x.txt", "b/x.txt"), place.entry("a/f", "b/f")];
    let disk = place.drives().keeping(place.at("a"));
    let way = MOVE.rest(Resolution::Replace);
    let conflicts = Conflicts::new(way.rest);
    let (outcome, _) = way.run_again(&disk, &conflicts, entries, vec![]);
    assert_eq!(codes(&outcome), [ErrorCode::AccessDenied; 2]);
    let files = |folder| {
        let files = place.files(folder).into_iter();
        files.map(|(_, text)| text).collect::<Vec<_>>()
    };
    assert_eq!(files("a"), ["y", "x"]);
    assert_eq!(files("b"), ["existing"]);
    assert!(files("bin").is_empty());

    let entries = outcome.failures.into_iter().map(|f| f.entry).collect();
    let disk = place.drives();
    let (outcome, _) = way.run_again(&disk, &conflicts.again(), entries, outcome.folders);
    assert_eq!(codes(&outcome), []);
    assert_eq!(files("b"), ["y", "x"]);
    assert!(!place.has("a/f") && !place.has("a/x.txt"));
}

#[test]
fn a_move_keeps_what_the_other_drive_cannot_store() {
    let place = Place::new();
    place.put("a/noted.txt", "x");
    place.put("a/noted folder/y.txt", "y");
    place.put("a/plain.txt", "z");
    fs::create_dir(place.at("b")).unwrap();
    let entries = || {
        ["noted.txt", "noted folder", "plain.txt"]
            .map(|name| place.entry(&format!("a/{name}"), &format!("b/{name}")))
            .to_vec()
    };
    let disk = place.drives().poor(place.at("b"));
    let (outcome, notes) = MOVE.run(&disk, entries());
    assert_eq!(codes(&outcome), [ErrorCode::Unsupported; 2]);
    assert_eq!(place.files("a").len(), 2);
    assert_eq!(place.files("b").len(), 1);
    assert_eq!(fs::read_dir(place.at("b")).unwrap().count(), 1);
    assert_eq!(notes.done().len(), 1);
    // Copying loses nothing.
    place.put("a/plain.txt", "z");
    let (outcome, _) = COPY.rest(Resolution::Skip).run(&disk, entries());
    assert_eq!(codes(&outcome), []);
}

#[test]
fn two_names_of_one_file_are_two_files() {
    for mode in [Mode::Copy, Mode::Move] {
        let place = Place::new();
        place.put("a/x.txt", "text");
        fs::create_dir(place.at("b")).unwrap();
        fs::hard_link(place.at("a/x.txt"), place.at("b/x.txt")).unwrap();
        let way = Way { mode, ..COPY };
        let entries = vec![place.entry("a/x.txt", "b/x.txt")];
        let (outcome, _) = way.rest(Resolution::Replace).run(&place.disk(), entries);
        assert_eq!(codes(&outcome), []);
        assert_eq!(place.text("b/x.txt"), "text");
        assert_eq!(place.has("a/x.txt"), mode == Mode::Copy);
        assert_eq!(place.files("bin").len(), 1);
    }
}

#[test]
fn without_numbers_a_copy_beside_the_original_still_gets_one() {
    let place = Place::new();
    place.put("a/x.txt", "x");
    let disk = place.disk().unnumbered();
    let entry = || vec![place.entry("a/x.txt", "a/x.txt")];
    let (outcome, notes) = MOVE.rest(Resolution::Replace).run(&disk, entry());
    assert!(outcome.failures.is_empty() && notes.done().is_empty());
    let (outcome, _) = COPY.rest(Resolution::Replace).run(&disk, entry());
    assert!(outcome.failures.is_empty());
    assert_eq!(place.text("a/x (2).txt"), "x");
    assert!(place.files("bin").is_empty());
}

#[test]
fn source_folders_that_stay_are_reported() {
    /// Refuses to record the last thing, that folders go away.
    struct Full<'a>(Records<'a>);
    impl Recorder for Full<'_> {
        fn prefix(&self) -> &str {
            self.0.prefix()
        }
        fn staging(&self, folder: &Path) -> Result<()> {
            self.0.staging(folder)
        }
        fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
            let removed = |(effect, _): &_| matches!(effect, Effect::FolderRemoved { .. });
            if changes.iter().any(removed) {
                return Err(ErrorCode::DiskFull.into());
            }
            self.0.announce(changes)
        }
        fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
            self.0.settle(results)
        }
    }
    let place = Place::new();
    place.put("a/f/sub/x.txt", "x");
    fs::create_dir_all(place.at("b/f/sub")).unwrap();
    let disk = place.drives();
    let notes = Notes::default();
    let control = Control::new(Arc::default());
    let lost = || false;
    let records = Full(Records {
        notes: &notes,
        lost: &lost,
    });
    let conflicts = Conflicts::new(Some(Resolution::Replace));
    let transfer = Transfer {
        disk: &disk,
        control: &control,
        recorder: &records,
        watch: &notes,
        conflicts: &conflicts,
        mode: Mode::Move,
        verify: false,
        workers: 2,
        names: None,
        exact: None,
    };
    let outcome = transfer.run(vec![place.entry("a/f", "b/f")], vec![]);
    assert_eq!(codes(&outcome), [ErrorCode::DiskFull]);
    assert_eq!(control.items() as i64, notes.items.load(Ordering::Relaxed));
    assert_eq!(place.text("b/f/sub/x.txt"), "x");
    let entries = outcome.failures.into_iter().map(|f| f.entry).collect();
    let (outcome, _) = MOVE.run_again(&disk, &conflicts.again(), entries, outcome.folders);
    assert_eq!(codes(&outcome), []);
    assert!(!place.has("a/f"));
}
