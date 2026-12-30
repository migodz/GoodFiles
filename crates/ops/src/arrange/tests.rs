use super::{Arrange, Relocation};
use crate::disk::faulty::Fault;
use crate::effects::Effect;
use crate::journal::Step;
use crate::testing::{Place, attempt, cancelled};
use gf_contracts::ErrorCode;
use gf_contracts::ops::Resolution;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;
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
        // A folder takes the name of a file in it.
        (
            &["f/a", "f/b"],
            &[],
            &[("f/a", "g"), ("f", "f/a"), ("f/b", "b")],
            &[("f/a", "f/a"), ("b", "f/b")],
        ),
    ];
    for (items, folders, moves, wanted) in cases {
        let place = Place::new();
        place.put(items);
        let mut work = arrange(&place, folders, moves);
        let errors = run(&place, &mut work, None);
        if moves.contains(&("f", "f/a")) {
            // Only this cannot be, because a folder cannot contain itself.
            assert_eq!(errors, [(ErrorCode::Unsupported, "f".into())]);
            assert_eq!(found(&place), files(&[("g", "f/a"), ("b", "f/b")]));
        } else {
            assert_eq!(errors, [], "{moves:?}");
            assert_eq!(found(&place), files(wanted), "{moves:?}");
        }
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
fn impossible_moves_are_refused_one_by_one() {
    let place = Place::new();
    place.put(&["f/x", "1", "2", "3"]);
    let moves = [
        ("f", "f/sub/f"),
        ("1", "a"),
        ("1", "b"),
        ("2", "c"),
        ("3", "c"),
        ("gone", "d"),
    ];
    let mut work = arrange(&place, &[], &moves);
    let mut errors = run(&place, &mut work, Some(Resolution::KeepBoth));
    errors.sort_by(|a, b| a.1.cmp(&b.1));
    let wanted = [
        (ErrorCode::InvalidRequest, "1".into()),
        (ErrorCode::Unsupported, "f".into()),
        (ErrorCode::NotFound, "gone".into()),
    ];
    assert_eq!(errors, wanted);
    // Of two items for one name the second is a conflict like any other.
    let wanted = [("a", "1"), ("c", "2"), ("c (2)", "3"), ("f/x", "f/x")];
    assert_eq!(found(&place), files(&wanted));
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
    let cases: &[(&[&str], &[&str], Moves, bool)] = &[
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
        ),
    ];
    for (items, folders, moves, drives) in cases {
        let place = || {
            let mut place = Place::new();
            place.drives = *drives;
            place.put(items);
            place
        };
        let whole = place();
        let before = whole.tree();
        assert_eq!(run(&whole, &mut arrange(&whole, folders, moves), None), []);
        let wanted = whole.tree();
        let contents = whole.contents();
        for kind in [ErrorKind::PermissionDenied, ErrorKind::StorageFull] {
            let mut step = 1;
            loop {
                let place = place();
                let what = format!("{moves:?}, step {step}, {kind:?}");
                let disk = place.failing(step, Fault::Error(kind));
                let journal = place.journal_unrecovered(disk.clone());
                let mut work = arrange(&place, folders, moves);
                let (first, notes) = attempt(&mut work, &disk, &journal, Step::Do, None);
                assert_eq!(place.contents(), contents, "{what}");
                let tree = place.tree();
                let hidden = tree.keys().any(|path| path.contains("~gf-"));
                assert!(!hidden, "{what}: {tree:#?}");
                if tree != wanted {
                    assert_ne!(first, Ok(vec![]), "{what}: {tree:#?}");
                    let again = Step::Again(notes.entry.parse().unwrap());
                    let (second, _) = attempt(&mut work, &disk, &journal, again, None);
                    assert_eq!(second, Ok(vec![]), "{what}, first {first:?}, {tree:#?}");
                    assert_eq!(place.tree(), wanted, "{what}, first {first:?}, {tree:#?}");
                }
                drop(journal);
                // Both attempts are undone together.
                place.undo(&what);
                assert_eq!(place.tree(), before, "{what}, first {first:?}, {tree:#?}");
                if !disk.reached() {
                    break;
                }
                step += 1;
            }
            assert!(step > 5);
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
        assert!(time < Duration::from_secs(60), "{time:?}");
    }
}
