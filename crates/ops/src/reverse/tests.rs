use crate::arrange::{Arrange, Relocation};
use crate::disk::faulty::Fault;
use crate::journal::Step;
use crate::testing::{Place, Transferring, attempt, cancelled_at, reversal};
use crate::transfer::{Entry, Mode};
use crate::work::Work;
use gf_contracts::ops::Resolution;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::fs;
use std::io::ErrorKind;

mod replaced;

/// An operation that is undone and done again in all circumstances.
struct Case {
    name: &'static str,
    files: &'static [&'static str],
    folders: &'static [&'static str],
    moves: &'static [(&'static str, &'static str)],
    /// With the transfer engine instead of arranging.
    mode: Option<Mode>,
    drives: bool,
    bin: bool,
}

const ARRANGE: Case = Case {
    name: "",
    files: &[],
    folders: &[],
    moves: &[],
    mode: None,
    drives: false,
    bin: true,
};

const CASES: &[Case] = &[
    Case {
        name: "exchange",
        files: &["a/x", "a/y", "a/z"],
        moves: &[("a/x", "a/y"), ("a/y", "a/x")],
        ..ARRANGE
    },
    Case {
        name: "circle with a tail, and a change of the letter case",
        files: &["a/1", "a/2", "a/3", "a/tail", "a/case"],
        moves: &[
            ("a/tail", "a/1"),
            ("a/1", "a/2"),
            ("a/2", "a/3"),
            ("a/3", "a/4"),
            ("a/case", "a/CASE"),
        ],
        ..ARRANGE
    },
    Case {
        name: "circle of three",
        files: &["a/1", "a/2", "a/3"],
        moves: &[("a/1", "a/2"), ("a/2", "a/3"), ("a/3", "a/1")],
        ..ARRANGE
    },
    Case {
        name: "sorting into folders",
        files: &["a/x.txt", "a/y.txt", "a/sub/z.txt"],
        folders: &["a/new", "a/new/deep", "a/empty"],
        moves: &[
            ("a/x.txt", "a/new/x.txt"),
            ("a/y.txt", "a/new/deep/y.txt"),
            ("a/sub", "a/new/sub"),
        ],
        ..ARRANGE
    },
    Case {
        name: "folders exchange names, with items inside",
        files: &["a/f/x", "a/f/stays", "a/g/x", "a/g/deep/y"],
        moves: &[
            ("a/f", "a/g"),
            ("a/g", "a/f"),
            ("a/f/x", "a/g/renamed"),
            ("a/g/deep/y", "a/y"),
        ],
        ..ARRANGE
    },
    Case {
        name: "a new folder takes the name of an old one",
        files: &["a/f/x", "a/f/y"],
        folders: &["a/f"],
        moves: &[("a/f", "a/old"), ("a/f/x", "a/f/x")],
        ..ARRANGE
    },
    Case {
        name: "folder into a new one of its name",
        files: &["a/f/x", "a/f/f"],
        folders: &["a/f"],
        moves: &[("a/f", "a/f/f"), ("a/f/x", "a/f/y")],
        ..ARRANGE
    },
    Case {
        name: "folder takes the place of the one around it",
        files: &["a/f/g/x", "a/f/y"],
        moves: &[("a/f", "a/old"), ("a/f/g", "a/f")],
        ..ARRANGE
    },
    Case {
        name: "folder with a taken name, and items inside",
        files: &["a/f/x", "a/f/stays", "a/f/sub/z", "a/g/x", "a/1"],
        folders: &["a/g/new"],
        moves: &[
            ("a/f", "a/g"),
            ("a/f/x", "a/g/y"),
            ("a/f/sub/z", "a/g/sub/z2"),
            ("a/1", "a/g/new/1"),
        ],
        ..ARRANGE
    },
    Case {
        name: "to another drive, with others waiting",
        files: &["a/x", "b/x", "a/f/deep/y", "a/z"],
        moves: &[
            ("a/x", "b/x"),
            ("b/x", "a/x"),
            ("a/f", "b/f"),
            ("a/z", "a/f"),
        ],
        drives: true,
        ..ARRANGE
    },
    Case {
        name: "replaced files",
        files: &[
            "a/f/x",
            "a/f/new",
            "a/f/sub/y",
            "b/f/x",
            "b/f/sub/y",
            "b/f/kept",
        ],
        moves: &[("a/f", "b/f")],
        mode: Some(Mode::Move),
        ..ARRANGE
    },
    Case {
        name: "replaced files on another drive",
        files: &[
            "a/f/x",
            "a/f/new",
            "a/f/sub/y",
            "b/f/x",
            "b/f/sub/y",
            "b/f/kept",
        ],
        moves: &[("a/f", "b/f")],
        mode: Some(Mode::Move),
        drives: true,
        ..ARRANGE
    },
    Case {
        name: "folder to another drive",
        files: &["a/f/x", "a/f/sub/y", "a/f/empty/", "a/one", "b/"],
        moves: &[("a/f", "b/f"), ("a/one", "b/two")],
        mode: Some(Mode::Move),
        drives: true,
        ..ARRANGE
    },
    Case {
        name: "copy",
        files: &["a/f/x", "a/f/sub/y", "a/one", "b/one"],
        moves: &[("a/f", "b/f"), ("a/one", "b/one")],
        mode: Some(Mode::Copy),
        ..ARRANGE
    },
];

