use super::{Arrange, Relocation};
use crate::disk::faulty::Fault;
use crate::effects::Effect;
use crate::journal::Step;
use crate::testing::{Place, attempt, attempt_deciding, cancelled, cancelled_at, side_by_side};
use crate::transfer::Conflicts;
use gf_contracts::ErrorCode;
use gf_contracts::ops::{ConflictDecision, Resolution};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

type Moves = &'static [(&'static str, &'static str)];

fn arrange(place: &Place, folders: &[&str], moves: &[(&str, &str)]) -> Arrange {
    let moves = moves.iter().map(|(from, to)| Relocation {
        from: place.at(from),
        to: place.at(to),
    });
    let folders = folders.iter().map(|path| place.at(path)).collect();
    Arrange::new(folders, moves.collect(), false)
}

/// Codes and paths of the errors.
fn run(place: &Place, work: &mut Arrange, rest: Option<Resolution>) -> Vec<(ErrorCode, String)> {
    let disk = place.disk();
    let journal = place.journal(disk.clone());
    let (result, _) = attempt(work, &disk, &journal, Step::Do, rest);
    let top = crate::paths::shown(&place.at(""));
    let below = |path: Option<String>| path.unwrap().replace(&top, "").replace('\\', "/");
    let errors = result.unwrap().into_iter();
    errors
        .map(|error| (error.code, below(error.path)))
        .collect()
}

fn files(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    let line = |(path, from): &(&str, &str)| (path.to_string(), format!("contents of {from}"));
    items.iter().map(line).collect()
}

/// Without the folders.
fn found(place: &Place) -> BTreeMap<String, String> {
    let mut tree = place.tree();
    tree.retain(|path, _| !path.ends_with('/'));
    tree
}

#[test]
fn all_moves_take_effect_together() {
    let cases: &[(&[&str], &[&str], Moves, Moves)] = &[
        // Files, new folders, moves, and what is where afterwards.
        (
            &["1", "2", "3"],
            &[],
            &[("1", "2"), ("2", "3"), ("3", "4")],
            &[("2", "1"), ("3", "2"), ("4", "3")],
        ),
        (
            &["1", "2", "3", "x"],
            &[],
            &[("1", "2"), ("2", "3"), ("3", "1"), ("x", "X")],
            &[("2", "1"), ("3", "2"), ("1", "3"), ("X", "x")],
        ),
        (
            &["f/1", "f/g/2", "f/3"],
            &["new", "new/deep"],
            &[
                ("f", "new/deep/f"),
                ("f/1", "1"),
                ("f/g", "f"),
                ("f/g/2", "new/2"),
            ],
            &[("1", "f/1"), ("new/2", "f/g/2"), ("new/deep/f/3", "f/3")],
        ),
        // A folder goes into a new one that takes its name.
        (
            &["f/a", "f/f"],
            &["f"],
            &[("f", "f/f"), ("f/a", "f/b")],
            &[("f/b", "f/a"), ("f/f/f", "f/f")],
        ),
        // An item takes the name of its folder.
        (
            &["a/b/c", "a/d"],
            &[],
            &[("a", "z"), ("a/b", "a")],
            &[("a/c", "a/b/c"), ("z/d", "a/d")],
        ),
        // Two folders change places inside each other.
        (
            &["a/b/c", "a/d"],
            &[],
            &[("a/b", "a"), ("a", "a/b")],
            &[("a/c", "a/b/c"), ("a/b/d", "a/d")],
        ),
    ];
    for (items, folders, moves, wanted) in cases {
        let place = Place::new();
        place.put(items);
        let before = place.tree();
        let mut work = arrange(&place, folders, moves);
        assert_eq!(run(&place, &mut work, None), [], "{moves:?}");
        assert_eq!(found(&place), files(wanted), "{moves:?}");
        place.undo(&format!("{moves:?}"));
        assert_eq!(place.tree(), before, "{moves:?}");
    }
}

