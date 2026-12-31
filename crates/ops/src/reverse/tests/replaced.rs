//! Items whose former versions are gone for good, and recycle bins with little room.

use super::*;
use crate::disk::faulty::Faulty;
use crate::testing::{Notes, Real, attempt_agreed};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// How what was replaced became impossible to bring back.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lost {
    /// The user agreed, because no recycle bin took it.
    Replaced,
    /// It was in the recycle bin, which was emptied since.
    Purged,
}

const FILES: &[&str] = &[
    "a/f/new",
    "a/f/taken",
    "a/one",
    "a/two",
    "b/f/taken",
    "b/one",
];

/// Copies or moves a folder and two files to where one file of each is taken.
fn replace(mode: Mode, drives: bool, lost: Lost) -> Place {
    let mut place = Place::new();
    (place.drives, place.limit) = (drives, Some(1000));
    place.put(FILES);
    let names = ["f", "one", "two"];
    let entries = names.map(|name| Entry {
        source: place.at("a").join(name),
        target: place.at("b").join(name),
        decision: None,
    });
    let mut work = Transferring {
        mode,
        entries: entries.into(),
    };
    let disk = place.disk();
    if lost == Lost::Replaced {
        disk.shrink_bin(0);
    }
    let journal = place.journal(disk.clone());
    let (result, _) = attempt_agreed(&mut work, &disk, &journal);
    assert_eq!(result, Ok(vec![]));
    let bin = place.beside("bin");
    assert_eq!(count(&bin), if lost == Lost::Replaced { 0 } else { 2 });
    for item in fs::read_dir(bin).unwrap() {
        fs::remove_file(item.unwrap().path()).unwrap();
    }
    place
}

fn count(folder: &Path) -> usize {
    fs::read_dir(folder).unwrap().count()
}

fn each(test: impl Fn(Mode, bool, Lost, &str) + Sync) {
    let ways = [Lost::Replaced, Lost::Purged].map(|lost| [(false, lost), (true, lost)]);
    let all = [Mode::Copy, Mode::Move]
        .into_iter()
        .flat_map(|mode| ways.into_iter().flatten().map(move |way| (mode, way)));
    side_by_side(all, |(mode, (drives, lost))| {
        let what = format!("{mode:?}, drives {drives}, {lost:?}");
        test(mode, drives, lost, &what);
    });
}

/// The new files took the place of others that nobody has any more. Everything else is undone.
fn check(place: &Place, mode: Mode, what: &str) {
    let tree = place.tree();
    for file in ["one", "f/taken"] {
        let new = format!("contents of a/{file}");
        assert_eq!(tree[&format!("b/{file}")], new, "{what}: {tree:#?}");
        let there = tree.contains_key(&format!("a/{file}"));
        assert_eq!(there, mode == Mode::Copy, "{what}: {tree:#?}");
    }
    for file in ["two", "f/new"] {
        let old = format!("contents of a/{file}");
        assert_eq!(tree[&format!("a/{file}")], old, "{what}: {tree:#?}");
        assert!(!tree.contains_key(&format!("b/{file}")), "{what}");
    }
}

fn undo(place: &Place, disk: &Arc<Faulty<Real>>) -> Option<(Result<Vec<ErrorInfo>>, Notes)> {
    let journal = place.journal_unrecovered(disk.clone());
    let (step, mut work) = reversal(journal.undoable().unwrap()?, false);
    Some(attempt(&mut work, disk, &journal, step, None))
}

#[test]
fn what_took_the_place_of_a_lost_file_stays_and_the_rest_is_undone() {
    each(|mode, drives, lost, what| {
        let place = replace(mode, drives, lost);
        let after = place.tree();
        let (result, notes) = undo(&place, &place.disk()).unwrap();
        assert_eq!(result, Ok(vec![]), "{what}");
        assert_eq!(notes.skipped.load(Ordering::Relaxed), 2, "{what}");
        check(&place, mode, what);
        // It is undone, and nothing is left of it that could be undone later.
        assert!(!turn(&place, false, what));
        let undone = place.tree();
        for _ in 0..2 {
            assert!(turn(&place, true, what));
            assert_eq!(place.tree(), after, "{what}");
            assert!(turn(&place, false, what));
            assert_eq!(place.tree(), undone, "{what}");
        }
    });
}

