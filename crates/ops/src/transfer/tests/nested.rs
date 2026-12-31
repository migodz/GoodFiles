//! Sources and targets that lie inside each other.

use super::waiting::{asking, for_good, until};
use super::*;
use std::collections::BTreeMap;

fn texts(place: &Place, folder: &str) -> BTreeMap<String, String> {
    let files = place.files(folder).into_iter();
    let shown = files.map(|(path, text)| {
        let path = path.strip_prefix(place.at("")).unwrap();
        (path.to_string_lossy().replace('\\', "/"), text)
    });
    shown.collect()
}

fn all(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    let owned = items.iter().map(|(a, b)| (a.to_string(), b.to_string()));
    owned.collect()
}

/// Decides about each conflict in the same way until the end.
fn answered(
    disk: &dyn Disk,
    way: Way,
    entries: Vec<Entry>,
    conflicts: &Conflicts,
    resolution: Resolution,
) -> Outcome {
    std::thread::scope(|scope| {
        let running = scope.spawn(|| way.run_again(disk, conflicts, entries, vec![]));
        while !running.is_finished() {
            for open in conflicts.open(9) {
                let decision = ConflictDecision {
                    conflict: open.id,
                    resolution,
                };
                let _ = conflicts.decide(&[decision], None);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        running.join().unwrap().0
    })
}

/// The folder that a source is united with contains the source, and the source another folder of
/// the same name.
#[test]
fn a_folder_that_is_united_with_the_one_around_it_replaces_no_source() {
    for mode in [Mode::Move, Mode::Copy] {
        for rest in [
            Resolution::Replace,
            Resolution::KeepNewer,
            Resolution::Merge,
        ] {
            for bin in [true, false] {
                for (numbers, workers) in [(true, 1), (false, 1), (true, 8)] {
                    let place = Place::new();
                    place.put_old("t/x/x/f", "outer", 60);
                    place.put_old("t/x/x/x/f", "inner", 5);
                    place.put_old("t/x/x/x/g", "inner g", 5);
                    let mut disk = place.disk();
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
                    let conflicts = Conflicts::new(Some(rest)).agreed();
                    let entries = vec![place.entry("t/x/x", "t/x")];
                    // Only for `Merge`, which does not decide about files.
                    let outcome = answered(&disk, way, entries, &conflicts, Resolution::KeepBoth);
                    let what = format!("{mode:?} {rest:?} {bin} {numbers} {workers}");
                    assert_eq!(codes(&outcome), [], "{what}");
                    assert!(place.files("bin").is_empty(), "{what}");
                    let wanted = if mode == Mode::Move {
                        all(&[
                            ("t/x/f", "outer"),
                            ("t/x/x/f", "inner"),
                            ("t/x/x/g", "inner g"),
                        ])
                    } else {
                        all(&[
                            ("t/x/f", "outer"),
                            ("t/x/x/f", "outer"),
                            ("t/x/x/f (2)", "inner"),
                            ("t/x/x/g", "inner g"),
                            ("t/x/x/x/f", "inner"),
                            ("t/x/x/x/g", "inner g"),
                        ])
                    };
                    assert_eq!(texts(&place, "t"), wanted, "{what}");
                    no_temporary_files(&place);
                }
            }
        }
    }
}

/// Even when the user chooses that for the two files.
#[test]
fn a_source_that_waits_is_not_replaced_by_another_one() {
    for chosen in [true, false] {
        let place = Place::new();
        for (path, text) in [
            ("a/x", "first"),
            ("b/x", "second"),
            ("c/x", "third"),
            ("d/x", "fourth"),
        ] {
            place.put(path, text);
        }
        let disk = place.disk().with_bin(None);
        let conflicts = asking();
        let entries = vec![place.entry("a/x", "b/x"), place.entry("b/x", "c/x")];
        let conflicts = if chosen {
            conflicts
        } else {
            Conflicts::new(Some(Resolution::Replace)).agreed()
        };
        let outcome = answered(&disk, MOVE, entries, &conflicts, Resolution::Replace);
        let all: Vec<_> = place.files("").into_iter().map(|(_, text)| text).collect();
        assert!(all.contains(&"first".to_owned()), "{chosen} {all:?}");
        assert!(all.contains(&"second".to_owned()), "{chosen} {all:?}");
        assert!(codes(&outcome).iter().all(|c| *c == ErrorCode::Unsupported));
    }
}

/// A folder that cannot be moved into itself is a source like any other, and a later attempt may
/// want it.
#[test]
fn a_source_that_was_refused_is_not_replaced_by_another_one() {
    for (mode, numbers) in [(Mode::Move, true), (Mode::Copy, false)] {
        for turned in [false, true] {
            let place = Place::new();
            place.put_old("t/x/a", "stays", 60);
            place.put_old("t/f/a", "comes", 5);
            let mut disk = place.disk().with_bin(None);
            if !numbers {
                disk = disk.unnumbered();
            }
            let mut entries = vec![place.entry("t/x", "t/x/in"), place.entry("t/f", "t/x")];
            if turned {
                entries.reverse();
            }
            let conflicts = Conflicts::new(Some(Resolution::Replace)).agreed();
            let way = Way { mode, ..COPY };
            let (outcome, _) = way.run_again(&disk, &conflicts, entries, vec![]);
            assert_eq!(outcome.failures.len(), 1);
            assert_eq!(texts(&place, "t")["t/x/a"], "stays", "{mode:?} {turned}");
            assert!(texts(&place, "t/x").values().any(|text| text == "comes"));
        }
    }
}

/// What a copy leaves in its target for a moment is nothing to copy.
#[test]
fn a_folder_that_is_copied_while_something_arrives_in_it_gets_no_temporary_files() {
    for round in 0..60 {
        let place = Place::new();
        for number in 0..12 {
            place.put(&format!("c/f/{number}"), "arrives");
            place.put(&format!("b/f/old {number}"), "is there");
        }
        let entries = vec![place.entry("c/f", "b/f"), place.entry("b/f", "b/f")];
        let entries = if round % 2 == 0 {
            entries
        } else {
            entries.into_iter().rev().collect()
        };
        let way = Way { workers: 8, ..COPY }.rest(Resolution::Merge);
        let (outcome, _) = way.run(&place.disk(), entries);
        assert_eq!(codes(&outcome), []);
        no_temporary_files(&place);
    }
}

#[test]
fn items_inside_other_ones_are_counted_once_they_are_done() {
    for drives in [true, false] {
        for turned in [true, false] {
            let place = Place::new();
            place.put("a/y/g/x", "inside");
            place.put("a/y/z", "beside");
            let mut entries = vec![place.entry("a/y", "b/y"), place.entry("a/y/g/x", "b/x")];
            if turned {
                entries.reverse();
            }
            fs::create_dir(place.at("b")).unwrap();
            let disk = if drives { place.drives() } else { place.disk() };
            // Compares what is done with the total.
            let (_, _) = MOVE.run(&disk, entries);
        }
    }
}

/// The user hears about this conflict which name the item gets.
#[test]
fn the_name_for_keeping_both_is_the_one_that_was_shown() {
    let place = Place::new();
    for path in ["b/x", "a/1/x", "a/2/x"] {
        place.put(path, path);
    }
    let disk = place.disk();
    let conflicts = asking();
    let notes = Notes::default();
    let control = Control::new(Arc::default());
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
        mode: Mode::Move,
        verify: false,
        workers: 1,
        names: None,
        deleted: None,
        exact: None,
    };
    let entries = vec![place.entry("a/1/x", "b/x"), place.entry("a/2/x", "b/x")];
    std::thread::scope(|scope| {
        let running = scope.spawn(|| {
            let entries = transfer.ask_first(entries).unwrap();
            transfer.run(entries, vec![])
        });
        until(&|| conflicts.count() == 2 || running.is_finished());
        let open = conflicts.open(9);
        let decide = |conflict: &gf_contracts::ops::Conflict| {
            let keep = conflict.keep_both_name.contains("(3)");
            ConflictDecision {
                conflict: conflict.id,
                resolution: if keep {
                    Resolution::KeepBoth
                } else {
                    Resolution::Skip
                },
            }
        };
        let decisions: Vec<_> = open.iter().map(decide).collect();
        conflicts.decide(&decisions, None).unwrap();
        assert_eq!(codes(&running.join().unwrap()), []);
    });
    assert!(place.has("b/x (3)") && !place.has("b/x (2)"));
}

/// Only a folder that is still there can tell that a file is gone from it.
#[test]
fn a_file_whose_drive_disappears_was_not_moved() {
    let mut seen = 0;
    for step in 1..40 {
        let place = Place::new();
        place.put("a/f", "contents");
        fs::create_dir(place.at("b")).unwrap();
        let disk = place.drives();
        let (from, to) = (place.at("a"), place.at("away"));
        disk.at_step(step, move || fs::rename(from, to).unwrap());
        let notes = Notes::default();
        let control = Control::new(Arc::default());
        let entries = vec![place.entry("a/f", "b/f")];
        let conflicts = Conflicts::new(None);
        let outcome = MOVE.run_with(
            &control,
            &disk,
            &conflicts,
            entries,
            vec![],
            &notes,
            &|| false,
        );
        if !disk.happened() {
            break;
        }
        if place.has("away/f") {
            seen += 1;
            assert_eq!(outcome.failures.len(), 1, "step {step}");
            assert!(!lock(&notes.seen).iter().any(|s| s.starts_with("moved")));
            let moved = |effect: &Effect| matches!(effect, Effect::Moved { .. });
            assert!(!notes.done().iter().any(moved), "step {step}");
        }
    }
    assert!(seen > 3);
}

/// The last decision can come at any moment.
#[test]
fn a_decision_is_never_missed_while_it_comes() {
    use super::super::conflicts::Next;
    let place = Place::new();
    place.put("a", "new");
    place.put("b", "old");
    let disk = place.disk();
    let facts = |name: &str| disk.facts(&place.at(name)).unwrap();
    let (new, old) = (facts("a"), facts("b"));
    for _ in 0..20_000 {
        let conflicts = Conflicts::new(None);
        let item = Item::new(place.entry("a", "b"), new, false);
        let asked = conflicts.ask(item, (old, None), place.at("a"), place.at("c"));
        assert!(asked.is_ok());
        std::thread::scope(|scope| {
            scope.spawn(|| for_good(&conflicts, Resolution::KeepBoth));
            loop {
                match conflicts.next() {
                    Next::Open => std::hint::spin_loop(),
                    Next::Decided => break,
                    Next::Settled => panic!("nobody would look at it"),
                }
            }
        });
        assert_eq!(conflicts.take_decided().len(), 1);
    }
}

/// As when both are found in a search. The folder is united with another one, or goes to another
/// drive.
#[test]
fn an_item_goes_with_the_selected_folder_around_it() {
    for (drives, there) in [(true, true), (true, false), (false, true), (false, false)] {
        for turned in [true, false] {
            let place = Place::new();
            place.put("a/y/g/x", "inside");
            place.put("a/y/z", "beside");
            fs::create_dir_all(place.at(if there { "b/y" } else { "b" })).unwrap();
            let mut entries = vec![
                place.entry("a/y", "b/y"),
                place.entry("a/y/g", "b/g"),
                place.entry("a/y/g/x", "b/x"),
            ];
            if turned {
                entries.reverse();
            }
            let disk = if drives { place.drives() } else { place.disk() };
            let (outcome, notes) = MOVE.rest(Resolution::Merge).run(&disk, entries);
            assert_eq!(codes(&outcome), []);
            let wanted = all(&[("b/y/g/x", "inside"), ("b/y/z", "beside")]);
            assert_eq!(texts(&place, ""), wanted, "{drives} {there} {turned}");
            let of_x = notes.done().into_iter().filter(|effect| match effect {
                Effect::Moved { from, .. } => from.ends_with("x"),
                _ => false,
            });
            assert!(of_x.count() <= 1);
        }
    }
}

/// A folder that is in its place already takes nothing along.
#[test]
fn an_item_leaves_a_selected_folder_that_stays() {
    let place = Place::new();
    place.put("a/y/x", "inside");
    let entries = vec![place.entry("a/y", "a/y"), place.entry("a/y/x", "a/x")];
    let (outcome, _) = MOVE.run(&place.disk(), entries);
    assert_eq!(codes(&outcome), []);
    assert_eq!(texts(&place, ""), all(&[("a/x", "inside")]));
}