#[test]
fn a_name_that_another_item_keeps_is_a_conflict_and_others_wait_for_it() {
    let moves: Moves = &[("1", "2"), ("2", "taken"), ("3", "4")];
    let put = || {
        let place = Place::new();
        place.put(&["1", "2", "3", "taken"]);
        place
    };
    let place = put();
    let mut work = arrange(&place, &[], moves);
    assert_eq!(run(&place, &mut work, Some(Resolution::KeepBoth)), []);
    let wanted = [
        ("2", "1"),
        ("taken (2)", "2"),
        ("4", "3"),
        ("taken", "taken"),
    ];
    assert_eq!(found(&place), files(&wanted));

    let place = put();
    let mut work = arrange(&place, &[], moves);
    assert_eq!(run(&place, &mut work, Some(Resolution::Replace)), []);
    let wanted = [("2", "1"), ("taken", "2"), ("4", "3")];
    assert_eq!(found(&place), files(&wanted));

    // What waits for an item that stays is not lost, and is not moved over it.
    let place = put();
    let mut work = arrange(&place, &[], moves);
    let errors = run(&place, &mut work, Some(Resolution::Skip));
    assert!(errors.len() <= 1, "{errors:?}");
    let rest = found(&place);
    let mut contents: Vec<_> = rest.values().collect();
    contents.sort();
    assert_eq!(contents.len(), 4);
    assert_eq!(rest["2"], "contents of 2");
    assert_eq!(rest["taken"], "contents of taken");
    assert_eq!(rest["4"], "contents of 3");
}

#[test]
fn an_impossible_plan_changes_nothing_and_names_the_items_at_fault() {
    use ErrorCode::{
        AlreadyExists, InvalidName, InvalidRequest, NotAFolder, NotFound, Unsupported,
    };
    type Errors = &'static [(ErrorCode, &'static str)];
    let cases: &[(&[&str], Moves, Errors)] = &[
        (&[], &[("f", "f/sub/f"), ("1", "a")], &[(Unsupported, "f")]),
        // Each in the other.
        (
            &[],
            &[("f", "g/f"), ("g", "f/g")],
            &[(Unsupported, "f"), (Unsupported, "g")],
        ),
        (&[], &[("1", "a"), ("1", "b")], &[(InvalidRequest, "1")]),
        (
            &[],
            &[("1", "c"), ("2", "C"), ("3", "d")],
            &[(AlreadyExists, "1"), (AlreadyExists, "2")],
        ),
        (&["new"], &[("1", "new")], &[(AlreadyExists, "1")]),
        // A file will have the name of the folder.
        (
            &["f/new"],
            &[("1", "f"), ("f", "h"), ("2", "f/2"), ("g/x", "h/y")],
            &[(NotAFolder, "2"), (NotAFolder, "f/new")],
        ),
        (
            &["new?"],
            &[("1", "a:b"), ("3", "4")],
            &[(InvalidName, "1"), (InvalidName, "new?")],
        ),
        // The folder is gone when the item should come into it.
        (
            &["g/new"],
            &[("f", "h"), ("1", "f/1"), ("g", "k")],
            &[(NotFound, "f"), (NotFound, "g")],
        ),
    ];
    for (folders, moves, wanted) in cases {
        let place = Place::new();
        place.put(&["f/x", "g/x", "1", "2", "3"]);
        let before = place.tree();
        let mut work = arrange(&place, folders, moves);
        for _ in 0..2 {
            let mut errors = run(&place, &mut work, Some(Resolution::KeepBoth));
            errors.sort_by(|a, b| a.1.cmp(&b.1));
            let errors: Vec<_> = errors.iter().map(|(code, path)| (*code, &**path)).collect();
            assert_eq!(errors, *wanted, "{moves:?}");
            assert_eq!(place.tree(), before, "{moves:?}");
        }
    }
    // Whether an item is there shows when its turn comes.
    let place = Place::new();
    place.put(&["1"]);
    let mut work = arrange(&place, &[], &[("gone", "a"), ("1", "b")]);
    let errors = run(&place, &mut work, None);
    assert_eq!(errors, [(NotFound, "gone".into())]);
    assert_eq!(found(&place), files(&[("b", "1")]));
}

/// A folder and items inside it get new names, and others come into it.
const INSIDE: (&[&str], &[&str], Moves) = (
    &[
        "a/f/x",
        "a/f/stays",
        "a/f/sub/z",
        "a/g/x",
        "a/g/other",
        "a/1",
        "a/2",
    ],
    &["a/g/new"],
    &[
        ("a/f", "a/g"),
        ("a/f/x", "a/g/y"),
        ("a/f/sub", "a/g/sub"),
        ("a/f/sub/z", "a/g/sub/z2"),
        ("a/1", "a/g/1"),
        ("a/2", "a/g/new/2"),
    ],
);