#[test]
fn a_crash_while_undoing_does_not_take_what_stays() {
    each(|mode, drives, lost, what| {
        for step in 1.. {
            let place = replace(mode, drives, lost);
            let disk = place.failing(step, Fault::Crash);
            let _ = undo(&place, &disk).unwrap();
            let reached = disk.reached();
            let what = format!("{what}, step {step}");
            turn(&place, false, &what);
            check(&place, mode, &what);
            let hidden = place.tree().into_keys().any(|path| path.contains("~gf-"));
            assert!(!hidden, "{what}");
            if !reached {
                assert!(step > 5, "{what}");
                break;
            }
        }
    });
}

/// The power fails while files are replaced for good. Either file is complete, and the new one is
/// never taken away when the old one is gone.
#[test]
fn a_crash_while_files_are_lost_leaves_one_of_the_two() {
    for mode in [Mode::Copy, Mode::Move] {
        for drives in [false, true] {
            for step in 1.. {
                let mut place = Place::new();
                (place.drives, place.limit) = (drives, Some(0));
                place.put(&["a/one", "b/one"]);
                let mut work = Transferring {
                    mode,
                    entries: vec![Entry {
                        source: place.at("a/one"),
                        target: place.at("b/one"),
                        decision: None,
                    }],
                };
                let disk = place.failing(step, Fault::Crash);
                let journal = place.journal_unrecovered(disk.clone());
                let _ = attempt_agreed(&mut work, &disk, &journal);
                drop(journal);
                let what = format!("{mode:?}, drives {drives}, step {step}");
                for undone in [false, true] {
                    if undone {
                        turn(&place, false, &what);
                    } else {
                        drop(place.journal(place.disk()));
                    }
                    let tree = place.tree();
                    let file = tree.get("b/one").map(|text| &**text);
                    let known = ["contents of a/one", "contents of b/one"];
                    assert!(
                        file.is_some_and(|text| known.contains(&text)),
                        "{what}: {tree:#?}"
                    );
                    let new = tree.values().filter(|text| **text == known[0]).count();
                    assert!(new >= 1, "{what}: {tree:#?}");
                    assert!(!tree.keys().any(|path| path.contains("~gf-")), "{what}");
                }
                if !disk.reached() {
                    assert!(step > 5, "{what}");
                    break;
                }
            }
        }
    }
}

#[test]
fn what_only_replaced_files_for_good_cannot_be_undone() {
    for mode in [Mode::Copy, Mode::Move] {
        let mut place = Place::new();
        place.limit = Some(0);
        place.put(&["a/one", "b/one", "x"]);
        let disk = place.disk();
        let journal = place.journal(disk.clone());
        let mut work = Arrange::new(
            vec![],
            vec![Relocation {
                from: place.at("x"),
                to: place.at("y"),
            }],
            false,
        );
        let (result, _) = attempt(&mut work, &disk, &journal, Step::Do, None);
        assert_eq!(result, Ok(vec![]));
        let mut work = Transferring {
            mode,
            entries: vec![Entry {
                source: place.at("a/one"),
                target: place.at("b/one"),
                decision: None,
            }],
        };
        let (result, notes) = attempt_agreed(&mut work, &disk, &journal);
        assert_eq!(result, Ok(vec![]));
        assert!(!journal.can_undo(notes.entry.parse().unwrap()), "{mode:?}");
        drop(journal);
        // The change before is the next to be undone, also after a restart.
        assert!(turn(&place, false, "the other"));
        assert!(place.tree().contains_key("x"));
        assert!(!turn(&place, false, "nothing is left"));
        assert_eq!(place.tree()["b/one"], "contents of a/one");
    }
}

/// Undoing brought the old files back. The user never agreed to lose them.
#[test]
fn doing_it_again_replaces_nothing_for_good() {
    for name in ["copy", "replaced files", "replaced files on another drive"] {
        let case = CASES.iter().find(|case| case.name == name).unwrap();
        let mut place = case.place();
        place.limit = Some(1000);
        case.carry_out(&place);
        let after = place.tree();
        assert!(turn(&place, false, name));
        let undone = place.tree();
        let disk = place.disk();
        disk.shrink_bin(3);
        let journal = place.journal(disk.clone());
        let (step, mut work) = reversal(journal.redoable().unwrap().unwrap(), true);
        for _ in 0..2 {
            let (result, _) = attempt(&mut work, &disk, &journal, step, None);
            let errors = result.unwrap();
            assert!(!errors.is_empty(), "{name}");
            let is = |error: &ErrorInfo| error.code == ErrorCode::NoRecycleBin;
            assert!(errors.iter().all(is), "{name}: {errors:?}");
            let tree = place.tree();
            for (path, text) in undone.iter().filter(|(path, _)| path.starts_with("b/")) {
                assert_eq!(tree.get(path), Some(text), "{name}");
            }
            assert_ne!(tree, undone, "{name}: the others");
        }
        // Once there is room it can be completed.
        disk.shrink_bin(1000);
        let (result, _) = attempt(&mut work, &disk, &journal, step, None);
        assert_eq!(result, Ok(vec![]), "{name}");
        assert_eq!(place.tree(), after, "{name}");
    }
}