/// On Windows items go to the recycle bin of the user, which the tests of `recycle` cover. Here
/// only what needs none is tested.
fn cases() -> impl Iterator<Item = &'static Case> {
    let fits = |case: &&Case| cfg!(not(windows)) || (case.mode.is_none() && !case.drives);
    CASES.iter().filter(fits)
}

/// All at once, because most of the time goes into waiting for the disk.
fn for_each_case(test: impl Fn(&'static Case) + Sync) {
    let count = std::thread::scope(|scope| {
        let test = &test;
        let start = |case| scope.spawn(move || test(case));
        let threads: Vec<_> = cases().map(start).collect();
        threads.len()
    });
    assert!(count >= 9, "{count}");
}

impl Case {
    fn place(&self) -> Place {
        let mut place = Place::new();
        place.drives = self.drives;
        place.bin = self.bin;
        place.put(self.files);
        place
    }

    fn work(&self, place: &Place) -> Box<dyn Work> {
        let moves = self.moves.iter();
        let Some(mode) = self.mode else {
            let moves = moves.map(|(from, to)| Relocation {
                from: place.at(from),
                to: place.at(to),
            });
            let folders = self.folders.iter().map(|path| place.at(path)).collect();
            return Box::new(Arrange::new(folders, moves.collect(), false));
        };
        let entries = moves.map(|(from, to)| Entry {
            source: place.at(from),
            target: place.at(to),
            decision: None,
        });
        Box::new(Transferring {
            mode,
            entries: entries.collect(),
        })
    }

    fn carry_out(&self, place: &Place) {
        let disk = place.disk();
        let journal = place.journal(disk.clone());
        let rest = Some(Resolution::Replace);
        let mut work = self.work(place);
        let (result, _) = attempt(&mut *work, &disk, &journal, Step::Do, rest);
        assert_eq!(result.unwrap(), [], "{}", self.name);
    }
}

/// Undoes or redoes after a restart. `None` when there is nothing to do.
fn try_turn(place: &Place, redo: bool) -> Option<Result<Vec<ErrorInfo>>> {
    let disk = place.disk();
    let journal = place.journal(disk.clone());
    let next = if redo {
        journal.redoable()
    } else {
        journal.undoable()
    };
    let (step, mut work) = reversal(next.unwrap()?, redo);
    Some(attempt(&mut work, &disk, &journal, step, None).0)
}

/// Returns whether there was something to do.
fn turn(place: &Place, redo: bool, name: &str) -> bool {
    let before = place.tree();
    let result = try_turn(place, redo);
    assert!(
        result.as_ref().is_none_or(|result| *result == Ok(vec![])),
        "{name}, redo: {redo}, {result:?}, {before:#?}"
    );
    result.is_some()
}

#[test]
fn undoing_and_redoing_restore_everything() {
    for_each_case(|case| {
        let place = case.place();
        let before = place.tree();
        case.carry_out(&place);
        let after = place.tree();
        assert_ne!(before, after, "{}", case.name);
        for round in 0..3 {
            assert!(turn(&place, false, case.name));
            assert_eq!(place.tree(), before, "{}, undone, {round}", case.name);
            assert!(!turn(&place, false, case.name), "{}", case.name);
            assert!(turn(&place, true, case.name));
            assert_eq!(place.tree(), after, "{}, redone, {round}", case.name);
            assert!(!turn(&place, true, case.name), "{}", case.name);
        }
    });
}

#[test]
fn a_crash_at_any_step_loses_nothing_and_undoing_can_go_on() {
    for_each_case(|case| {
        // The crash comes while it is done, undone or done again.
        for stage in 0..3 {
            let mut step = 1;
            loop {
                let place = case.place();
                let before = place.tree();
                let contents = place.contents();
                let mut after = None;
                if stage > 0 {
                    case.carry_out(&place);
                    after = Some(place.tree());
                }
                if stage > 1 {
                    turn(&place, false, case.name);
                }
                let what = format!("{}, stage {stage}, step {step}", case.name);

                let quiet = place.journal(place.disk());
                let next = match stage {
                    0 => None,
                    1 => quiet.undoable().unwrap(),
                    _ => quiet.redoable().unwrap(),
                };
                drop(quiet);
                let disk = place.failing(step, Fault::Crash);
                let journal = place.journal_unrecovered(disk.clone());
                let rest = Some(Resolution::Replace);
                match next {
                    None => {
                        let mut work = case.work(&place);
                        let _ = attempt(&mut *work, &disk, &journal, Step::Do, rest);
                    }
                    Some(next) => {
                        let (kind, mut work) = reversal(next, stage > 1);
                        let _ = attempt(&mut work, &disk, &journal, kind, None);
                    }
                }
                drop(journal);
                let reached = disk.reached();

                let journal = place.journal(place.disk());
                let told = place.tree();
                assert_eq!(place.contents(), contents, "{what}: {told:#?}");
                let hidden = place
                    .tree()
                    .into_keys()
                    .filter(|path| path.contains("~gf-"));
                assert_eq!(hidden.collect::<Vec<_>>(), [""; 0], "{what}");
                drop(journal);
                turn(&place, false, &what);
                assert_eq!(place.tree(), before, "{what}: {told:#?}");
                match try_turn(&place, true) {
                    None => {}
                    Some(Ok(errors)) => {
                        assert_eq!(errors, [], "{what}");
                        if let Some(after) = &after {
                            assert_eq!(place.tree(), *after, "{what}: {told:#?}");
                        }
                        assert!(turn(&place, false, &what));
                    }
                    // An exchange between drives has two steps for one item, and a crash in
                    // between leaves both on record. That is refused rather than guessed.
                    Some(Err(error)) => {
                        assert_eq!(error.code, ErrorCode::Changed, "{what}: {told:#?}");
                        assert!(case.name.contains("others waiting"), "{what}: {told:#?}");
                    }
                }
                assert_eq!(place.tree(), before, "{what}: {told:#?}");
                if !reached {
                    break;
                }
                step += 1;
            }
            assert!(step > 5, "{}", case.name);
        }
    });
}

#[test]
fn after_an_error_at_any_step_another_attempt_completes_the_undoing() {
    for_each_case(|case| {
        for kind in [ErrorKind::PermissionDenied, ErrorKind::StorageFull] {
            let mut step = 1;
            loop {
                let place = case.place();
                let before = place.tree();
                let contents = place.contents();
                case.carry_out(&place);
                let after = place.tree();
                let what = format!("{}, step {step}, {kind:?}", case.name);

                let disk = place.failing(step, Fault::Error(kind));
                let journal = place.journal_unrecovered(disk.clone());
                let next = journal.undoable().unwrap().unwrap();
                let (undo, mut work) = reversal(next, false);
                let (first, _) = attempt(&mut work, &disk, &journal, undo, None);
                assert_eq!(place.contents(), contents, "{what}");
                let hidden = place.tree().into_keys().any(|path| path.contains("~gf-"));
                assert!(!hidden, "{what}: {:#?}", place.tree());
                if place.tree() != before {
                    let failed = first.as_ref().map_or(true, |errors| !errors.is_empty());
                    assert!(failed, "{what}: {:#?}", place.tree());
                    let (second, _) = attempt(&mut work, &disk, &journal, undo, None);
                    assert_eq!(second, Ok(vec![]), "{what}, first {first:?}");
                    assert_eq!(place.tree(), before, "{what}");
                }
                let told = place.tree();
                assert!(
                    turn(&place, true, &what),
                    "{what}, first {first:?}, {told:#?}"
                );
                assert_eq!(place.tree(), after, "{what}, first {first:?}");
                if !disk.reached() {
                    break;
                }
                step += 1;
                assert!(step < 400, "{what}");
            }
        }
    });
}

/// Something that happens between an operation and its undoing.
type Change = fn(&Place);

#[test]
fn nothing_is_undone_when_an_item_was_changed() {
    let changes: &[(&str, Change, &str)] = &[
        (
            "sorting into folders",
            |p| put(p, "a/new/deep/y.txt"),
            "a/new/deep/y.txt",
        ),
        (
            "sorting into folders",
            |p| put(p, "a/new/deep/other"),
            "a/new/deep",
        ),
        ("sorting into folders", |p| put(p, "a/x.txt"), "a/x.txt"),
        (
            "sorting into folders",
            |p| remove(p, "a/new/sub"),
            "a/new/sub",
        ),
        ("exchange", |p| put(p, "a/x"), "a/x"),
        ("folder to another drive", |p| put(p, "b/f/sub/y"), "b/f"),
        ("folder to another drive", |p| put(p, "b/f/more"), "b/f"),
        ("folder to another drive", |p| remove(p, "a"), "a/one"),
        ("replaced files", |p| put(p, "b/f/new"), "b/f/new"),
        ("copy", |p| put(p, "b/f/sub/z"), "b/f"),
        ("copy", |p| put(p, "b/one"), "b/one"),
    ];
    for (name, change, path) in changes {
        let Some(case) = cases().find(|case| case.name == *name) else {
            continue;
        };
        let place = case.place();
        case.carry_out(&place);
        change(&place);
        let before = place.tree();
        let disk = place.disk();
        let journal = place.journal(disk.clone());
        let next = journal.undoable().unwrap().unwrap();
        let (undo, mut work) = reversal(next, false);
        let (result, _) = attempt(&mut work, &disk, &journal, undo, None);
        let error = result.unwrap_err();
        assert_eq!(error.code, ErrorCode::Changed, "{name}: {path}");
        let shown = crate::paths::shown(&place.at(path));
        assert_eq!(error.path.as_deref(), Some(&*shown), "{name}");
        assert_eq!(place.tree(), before);
        assert!(journal.undoable().unwrap().is_some());
    }
}

fn put(place: &Place, path: &str) {
    fs::write(place.at(path), "new text").unwrap();
}

fn remove(place: &Place, path: &str) {
    fs::remove_dir_all(place.at(path)).unwrap();
}

#[test]
#[cfg(not(windows))]
fn what_stays_the_same_can_change_beside_it() {
    let case = CASES
        .iter()
        .find(|case| case.name == "folder to another drive");
    let place = case.unwrap().place();
    let before = place.tree();
    case.unwrap().carry_out(&place);
    // The old folder is there again, with other things in it.
    fs::create_dir_all(place.at("a/f/sub")).unwrap();
    put(&place, "a/f/sub/other");
    let after = place.tree();
    assert!(turn(&place, false, "merge"));
    let mut wanted = before;
    wanted.insert("a/f/sub/other".into(), "new text".into());
    assert_eq!(place.tree(), wanted);
    assert!(turn(&place, true, "merge"));
    assert_eq!(place.tree(), after);
    assert!(turn(&place, false, "merge"));
    assert_eq!(place.tree(), wanted);
}

#[test]
fn cancelling_at_any_step_forgets_nothing() {
    for_each_case(|case| {
        for redo in [false, true] {
            for step in 1.. {
                let place = case.place();
                case.carry_out(&place);
                if redo {
                    turn(&place, false, case.name);
                }
                let start = place.tree();
                let contents = place.contents();
                let what = format!("{}, redo {redo}, step {step}", case.name);
                let disk = place.disk();
                let journal = place.journal(disk.clone());
                let next = if redo {
                    journal.redoable()
                } else {
                    journal.undoable()
                };
                let (kind, mut work) = reversal(next.unwrap().unwrap(), redo);
                let (first, _) = cancelled_at(&mut work, &disk, &journal, kind, None, step);
                let told = place.tree();
                assert_eq!(place.contents(), contents, "{what}: {told:#?}");
                let hidden = told.keys().any(|path| path.contains("~gf-"));
                assert!(!hidden, "{what}: {told:#?}");
                if first.is_err() {
                    assert_eq!(first.clone().unwrap_err().code, ErrorCode::Cancelled);
                    let (second, _) = attempt(&mut work, &disk, &journal, kind, None);
                    assert_eq!(second, Ok(vec![]), "{what}: {told:#?}");
                }
                drop(journal);
                assert!(turn(&place, !redo, &what), "{what}: {told:#?}");
                assert_eq!(place.tree(), start, "{what}: {told:#?}");
                if first.is_ok() && step > 5 {
                    break;
                }
            }
        }
    });
}

#[test]
#[cfg(not(windows))]
fn an_item_that_changes_in_the_last_moment_stays() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let case = CASES.iter().find(|case| case.name == "copy").unwrap();
    for (path, item) in [("b/one", "b/one"), ("b/f/sub/y", "b/f")] {
        let mut noticed = 0;
        for step in 1.. {
            let place = case.place();
            case.carry_out(&place);
            let disk = place.disk();
            let journal = place.journal(disk.clone());
            let (undo, mut work) = reversal(journal.undoable().unwrap().unwrap(), false);
            let changed = Arc::new(AtomicBool::new(false));
            let (file, done) = (place.at(path), changed.clone());
            disk.at_step(step, move || {
                let copy = fs::read_to_string(&file).unwrap_or_default();
                if copy.starts_with("contents of a") {
                    fs::write(file, "new text").unwrap();
                    done.store(true, Ordering::Relaxed);
                }
            });
            let (result, _) = attempt(&mut work, &disk, &journal, undo, None);
            if !changed.load(Ordering::Relaxed) {
                break;
            }
            let what = format!("{path}, step {step}, {result:?}");
            assert_eq!(place.tree()[path], "new text", "{what}");
            let error = result.map_or_else(|error| error, |errors| errors[0].clone());
            assert_eq!(error.code, ErrorCode::Changed, "{what}");
            let shown = crate::paths::shown(&place.at(item));
            assert_eq!(error.path, Some(shown), "{what}");
            noticed += 1;
        }
        assert!(noticed > 5, "{path}: {noticed}");
    }
}