#[test]
fn what_is_renamed_in_a_folder_goes_where_the_folder_goes() {
    let (items, folders, moves) = INSIDE;
    let inside = |folder: &str| {
        let own = [
            ("y", "f/x"),
            ("stays", "f/stays"),
            ("sub/z2", "f/sub/z"),
            ("1", "1"),
            ("new/2", "2"),
        ];
        let own = own.map(|(to, from)| (format!("a/{folder}/{to}"), format!("a/{from}")));
        let there = ["a/g/x", "a/g/other"].map(|path| (path.to_owned(), path.to_owned()));
        let line = |(to, from)| (to, format!("contents of {from}"));
        own.into_iter()
            .chain(there)
            .map(line)
            .collect::<BTreeMap<_, _>>()
    };
    for (resolution, folder) in [
        (Resolution::Skip, "f"),
        (Resolution::KeepBoth, "g (2)"),
        (Resolution::Replace, "g"),
    ] {
        let place = Place::new();
        place.put(items);
        let before = place.tree();
        let mut work = arrange(&place, folders, moves);
        assert_eq!(run(&place, &mut work, Some(resolution)), []);
        assert_eq!(found(&place), inside(folder), "{resolution:?}");
        place.undo(folder);
        assert_eq!(place.tree(), before, "{resolution:?}");
    }
}

#[test]
fn a_taken_name_in_a_renamed_folder_is_a_conflict_like_any_other() {
    for drives in [false, true] {
        let cases = [
            (Resolution::Skip, "x", "y"),
            (Resolution::KeepBoth, "y (2)", "y"),
            (Resolution::Replace, "y", ""),
        ];
        for (resolution, moved, other) in cases {
            if cfg!(windows) && resolution == Resolution::Replace {
                // Items would go to the recycle bin of the user.
                continue;
            }
            let mut place = Place::new();
            place.drives = drives;
            place.put(&["a/f/x", "a/f/y", "b/"]);
            let before = place.tree();
            let to = if drives { "b/g" } else { "a/g" };
            let moves = [("a/f", to), ("a/f/x", &format!("{to}/y"))];
            let mut work = arrange(&place, &[], &moves);
            assert_eq!(run(&place, &mut work, Some(resolution)), []);
            // Both came to the other drive by this operation, and a decision for all conflicts
            // does not replace what the operation itself has brought.
            let spared = drives && resolution == Resolution::Replace;
            let (moved, other) = if spared {
                ("y (2)", "y")
            } else {
                (moved, other)
            };
            let mut wanted = files(&[(&format!("{to}/{moved}"), "a/f/x")]);
            if !other.is_empty() {
                wanted.extend(files(&[(&format!("{to}/{other}"), "a/f/y")]));
            }
            assert_eq!(found(&place), wanted, "{resolution:?}, {drives}");
            place.undo(to);
            assert_eq!(place.tree(), before, "{resolution:?}, {drives}");
        }
    }
}

#[test]
#[cfg(not(windows))]
fn an_exchange_through_a_link_to_another_drive_works_at_once() {
    let mut place = Place::new();
    place.drives = true;
    place.put(&["a/1", "b/deep/2"]);
    std::os::unix::fs::symlink(place.at("b/deep"), place.at("a/link")).unwrap();
    let moves = [("a/1", "a/link/2"), ("a/link/2", "a/1")];
    let mut work = arrange(&place, &[], &moves);
    assert_eq!(run(&place, &mut work, None), []);
    let read = |path| std::fs::read_to_string(place.at(path)).unwrap();
    assert_eq!(read("a/1"), "contents of b/deep/2");
    assert_eq!(read("b/deep/2"), "contents of a/1");
    place.undo("link");
    assert_eq!(read("a/1"), "contents of a/1");
    assert_eq!(read("b/deep/2"), "contents of b/deep/2");
}