/// Everything that belongs to an operation takes part in its undoing: neither the files that come
/// back nor those that leave may be removed from the bin on the way, however small it is.
#[test]
fn a_bin_with_little_room_loses_nothing_that_comes_back() {
    let with_bin = |case: &&Case| case.mode.is_some();
    side_by_side(CASES.iter().filter(with_bin), |case| {
        let mut refused = 0;
        let mut done = 0;
        for limit in 0..120 {
            let mut place = case.place();
            let before = place.tree();
            let contents = place.contents();
            place.limit = Some(1000);
            case.carry_out(&place);
            let after = place.tree();
            place.limit = Some(limit);
            let mut now = &after;
            for redo in [false, true, false] {
                let what = format!("{}, limit {limit}, redo {redo}", case.name);
                let result = try_turn(&place, redo).unwrap();
                assert_eq!(place.contents(), contents, "{what}");
                let bin = place.beside("bin");
                for item in fs::read_dir(bin).unwrap() {
                    let name = item.unwrap().file_name();
                    assert!(!name.to_string_lossy().starts_with('~'), "{what}");
                }
                let wanted = if redo { &after } else { &before };
                match result {
                    Ok(errors) if errors.is_empty() => {
                        done += 1;
                        now = wanted;
                        assert_eq!(place.tree(), *now, "{what}");
                    }
                    Ok(errors) => {
                        refused += 1;
                        assert!(redo, "{what}");
                        assert_eq!(errors[0].code, ErrorCode::NoRecycleBin, "{what}");
                        break;
                    }
                    Err(error) => {
                        refused += 1;
                        assert_eq!(error.code, ErrorCode::NoRecycleBin, "{what}");
                        assert_eq!(place.tree(), *now, "{what}");
                        break;
                    }
                }
            }
        }
        assert!(
            refused > 0 || case.name == "folder to another drive",
            "{}",
            case.name
        );
        assert!(done > 0, "{}", case.name);
    });
}

/// The least with which undoing and redoing work.
fn least_limit(case: &Case) -> Option<u64> {
    (0..200).find(|limit| {
        let mut place = case.place();
        place.limit = Some(1000);
        case.carry_out(&place);
        place.limit = Some(*limit);
        [false, true]
            .iter()
            .all(|redo| try_turn(&place, *redo) == Some(Ok(vec![])))
    })
}

/// The same with a crash at each step, where the bin has just enough room.
#[test]
fn a_crash_with_little_room_in_the_bin_loses_nothing() {
    let with_bin = |case: &&Case| case.mode.is_some();
    side_by_side(CASES.iter().filter(with_bin), |case| {
        let limit = least_limit(case);
        for redo in [false, true] {
            for step in 1.. {
                let mut place = case.place();
                let contents = place.contents();
                place.limit = Some(1000);
                case.carry_out(&place);
                place.limit = limit;
                let what = format!("{}, redo {redo}, step {step}", case.name);
                if redo {
                    turn(&place, false, &what);
                }
                let disk = place.failing(step, Fault::Crash);
                let journal = place.journal_unrecovered(disk.clone());
                let next = if redo {
                    journal.redoable()
                } else {
                    journal.undoable()
                };
                let (kind, mut work) = reversal(next.unwrap().unwrap(), redo);
                let _ = attempt(&mut work, &disk, &journal, kind, None);
                drop(journal);
                drop(place.journal(place.disk()));
                let told = place.tree();
                assert_eq!(place.contents(), contents, "{what}: {told:#?}");
                assert_eq!(count_aside(&place), 0, "{what}");
                if !disk.reached() {
                    break;
                }
            }
        }
    });
}