#[test]
#[cfg(not(windows))]
fn without_a_recycle_bin_nothing_is_undone() {
    let case = CASES.iter().find(|case| case.name == "copy").unwrap();
    let case = Case {
        bin: false,
        files: &["a/f/x", "a/f/sub/y", "a/one", "b/"],
        ..*case
    };
    let place = case.place();
    case.carry_out(&place);
    let after = place.tree();
    let refuse = |place: &Place| {
        let error = try_turn(place, false).unwrap().unwrap_err();
        assert_eq!(error.code, ErrorCode::NoRecycleBin);
        assert_eq!(place.tree(), after);
    };
    refuse(&place);
    refuse(&place);

    // Only the second item has no recycle bin. The first one comes back, whenever the power
    // fails.
    let undo = |place: &Place, disk: &std::sync::Arc<crate::disk::faulty::Faulty<_>>| {
        let journal = place.journal_unrecovered(disk.clone());
        let next = journal.undoable().unwrap()?;
        let (undo, mut work) = reversal(next, false);
        Some(attempt(&mut work, disk, &journal, undo, None).0)
    };
    for step in 1.. {
        let mut place = case.place();
        place.bin = true;
        case.carry_out(&place);
        let disk = place.failing(step, Fault::Crash);
        disk.refuse_to_recycle(&place.at("b/one"));
        let result = undo(&place, &disk).unwrap();
        if !disk.reached() {
            assert_eq!(result.unwrap_err().code, ErrorCode::NoRecycleBin);
            assert_eq!(place.tree(), after);
            assert!(step > 5);
            // It can be undone once the item can be recycled.
            assert!(turn(&place, false, "later"));
            assert!(turn(&place, true, "later"));
            assert_eq!(place.tree(), after);
            break;
        }
        assert_eq!(place.contents().len(), 3, "{step}");
        drop(place.journal(place.disk()));
        turn(&place, false, "after a crash");
        assert!(!place.tree().contains_key("b/one"), "{step}");
    }
}

#[test]
fn attributes_are_set_back() {
    use crate::effects::Effect;
    use crate::work::Tools;

    struct ReadOnly(std::path::PathBuf);
    impl Work for ReadOnly {
        fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
            let effect = Effect::Attributes {
                path: self.0.clone(),
                before: 0,
                after: 1,
            };
            let ids = tools.recorder.announce(&[(effect.clone(), None)])?;
            tools.disk.set_attributes(&self.0, 1).unwrap();
            tools.recorder.settle(&[(ids[0], Some(effect))])?;
            Ok(vec![])
        }
    }
    let place = Place::new();
    place.put(&["x"]);
    let read_only = || {
        fs::metadata(place.at("x"))
            .unwrap()
            .permissions()
            .readonly()
    };
    let disk = place.disk();
    let journal = place.journal(disk.clone());
    let mut work = ReadOnly(place.at("x"));
    attempt(&mut work, &disk, &journal, Step::Do, None)
        .0
        .unwrap();
    drop(journal);
    for _ in 0..2 {
        assert!(read_only());
        assert!(turn(&place, false, "attributes"));
        assert!(!read_only());
        assert!(turn(&place, true, "attributes"));
    }
}