#[test]
fn an_exchange_between_drives_is_recorded_as_what_it_amounts_to() {
    let mut place = Place::new();
    place.drives = true;
    place.put(&["a/1", "b/2", "c/3", "c/4"]);
    let moves = [
        ("a/1", "b/2"),
        ("b/2", "c/3"),
        ("c/3", "a/1"),
        ("c/4", "a/4"),
    ];
    let mut work = arrange(&place, &[], &moves);
    assert_eq!(run(&place, &mut work, None), []);
    let wanted = [
        ("b/2", "a/1"),
        ("c/3", "b/2"),
        ("a/1", "c/3"),
        ("a/4", "c/4"),
    ];
    assert_eq!(found(&place), files(&wanted));
    let undo = place.journal(place.disk()).undoable().unwrap().unwrap();
    let mut recorded: Vec<_> = undo
        .effects
        .into_iter()
        .map(|(_, effect)| match effect {
            Effect::Moved { from, to, .. } => (from, to),
            other => panic!("{other:?}"),
        })
        .collect();
    recorded.sort();
    let mut wanted = moves.map(|(from, to)| (place.at(from), place.at(to)));
    wanted.sort();
    assert_eq!(recorded, wanted);
}

#[test]
fn after_an_error_at_any_step_another_attempt_completes_the_work() {
    let (items, folders, moves) = INSIDE;
    let inside = |rest| (items, folders, moves, false, Some(rest));
    let cases: &[Case] = &[
        inside(Resolution::Skip),
        inside(Resolution::KeepBoth),
        inside(Resolution::Merge),
        (
            &["a/f/x", "a/f/y", "b/"],
            &[],
            &[("a/f", "b/g"), ("a/f/x", "b/g/y")],
            true,
            Some(Resolution::KeepBoth),
        ),
        (
            &["a/1", "a/2", "a/3", "a/4"],
            &[],
            &[
                ("a/1", "a/2"),
                ("a/2", "a/3"),
                ("a/3", "a/1"),
                ("a/4", "a/5"),
            ],
            false,
            None,
        ),
        (
            &["a/f/x", "a/g/x", "a/g/y"],
            &["a/new"],
            &[
                ("a/f", "a/g"),
                ("a/g", "a/f"),
                ("a/f/x", "a/new/x"),
                ("a/g/y", "a/g/y"),
            ],
            false,
            None,
        ),
        (
            // A file takes the name of its folder, which goes to another drive. Not there, it can be
            // for a while where another file was before.
            &["b/g/y", "b/y", "a/"],
            &[],
            &[("b/g", "a/g"), ("b/g/y", "b/g"), ("b/y", "b/h")],
            true,
            None,
        ),
        (
            &["a/1", "b/2", "b/f/x", "a/3"],
            &["b/new"],
            &[
                ("a/1", "b/2"),
                ("b/2", "a/1"),
                ("b/f", "a/f"),
                ("a/3", "b/new/3"),
            ],
            true,
            None,
        ),
    ];
    let ends = [
        Some(ErrorKind::PermissionDenied),
        Some(ErrorKind::StorageFull),
        None,
    ];
    let all = cases.iter().flat_map(|case| ends.map(|end| (*case, end)));
    side_by_side(all, |(case, end)| end_at_each_step(case, end));
}

/// Files, new folders, moves, whether folders are drives, and the decision for all conflicts.
type Case = (
    &'static [&'static str],
    &'static [&'static str],
    Moves,
    bool,
    Option<Resolution>,
);

/// Cancels the operation at each step when no error is given.
fn end_at_each_step((items, folders, moves, drives, rest): Case, kind: Option<ErrorKind>) {
    let place = || {
        let mut place = Place::new();
        place.drives = drives;
        place.put(items);
        place
    };
    let whole = place();
    let before = whole.tree();
    assert_eq!(run(&whole, &mut arrange(&whole, folders, moves), rest), []);
    let wanted = whole.tree();
    let contents = whole.contents();
    for step in 1.. {
        let place = place();
        let what = format!("{rest:?}, {moves:?}, step {step}, {kind:?}");
        let disk = kind.map_or_else(
            || place.disk(),
            |kind| place.failing(step, Fault::Error(kind)),
        );
        let journal = place.journal_unrecovered(disk.clone());
        let mut work = arrange(&place, folders, moves);
        let (first, notes) = if kind.is_none() {
            cancelled_at(&mut work, &disk, &journal, Step::Do, rest, step)
        } else {
            attempt(&mut work, &disk, &journal, Step::Do, rest)
        };
        assert_eq!(place.contents(), contents, "{what}");
        let tree = place.tree();
        let hidden = tree.keys().any(|path| path.contains("~gf-"));
        assert!(!hidden, "{what}: {tree:#?}");
        if tree != wanted {
            assert_ne!(first, Ok(vec![]), "{what}: {tree:#?}");
            let again = Step::Again(notes.entry.parse().unwrap());
            let (second, _) = attempt(&mut work, &disk, &journal, again, rest);
            assert_eq!(second, Ok(vec![]), "{what}, first {first:?}, {tree:#?}");
            if rest != Some(Resolution::KeepBoth) {
                // Which of two items keeps the name depends on which one comes first.
                assert_eq!(place.tree(), wanted, "{what}, first {first:?}, {tree:#?}");
            }
            assert_eq!(place.contents(), contents, "{what}");
        }
        drop(journal);
        // Both attempts are undone together.
        place.undo(&what);
        assert_eq!(place.tree(), before, "{what}, first {first:?}, {tree:#?}");
        let reached = kind.map_or(first.is_err(), |_| disk.reached());
        if !reached && step > 5 {
            break;
        }
    }
}