/// The same when it is cancelled, and the user goes on or turns back after that. What had left the
/// bin is back there then, beside what came. Together they can be too big for it until Windows
/// makes room for the next item, but the operation puts none there after that.
#[test]
fn cancelling_with_little_room_in_the_bin_loses_nothing() {
    let with_bin = |case: &&Case| case.mode.is_some();
    side_by_side(CASES.iter().filter(with_bin), |case| {
        let limit = least_limit(case);
        for redo in [false, true] {
            for step in 1.. {
                let mut place = case.place();
                let contents = place.contents();
                place.limit = Some(1000);
                case.carry_out(&place);
                place.limit = limit;
                let what = format!("{}, redo {redo}, step {step}", case.name);
                if redo {
                    turn(&place, false, &what);
                }
                let disk = place.disk();
                let journal = place.journal(disk.clone());
                let next = if redo {
                    journal.redoable()
                } else {
                    journal.undoable()
                };
                let (kind, mut work) = reversal(next.unwrap().unwrap(), redo);
                let (result, _) = cancelled_at(&mut work, &disk, &journal, kind, None, step);
                drop(journal);
                assert_eq!(count_aside(&place), 0, "{what}");
                assert_eq!(place.contents(), contents, "{what}");
                if result.is_ok() && !disk.happened() {
                    break;
                }
                for redo in [redo, !redo] {
                    let _ = try_turn(&place, redo);
                    assert_eq!(place.contents(), contents, "{what}, then redo {redo}");
                }
            }
        }
    });
}

fn count_aside(place: &Place) -> usize {
    let items = fs::read_dir(place.beside("bin")).unwrap();
    let names = items.map(|item| item.unwrap().file_name());
    names
        .filter(|name| name.to_string_lossy().starts_with("~gf-"))
        .count()
}

/// Copies a file over another one on a drive that is taken away then.
fn unplugged() -> (Place, Arc<Faulty<Real>>, Vec<(PathBuf, PathBuf)>) {
    let mut place = Place::new();
    (place.drives, place.limit) = (true, Some(1000));
    place.put(&["a/one", "b/one"]);
    let mut work = Transferring {
        mode: Mode::Copy,
        entries: vec![Entry {
            source: place.at("a/one"),
            target: place.at("b/one"),
            decision: None,
        }],
    };
    let disk = place.disk();
    let journal = place.journal(disk.clone());
    let (result, _) = attempt_agreed(&mut work, &disk, &journal);
    assert_eq!(result, Ok(vec![]));
    let away = [place.at("b"), place.beside("bin")];
    let away = away.map(|path| (path.clone(), path.with_extension("away")));
    for (from, to) in &away {
        fs::rename(from, to).unwrap();
    }
    disk.unplug(true);
    (place, disk, away.into())
}

/// Nothing is found then, but nothing is lost either.
#[test]
fn an_undo_without_the_drive_can_be_made_later() {
    let (place, disk, away) = unplugged();
    for _ in 0..2 {
        let (result, _) = undo(&place, &disk).unwrap();
        assert_eq!(result.unwrap_err().code, ErrorCode::Offline);
    }
    for (from, to) in away {
        fs::rename(to, from).unwrap();
    }
    assert!(turn(&place, false, "the drive is there again"));
    assert_eq!(place.tree()["b/one"], "contents of b/one");
    assert!(turn(&place, true, "again"));
    assert_eq!(place.tree()["b/one"], "contents of a/one");
}

/// Another drive has the letter, or somebody deleted both files. Nobody can tell what is right.
#[test]
fn an_undo_keeps_the_record_when_neither_file_is_found() {
    let (place, disk, away) = unplugged();
    disk.unplug(false);
    for (from, _) in &away {
        fs::create_dir(from).unwrap();
    }
    let (result, _) = undo(&place, &disk).unwrap();
    assert_eq!(result.unwrap_err().code, ErrorCode::Changed);
    for (from, to) in away {
        fs::remove_dir(&from).unwrap();
        fs::rename(to, from).unwrap();
    }
    assert!(turn(&place, false, "the drive is there again"));
    assert_eq!(place.tree()["b/one"], "contents of b/one");
}

/// An operation that is still running has taken it out of the bin, see `room`.
#[test]
fn an_undo_waits_for_what_another_operation_keeps_beside_the_bin() {
    let (place, disk, away) = unplugged();
    disk.unplug(false);
    for (from, to) in away {
        fs::rename(to, from).unwrap();
    }
    let bin = fs::read_dir(place.beside("bin")).unwrap().next().unwrap();
    let bin = bin.unwrap().path();
    fs::rename(&bin, crate::room::aside(&bin)).unwrap();
    let (result, _) = undo(&place, &disk).unwrap();
    assert_eq!(result.unwrap_err().code, ErrorCode::InUse);
    fs::rename(crate::room::aside(&bin), &bin).unwrap();
    assert!(turn(&place, false, "the other one has ended"));
    assert_eq!(place.tree()["b/one"], "contents of b/one");
}
