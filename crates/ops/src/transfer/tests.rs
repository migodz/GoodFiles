use super::*;
use crate::disk::faulty::{Fault, Faulty};
use crate::disk::portable::Portable;
use crate::stamp::stamp_of;
use gf_contracts::ops::ConflictDecision;
use gf_runtime::Result;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::symlink;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

const PREFIX: &str = "~gf-test-";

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
        self.0.join(path)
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

    fn disk(&self) -> Portable {
        Portable::new(Some(self.at("bin")))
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
        let notes = Notes::default();
        let control = Control::new(Arc::default());
        let outcome = self.run_with(&control, disk, entries, vec![], &notes, &|| false);
        let (items, bytes) = (control.items() as i64, control.bytes() as i64);
        assert_eq!(items, notes.items.load(Ordering::Relaxed), "items");
        assert_eq!(bytes, notes.bytes.load(Ordering::Relaxed), "bytes");
        (outcome, notes)
    }

    fn run_with(
        self,
        control: &Control,
        disk: &dyn Disk,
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
            conflicts: &Conflicts::new(self.rest),
            mode: self.mode,
            verify: self.verify,
            workers: self.workers,
            names: None,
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
    let old = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let folder = place.at(folder);
    let times = fs::FileTimes::new().set_modified(old);
    fs::File::open(&folder).unwrap().set_times(times).unwrap();
    place.disk().facts(&folder).unwrap().modified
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
    symlink("a.txt", place.at("from/照片/link")).unwrap();
    symlink("/", place.at("from/照片/root")).unwrap();
    let old = make_old(&place, "from/照片");

    let entry = place.entry("from/照片", "to/照片");
    let (outcome, notes) = COPY.run(&place.disk(), vec![entry]);
    assert!(outcome.failures.is_empty() && !notes.done().is_empty());
    assert_eq!(place.text("to/照片/deep/b.txt"), "bb");
    assert!(place.at("to/照片/empty").is_dir());
    // Links stay links and are not followed.
    let link = |name: &str| fs::read_link(place.at(name)).unwrap();
    assert_eq!(link("to/照片/link"), Path::new("a.txt"));
    assert_eq!(link("to/照片/root"), Path::new("/"));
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
        let mut disk = Faulty::new(place.disk(), 0, Fault::Crash);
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
    symlink(place.at("a/b"), place.at("way")).unwrap();
    for way in [COPY, MOVE] {
        for target in ["a/b/copy", "a/copy", "way/copy"] {
            let (outcome, _) = way.run(&place.disk(), vec![place.entry("a", target)]);
            assert_eq!(codes(&outcome), [ErrorCode::Unsupported], "{target}");
        }
        let mut entry = place.entry("a/b/a", "a");
        entry.decision = Some(Resolution::Replace);
        let (outcome, _) = way.run(&place.disk(), vec![entry]);
        assert_eq!(codes(&outcome), [ErrorCode::Unsupported]);
    }
    assert_eq!(place.files("").len(), 2);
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
    let old = std::time::SystemTime::now() - Duration::from_secs(60);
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
        let disk = Portable::new(None);
        let mut entry = place.entry("a/f", "b/f");
        entry.decision = Some(Resolution::Replace);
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
    let disk = Faulty::new(place.disk(), 0, Fault::Crash).with_drives(&place.0);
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
    };
    std::thread::scope(|scope| {
        let running = scope.spawn(|| transfer.run(vec![place.entry("a", "b/a")], vec![]));
        control.resume();
        while control.items() < 20 && !running.is_finished() {
            std::thread::yield_now();
        }
        control.cancel();
        let start = std::time::Instant::now();
        let outcome = running.join().unwrap();
        assert!(start.elapsed() < Duration::from_millis(200));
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

    fn disk(&self, place: &Place, at: usize, fault: Fault) -> Faulty<Portable> {
        let bin = self.bin.then(|| place.at("bin"));
        let disk = Faulty::new(Portable::new(bin), at, fault);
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

#[test]
fn nothing_is_lost_when_the_power_fails_at_any_step() {
    for case in CASES {
        let mut step = 1;
        loop {
            let place = case.place();
            let disk = case.disk(&place, step, Fault::Crash);
            let notes = Notes::default();
            let entries = Case::entries(&place);
            let crashed = || disk.crashed();
            let control = Control::new(Arc::default());
            case.way
                .run_with(&control, &disk, entries, vec![], &notes, &crashed);
            recover(&notes);
            case.check(&place, step);
            no_temporary_files(&place);
            if !disk.reached() {
                break;
            }
            step += 1;
        }
        assert!(step > 20, "{step}");
    }
}

#[test]
fn after_an_error_at_any_step_another_attempt_completes_the_work() {
    for case in CASES {
        for kind in [ErrorKind::PermissionDenied, ErrorKind::StorageFull] {
            let mut step = 1;
            loop {
                let place = case.place();
                let disk = case.disk(&place, step, Fault::Error(kind));
                let notes = Notes::default();
                let lost = || false;
                // Counting ahead leaves out what cannot be read, so progress is not checked.
                let control = Control::new(Arc::default());
                let entries = Case::entries(&place);
                let first = case
                    .way
                    .run_with(&control, &disk, entries, vec![], &notes, &lost);
                case.check(&place, step);
                // Replaced or put back, never just gone.
                assert!(place.has("b/f/same.txt"), "step {step}");

                let entries = first.failures.into_iter().map(|f| f.entry).collect();
                let again = Notes::default();
                let way = case.way;
                let second = way.run_with(&control, &disk, entries, first.folders, &again, &lost);
                assert_eq!(codes(&second), [], "step {step}");
                recover(&notes);
                case.check(&place, step);
                no_temporary_files(&place);
                for name in ["f/new.txt", "f/sub/x.txt", "new/deep/z.txt", "one.txt"] {
                    assert!(place.has(&format!("b/{name}")), "step {step}: {name}");
                }
                assert_eq!(place.text("b/f/same.txt"), "incoming same", "step {step}");
                if case.way.mode == Mode::Move {
                    let left = fs::read_dir(place.at("a")).unwrap().count();
                    assert_eq!(left, 0, "step {step}");
                }
                if !disk.reached() {
                    break;
                }
                step += 1;
            }
        }
    }
}