#[test]
fn cancelling_leaves_no_hidden_names_and_the_rest_can_go_on() {
    let place = Place::new();
    place.put(&["1", "2", "3", "4", "5"]);
    let moves = [("1", "2"), ("2", "1"), ("3", "4"), ("4", "3"), ("5", "6")];
    let mut work = arrange(&place, &[], &moves);
    let disk = place.disk();
    let journal = place.journal(disk.clone());
    cancelled(&mut work, &disk, &journal);
    let tree = found(&place);
    assert_eq!(tree.len(), 5);
    assert!(tree.keys().all(|path| path.len() == 1), "{tree:?}");
    let (result, _) = attempt(&mut work, &disk, &journal, Step::Do, None);
    assert_eq!(result, Ok(vec![]));
    let wanted = [("1", "2"), ("2", "1"), ("3", "4"), ("4", "3"), ("6", "5")];
    assert_eq!(found(&place), files(&wanted));
}

/// Names that go round in one large circle.
#[test]
fn cancelling_a_long_exchange_does_not_wait_for_its_end() {
    const COUNT: usize = 300;
    let place = Place::new();
    let names: Vec<String> = (0..COUNT).map(|number| format!("{number:03}")).collect();
    let items: Vec<&str> = names.iter().map(|name| &**name).collect();
    place.put(&items);
    let before = place.tree();
    let moves: Vec<_> = (0..COUNT)
        .map(|number| (items[number], items[(number + 1) % COUNT]))
        .collect();
    let mut work = arrange(&place, &[], &moves);
    // It would take 3 seconds.
    let disk = place.slow(Duration::from_millis(10));
    let journal = place.journal(disk.clone());
    let start = Instant::now();
    let notes = cancelled(&mut work, &disk, &journal);
    let time = start.elapsed();
    assert!(time < Duration::from_millis(900), "{time:?}");
    let tree = place.tree();
    assert_eq!(tree.len(), COUNT);
    assert!(!tree.keys().any(|path| path.contains("~gf-")), "{tree:?}");
    assert!(notes.moved.lock().unwrap().len() < COUNT / 2);
    let quick = place.disk();
    let again = Step::Again(notes.entry.parse().unwrap());
    let (result, _) = attempt(&mut work, &quick, &journal, again, None);
    assert_eq!(result, Ok(vec![]));
    let wanted: Vec<_> = moves.iter().map(|(from, to)| (*to, *from)).collect();
    assert_eq!(found(&place), files(&wanted));
    drop(journal);
    place.undo("circle");
    assert_eq!(place.tree(), before);
}

#[test]
fn an_item_that_was_left_out_stays_when_the_other_one_disappears() {
    // Alone, or in a circle with others that go on.
    let cases: [(&[&str], Moves); 3] = [
        (
            &["a/1", "a/2", "b/1", "b/2"],
            &[("a/1", "b/1"), ("a/2", "b/2")],
        ),
        (
            &["a/1", "a/2", "a/3", "b/1", "b/2"],
            &[("a/1", "b/1"), ("a/2", "b/2"), ("a/3", "a/1")],
        ),
        (
            &["a/f/1", "a/2", "b/1", "b/2"],
            &[("a/f", "b/1"), ("a/2", "b/2"), ("a/f/1", "b/1/3")],
        ),
    ];
    for (items, moves) in cases {
        let place = Place::new();
        place.put(items);
        let disk = place.disk();
        let journal = place.journal(disk.clone());
        let conflicts = Conflicts::new(None).asking_first();
        let mut work = arrange(&place, &[], moves);
        let (result, notes) = std::thread::scope(|scope| {
            let running = scope.spawn(|| attempt_deciding(&mut work, &disk, &journal, &conflicts));
            let wait = |count| {
                while conflicts.count() != count && !running.is_finished() {
                    std::thread::sleep(Duration::from_millis(1));
                }
            };
            let skip = |name: &str| {
                let open = conflicts.open(9);
                let wanted = open.iter().find(|c| c.existing.path.ends_with(name));
                let decision = ConflictDecision {
                    conflict: wanted.unwrap().id,
                    resolution: Resolution::Skip,
                };
                conflicts.decide(&[decision], None).unwrap();
            };
            wait(2);
            skip("1");
            std::fs::remove_file(place.at("b/1")).unwrap();
            skip("2");
            // Somebody wants the name of the first one, which stays.
            while !running.is_finished() {
                if conflicts.count() > 0 {
                    skip("1");
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            running.join().unwrap()
        });
        let left = found(&place);
        assert!(!left.keys().any(|path| path.starts_with("b/1")), "{left:?}");
        assert_eq!(left["b/2"], "contents of b/2");
        assert_eq!(left.len(), items.len() - 1, "{left:?}");
        let skipped = notes.skipped.load(Ordering::Relaxed) as usize;
        assert_eq!(skipped, if items.len() == 5 { 3 } else { 2 }, "{result:?}");
    }
}

#[test]
fn long_chains_and_many_exchanges_take_little_time() {
    const COUNT: usize = if cfg!(windows) { 2_000 } else { 20_000 };
    let folder = Path::new("");
    let name = |number: usize| folder.join(format!("{number:06}"));
    let chain = (0..COUNT).map(|number| (name(number), name(number + 1)));
    let exchanges = (0..COUNT).map(|number| (name(number), name(number ^ 1)));
    for moves in [chain.collect::<Vec<_>>(), exchanges.collect()] {
        let place = Place::new();
        for (from, _) in &moves {
            std::fs::File::create(place.at("").join(from)).unwrap();
        }
        std::fs::write(place.at("000000"), "first").unwrap();
        let is_at = |name: &Path| {
            let data = std::fs::metadata(place.at("").join(name));
            data.is_ok_and(|data| data.len() > 0)
        };
        let all = moves.iter().map(|(from, to)| Relocation {
            from: place.at("").join(from),
            to: place.at("").join(to),
        });
        let mut work = Arrange::new(vec![], all.collect(), false);
        let start = Instant::now();
        assert_eq!(run(&place, &mut work, None), []);
        assert!(is_at(&name(1)));
        place.undo("many");
        assert!(is_at(&name(0)));
        let time = start.elapsed();
        assert!(time < Duration::from_secs(180), "{time:?}");
    }
}

#[test]
fn some_of_the_failed_items_are_tried_again_alone() {
    use crate::work::Work;
    let place = Place::new();
    place.put(&["1", "2", "3"]);
    let moves = [("1", "new/1"), ("2", "new/2"), ("3", "missing/3")];
    let mut work = arrange(&place, &["new"], &moves);
    // Nothing can be created or renamed.
    std::fs::write(place.at("new"), "in the way").unwrap();
    let errors = run(&place, &mut work, None);
    let of = |name: &str| errors.iter().position(|(_, path)| path.ends_with(name));
    assert_eq!(errors.len(), 4, "{errors:?}");
    std::fs::remove_file(place.at("new")).unwrap();
    place.put(&["missing/"]);
    let disk = place.disk();
    let journal = place.journal(disk.clone());
    let again = |work: &mut dyn Work| {
        let (result, _) = attempt(work, &disk, &journal, Step::Do, None);
        assert_eq!(result.unwrap(), []);
    };
    let mut second = work.split(&[of("2").unwrap()]).unwrap();
    again(&mut *second);
    let there = |names: &[&str]| {
        assert_eq!(found(&place).keys().collect::<Vec<_>>(), names);
    };
    there(&["1", "3", "new/2"]);
    again(&mut work);
    there(&["missing/3", "new/1", "new/2"]);
}
