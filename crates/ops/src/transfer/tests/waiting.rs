//! What a transfer waits for: decisions before it begins, space, and a connection.

use super::*;
use crate::disk::frail::Frail;
use gf_contracts::ops::PauseReason;

const PATIENCE: Duration = Duration::from_secs(20);

pub(super) fn until(what: &dyn Fn() -> bool) {
    let start = Instant::now();
    while !what() {
        if start.elapsed() > PATIENCE {
            // The transfer has not ended either.
            panic!("nothing happened");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Runs a transfer that asks first, and what somebody does meanwhile.
pub(super) fn beside(
    disk: &dyn Disk,
    way: Way,
    entries: Vec<Entry>,
    conflicts: &Conflicts,
    meanwhile: impl FnOnce(&Control, &Notes),
) -> (Outcome, Notes) {
    let notes = Notes::default();
    let control = Control::new(Arc::default());
    let lost = || false;
    let outcome = std::thread::scope(|scope| {
        let run = || way.run_with(&control, disk, conflicts, entries, vec![], &notes, &lost);
        let running = scope.spawn(run);
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            meanwhile(&control, &notes);
        }));
        if let Err(panic) = done {
            control.cancel();
            std::panic::resume_unwind(panic);
        }
        running.join().unwrap()
    });
    if !control.is_cancelled() {
        assert_eq!(
            (control.items() as i64, control.bytes() as i64),
            (
                notes.items.load(Ordering::Relaxed),
                notes.bytes.load(Ordering::Relaxed)
            ),
        );
    }
    (outcome, notes)
}

pub(super) fn asking() -> Conflicts {
    Conflicts::new(None).asking_first()
}

fn decide(conflicts: &Conflicts, name: &str, resolution: Resolution) {
    let open = conflicts.open(100);
    let found = open.iter().find(|c| c.existing.path.ends_with(name));
    let decision = ConflictDecision {
        conflict: found.unwrap().id,
        resolution,
    };
    conflicts.decide(&[decision], None).unwrap();
}

#[test]
fn nothing_is_written_before_all_names_are_decided() {
    for way in [COPY, MOVE] {
        let place = Place::new();
        for name in ["free", "one", "two"] {
            place.put(&format!("a/{name}"), &format!("new {name}"));
        }
        place.put("b/one", "old one");
        place.put("b/two", "old two");
        let before = place.files("b");
        let names = ["free", "one", "two"];
        let entries = names.map(|n| place.entry(&format!("a/{n}"), &format!("b/{n}")));
        let conflicts = asking();
        let disk = place.disk();
        let (outcome, _) = beside(&disk, way, entries.into(), &conflicts, |_, notes| {
            until(&|| conflicts.count() == 2);
            until(&|| lock(&notes.phases).last() == Some(&Phase::NeedsDecision));
            decide(&conflicts, "one", Resolution::KeepBoth);
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(place.files("b"), before, "one is still open");
            assert!(lock(&notes.staged).is_empty() && lock(&notes.effects).is_empty());
            decide(&conflicts, "two", Resolution::Skip);
        });
        assert!(outcome.failures.is_empty());
        assert_eq!(place.text("b/free"), "new free");
        assert_eq!(place.text("b/one"), "old one");
        assert_eq!(place.text("b/one (2)"), "new one");
        assert_eq!(place.text("b/two"), "old two");
        assert_eq!(place.has("a/one"), way.mode == Mode::Copy);
        assert!(place.has("a/two"));
    }
}

#[test]
fn a_name_that_is_taken_later_stops_nobody() {
    let place = Place::new();
    place.put("a/f/x", "new x");
    place.put("a/f/y", "new y");
    place.put("a/z", "new z");
    place.put("b/f/x", "old x");
    let entries = vec![place.entry("a/f", "b/f"), place.entry("a/z", "b/z")];
    let conflicts = asking();
    let disk = place.disk();
    let (outcome, _) = beside(&disk, COPY, entries, &conflicts, |_, _| {
        until(&|| conflicts.count() == 1);
        decide(&conflicts, "f", Resolution::Merge);
        until(&|| conflicts.count() == 1 && place.has("b/f/y") && place.has("b/z"));
        decide(&conflicts, "x", Resolution::Replace);
    });
    assert!(outcome.failures.is_empty());
    assert_eq!(place.text("b/f/x"), "new x");
}

#[test]
fn every_open_conflict_promises_a_name_of_its_own() {
    let place = Place::new();
    for folder in ["p", "q", "r"] {
        place.put(&format!("{folder}/x.txt"), folder);
    }
    place.put("b/x.txt", "old");
    place.put("b/x (2).txt", "old, too");
    let entry = |folder| place.entry(&format!("{folder}/x.txt"), "b/x.txt");
    let conflicts = asking();
    let disk = place.disk();
    let entries = ["p", "q", "r"].map(entry).into();
    beside(&disk, COPY, entries, &conflicts, |_, _| {
        until(&|| conflicts.count() == 3);
        let open = conflicts.open(9);
        let names: Vec<_> = open.iter().map(|c| &*c.keep_both_name).collect();
        assert_eq!(names, ["x (3).txt", "x (4).txt", "x (5).txt"]);
        let decisions = [(0, Resolution::Skip), (1, Resolution::KeepBoth)];
        let decisions = decisions.map(|(index, resolution)| ConflictDecision {
            conflict: open[index].id,
            resolution,
        });
        conflicts
            .decide(&decisions, Some(Resolution::KeepBoth.into()))
            .unwrap();
    });
    assert!(!place.has("b/x (3).txt"));
    assert_eq!(place.text("b/x (4).txt"), "q");
    assert_eq!(place.text("b/x (5).txt"), "r");
}

#[test]
fn a_changed_file_is_another_conflict_and_a_deleted_one_is_none() {
    let place = Place::new();
    for name in ["changed", "free", "gone"] {
        place.put(&format!("a/{name}"), name);
        place.put(&format!("b/{name}"), "old");
    }
    let names = ["changed", "free", "gone"];
    let entries = names.map(|n| place.entry(&format!("a/{n}"), &format!("b/{n}")));
    let conflicts = asking();
    let disk = place.disk();
    let (outcome, _) = beside(&disk, COPY, entries.into(), &conflicts, |_, _| {
        until(&|| conflicts.count() == 3);
        let before = conflicts.open(1).remove(0);
        fs::remove_file(place.at("b/free")).unwrap();
        fs::remove_file(place.at("a/gone")).unwrap();
        place.put("a/changed", "changed and longer");
        place.put("b/changed (2)", "in the way");
        until(&|| {
            let open = conflicts.open(9);
            open.len() == 1 && open[0].id != before.id && open[0].keep_both_name == "changed (3)"
        });
        let now = conflicts.open(1).remove(0);
        assert_eq!(now.incoming.size, Some(18.0));
        // Somebody decided about what was there before.
        let old = ConflictDecision {
            conflict: before.id,
            resolution: Resolution::Replace,
        };
        conflicts.decide(&[old], None).unwrap();
        assert_eq!(conflicts.count(), 1);
        assert!(!place.has("b/free"), "still nothing is written");
        decide(&conflicts, "changed", Resolution::Replace);
    });
    assert_eq!(codes(&outcome), [ErrorCode::NotFound]);
    assert_eq!(place.text("b/free"), "free");
    assert_eq!(place.text("b/gone"), "old");
    assert_eq!(place.text("b/changed"), "changed and longer");
}

#[test]
fn space_is_looked_for_before_anything_is_written() {
    let place = Place::new();
    place.put("a/x", "12345");
    place.put("a/f/y", "1234567");
    place.put("b/x", "old");
    let disk = Frail::new(place.drives());
    disk.has(Some(10));
    let entries = vec![place.entry("a/x", "b/x"), place.entry("a/f", "b/f")];
    let conflicts = asking();
    let (outcome, _) = beside(&disk, MOVE, entries, &conflicts, |control, notes| {
        until(&|| conflicts.count() == 1);
        assert_eq!(control.paused(), None, "first the names");
        decide(&conflicts, "x", Resolution::KeepBoth);
        let missing = |control: &Control| match control.paused() {
            Some(PauseReason::DiskFull { missing_bytes, .. }) => missing_bytes,
            _ => 0.0,
        };
        until(&|| missing(control) == 2.0);
        assert!(lock(&notes.staged).is_empty() && lock(&notes.effects).is_empty());
        disk.has(Some(11));
        control.resume();
        until(&|| missing(control) == 1.0);
        disk.has(Some(12));
        control.resume();
    });
    assert!(outcome.failures.is_empty());
    assert_eq!(place.text("b/f/y"), "1234567");
    assert_eq!(place.files("a").len(), 0);
}

/// Each drive is told only what is missing on itself, before the first copy and later.
#[test]
fn space_is_needed_only_for_what_goes_to_the_same_drive() {
    for (claimed, free, missing) in [(None, 6, 2.0), (Some(1000), 0, 8.0)] {
        let place = Place::new();
        place.put("a/x", "12345");
        place.put("a/f/y", "1234567");
        place.put("a/z", "123");
        for folder in ["b", "c"] {
            fs::create_dir(place.at(folder)).unwrap();
        }
        let disk = Frail::new(place.drives());
        disk.has_in(&place.at("b"), free);
        if let Some(claimed) = claimed {
            disk.claims_at_first(claimed);
        }
        let entries = [("a/x", "b/x"), ("a/f", "c/f"), ("a/z", "b/z")];
        let entries = entries.map(|(source, target)| place.entry(source, target));
        let conflicts = asking();
        let way = Way { workers: 1, ..COPY };
        let (outcome, _) = beside(&disk, way, entries.into(), &conflicts, |control, _| {
            until(&|| control.is_paused());
            let Some(PauseReason::DiskFull { missing_bytes, .. }) = control.paused() else {
                panic!("{:?}", control.paused());
            };
            assert_eq!(missing_bytes, missing);
            disk.has(None);
            control.resume();
        });
        assert!(outcome.failures.is_empty());
        assert_eq!(place.text("c/f/y"), "1234567");
    }
}

#[test]
fn a_drive_that_fills_up_loses_nothing() {
    for way in [COPY, MOVE] {
        let place = Place::new();
        for number in 0..6 {
            place.put(&format!("a/f/{number}"), "12345");
        }
        fs::create_dir(place.at("b")).unwrap();
        let disk = Frail::new(place.drives());
        // Another application writes, too.
        disk.claims_at_first(1000);
        disk.has(Some(17));
        let entries = vec![place.entry("a/f", "b/f")];
        let conflicts = asking();
        let (outcome, _) = beside(&disk, way, entries, &conflicts, |control, _| {
            until(&|| control.is_paused());
            let Some(PauseReason::DiskFull { missing_bytes, .. }) = control.paused() else {
                panic!("{:?}", control.paused());
            };
            assert!(missing_bytes >= 3.0, "{missing_bytes}");
            disk.has(None);
            control.resume();
        });
        assert!(outcome.failures.is_empty());
        assert_eq!(place.files("b/f").len(), 6);
        no_temporary_files(&place);
    }
}

/// The connection to one side is lost after every number of copies.
#[test]
fn a_transfer_goes_on_when_the_connection_is_back() {
    for way in [COPY, MOVE] {
        for (side, copies) in [("a", 1), ("b", 0), ("b", 1), ("b", 3)] {
            let place = Place::new();
            for number in 0..5 {
                place.put(&format!("a/f/{number}"), &format!("file {number}"));
            }
            place.put("a/f/sub/x", "x");
            fs::create_dir(place.at("b")).unwrap();
            let wanted = place.files("a/f").len();
            let disk = Frail::new(place.drives());
            disk.lose_after(&place.at(side), copies);
            let entries = vec![place.entry("a/f", "b/f")];
            let way = Way { workers: 1, ..way };
            let conflicts = Conflicts::new(None);
            let (outcome, notes) = beside(&disk, way, entries, &conflicts, |control, _| {
                until(&|| control.is_paused());
                assert!(matches!(
                    control.paused(),
                    Some(PauseReason::ConnectionLost { .. })
                ));
                let there = place.files("a").len();
                assert!(there + place.files("b").len() >= wanted);
                disk.find();
                control.resume();
            });
            let errors: Vec<_> = outcome.failures.iter().map(|f| &f.error).collect();
            assert!(errors.is_empty(), "{side} {copies}, {errors:?}");
            assert_eq!(place.files("b/f").len(), wanted, "{side} {copies}");
            assert_eq!(place.has("a/f"), way.mode == Mode::Copy);
            check_stamps(&place, &notes);
            no_temporary_files(&place);
        }
    }
}

/// The connection to one side is lost at every step.
#[test]
fn a_connection_that_is_lost_at_any_step_fails_nothing() {
    for (way, side) in [(COPY, "a"), (COPY, "b"), (MOVE, "a"), (MOVE, "b")] {
        for step in 1.. {
            let place = Place::new();
            for file in ["a/f/x", "a/f/y", "a/f/sub/z", "a/f/empty/"] {
                match file.strip_suffix('/') {
                    Some(folder) => fs::create_dir_all(place.at(folder)).unwrap(),
                    None => place.put(file, file),
                }
            }
            fs::create_dir(place.at("b")).unwrap();
            let disk = Frail::new(place.drives());
            disk.inner().at_step(step, disk.losing(&place.at(side)));
            let entries = vec![place.entry("a/f", "b/f")];
            let way = Way { workers: 1, ..way };
            let (control, notes) = (Control::new(Arc::default()), Notes::default());
            let (conflicts, lost) = (Conflicts::new(None), || false);
            let outcome = std::thread::scope(|scope| {
                let run =
                    || way.run_with(&control, &disk, &conflicts, entries, vec![], &notes, &lost);
                let running = scope.spawn(run);
                while !running.is_finished() {
                    if control.is_paused() {
                        disk.find();
                        control.resume();
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                running.join().unwrap()
            });
            let what = format!("{:?}, {side}, {step}", way.mode);
            let errors: Vec<_> = outcome.failures.iter().map(|f| &f.error).collect();
            assert!(errors.is_empty(), "{what}, {errors:?}");
            assert_eq!(place.files("b/f").len(), 3, "{what}");
            assert!(place.has("b/f/empty"), "{what}");
            assert_eq!(place.has("a/f"), way.mode == Mode::Copy, "{what}");
            no_temporary_files(&place);
            if !disk.inner().happened() {
                assert!(step > 10);
                break;
            }
        }
    }
}

#[test]
fn a_transfer_that_waits_can_be_cancelled() {
    let place = Place::new();
    place.put("a/x", "x");
    place.put("a/y", "y");
    fs::create_dir(place.at("b")).unwrap();
    let disk = Frail::new(place.drives());
    disk.lose_after(&place.at("b"), 1);
    let entries = vec![place.entry("a/x", "b/x"), place.entry("a/y", "b/y")];
    let way = Way { workers: 1, ..MOVE };
    beside(&disk, way, entries, &Conflicts::new(None), |control, _| {
        until(&|| control.is_paused());
        control.cancel();
    });
    assert!(place.has("a/x") && place.has("a/y"));
}

fn replace_all(conflicts: &Conflicts, rest: Resolution) {
    conflicts.decide(&[], Some(rest.into())).unwrap();
}

/// A conflict that comes back is settled by a decision of its own and by nothing else.
#[test]
fn a_changed_file_is_asked_about_alone() {
    for side in ["a", "b"] {
        let place = Place::new();
        for name in ["one", "two"] {
            place.put(&format!("a/{name}"), &format!("new {name}"));
            place.put(&format!("b/{name}"), &format!("old {name}"));
        }
        let names = ["one", "two"];
        let entries = names.map(|n| place.entry(&format!("a/{n}"), &format!("b/{n}")));
        let conflicts = asking();
        let disk = place.disk();
        let (outcome, _) = beside(&disk, COPY, entries.into(), &conflicts, |_, _| {
            until(&|| conflicts.count() == 2);
            let before = conflicts.open(9);
            place.put(&format!("{side}/one"), "changed meanwhile");
            until(&|| conflicts.open(9).iter().any(|c| c.id > before[1].id));
            replace_all(&conflicts, Resolution::Replace);
            until(&|| place.text("b/two") == "old two" && conflicts.count() == 1);
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(conflicts.count(), 1, "{side}");
            replace_all(&conflicts, Resolution::Skip);
            assert_eq!(conflicts.count(), 1, "{side}");
            assert_ne!(place.text("b/one"), "new one");
            decide(&conflicts, "one", Resolution::Replace);
        });
        assert!(outcome.failures.is_empty());
        let wanted = if side == "a" {
            "changed meanwhile"
        } else {
            "new one"
        };
        assert_eq!(place.text("b/one"), wanted);
        assert_eq!(place.text("b/two"), "new two");
    }
}

/// The file is changed after the decision, at the last moment before it would be replaced.
#[test]
fn a_file_that_changes_after_the_decision_is_not_replaced_unseen() {
    let ways = [None, Some(Resolution::Replace), Some(Resolution::KeepNewer)];
    for (side, bin) in [("a", true), ("a", false), ("b", true), ("b", false)] {
        for rest in ways {
            let place = Place::new();
            place.put_old("a/x", "incoming", 5);
            place.put_old("b/x", "existing", 60);
            let changed = place.at(&format!("{side}/x"));
            let times = AtomicUsize::new(0);
            let disk = place.disk().after_copy(move |_, _| {
                if times.fetch_add(1, Ordering::Relaxed) == 0 {
                    fs::write(&changed, "work of today").unwrap();
                }
            });
            let disk = if bin { disk } else { disk.with_bin(None) };
            let entries = vec![place.entry("a/x", "b/x")];
            let conflicts = Conflicts::new(rest).agreed().asking_first();
            let (outcome, _) = beside(&disk, COPY, entries, &conflicts, |_, _| {
                let mut first = 0;
                if rest.is_none() {
                    until(&|| conflicts.count() == 1);
                    first = conflicts.open(1)[0].id;
                    decide(&conflicts, "x", Resolution::Replace);
                }
                until(&|| conflicts.open(1).iter().any(|c| c.id != first));
                let open = conflicts.open(1).remove(0);
                let (kept, seen) = match side {
                    "a" => ("existing", open.incoming),
                    _ => ("work of today", open.existing),
                };
                assert_eq!(seen.size, Some(13.0), "the new facts");
                assert_eq!(place.text("b/x"), kept);
                assert!(place.files("bin").is_empty());
                decide(&conflicts, "x", Resolution::Replace);
            });
            assert!(outcome.failures.is_empty());
            let wanted = if side == "a" {
                "work of today"
            } else {
                "incoming"
            };
            assert_eq!(place.text("b/x"), wanted, "{bin} {rest:?}");
            assert_eq!(place.files("bin").len(), usize::from(bin));
            no_temporary_files(&place);
        }
    }
}

#[test]
fn a_file_that_changes_on_its_way_to_another_drive_is_asked_about() {
    let place = Place::new();
    place.put_old("a/x", "before", 5);
    place.put("b/x", "existing");
    let times = AtomicUsize::new(0);
    let disk = place.drives().after_copy(move |original, _| {
        if times.fetch_add(1, Ordering::Relaxed) == 0 {
            fs::write(original, "the latest version").unwrap();
        }
    });
    let conflicts = Conflicts::new(Some(Resolution::Replace));
    let entries = vec![place.entry("a/x", "b/x")];
    let (outcome, notes) = beside(&disk, MOVE, entries, &conflicts, |_, _| {
        until(&|| conflicts.count() == 1);
        assert_eq!(place.text("b/x"), "existing");
        decide(&conflicts, "x", Resolution::Skip);
    });
    assert!(outcome.failures.is_empty() && notes.done().is_empty());
    assert_eq!(place.text("a/x"), "the latest version");
    assert_eq!(place.text("b/x"), "existing");
    assert!(place.files("bin").is_empty());
    no_temporary_files(&place);
}

#[test]
fn another_attempt_replaces_only_what_the_first_one_judged() {
    // The copy fails after its name was judged.
    let (mut failed, mut reached) = (0, true);
    for at in 1.. {
        if !std::mem::take(&mut reached) {
            break;
        }
        for changes in [false, true] {
            let place = Place::new();
            place.put_old("a/x", "incoming", 5);
            place.put_old("b/x", "existing", 60);
            let disk = place.failing(at, Fault::Error(ErrorKind::PermissionDenied));
            let conflicts = Conflicts::new(Some(Resolution::KeepNewer));
            let entries = vec![place.entry("a/x", "b/x")];
            let (outcome, _) = COPY.run_again(&disk, &conflicts, entries, vec![]);
            reached |= disk.reached();
            let Some(failure) = outcome.failures.into_iter().next() else {
                continue;
            };
            let judged = failure.entry.decision.is_some();
            failed += usize::from(judged);
            if changes {
                place.put_old("b/x", "changed", 30);
            }
            let again = conflicts.again();
            let entries = vec![failure.entry];
            let (outcome, _) = beside(&place.disk(), COPY, entries, &again, |_, _| {
                if changes && judged {
                    until(&|| again.count() == 1);
                    assert_eq!(place.text("b/x"), "changed", "step {at}");
                    decide(&again, "x", Resolution::Skip);
                }
            });
            assert!(outcome.failures.is_empty());
            let kept = changes && judged;
            assert_eq!(place.text("b/x"), if kept { "changed" } else { "incoming" });
        }
    }
    assert!(failed > 3, "{failed}");
}

#[test]
fn a_decision_about_one_file_does_not_hold_for_another_one() {
    let place = Place::new();
    place.put("a/x.txt", "incoming");
    place.put("b/x.txt", "existing");
    let entry = || {
        let facts = |path| place.disk().facts(&place.at(path)).unwrap();
        let mut entry = place.entry("a/x.txt", "b/x.txt");
        entry.decision = Some(Decision {
            about: Some(facts("b/x.txt")),
            incoming: Some(facts("a/x.txt")),
            ..Resolution::Replace.into()
        });
        entry
    };
    for changed in ["a/x.txt", "b/x.txt"] {
        let entries = vec![entry()];
        place.put(changed, "somebody else's");
        let before = place.text("b/x.txt");
        // Not even the decision for all others counts.
        let conflicts = Conflicts::new(Some(Resolution::Replace));
        beside(&place.disk(), COPY, entries, &conflicts, |_, _| {
            until(&|| conflicts.count() == 1);
            decide(&conflicts, "x.txt", Resolution::Skip);
        });
        assert_eq!(place.text("b/x.txt"), before);
    }
    let (outcome, _) = COPY.run(&place.disk(), vec![entry()]);
    assert!(outcome.failures.is_empty());
    assert_eq!(place.text("b/x.txt"), place.text("a/x.txt"));
}

#[test]
fn a_file_that_was_left_out_stays_when_the_other_one_disappears() {
    for all in [true, false] {
        let place = Place::new();
        for name in ["one", "two"] {
            place.put(&format!("a/{name}"), "new");
            place.put(&format!("b/{name}"), "old");
        }
        let names = ["one", "two"];
        let entries = names.map(|n| place.entry(&format!("a/{n}"), &format!("b/{n}")));
        let conflicts = asking();
        let disk = place.disk();
        let (outcome, _) = beside(&disk, MOVE, entries.into(), &conflicts, |_, _| {
            until(&|| conflicts.count() == 2);
            fs::remove_file(place.at("b/one")).unwrap();
            // Before anybody has noticed.
            if all {
                replace_all(&conflicts, Resolution::Skip);
            } else {
                decide(&conflicts, "one", Resolution::Skip);
                decide(&conflicts, "two", Resolution::Skip);
            }
        });
        assert!(outcome.failures.is_empty());
        assert!(place.has("a/one") && place.has("a/two") && !place.has("b/one"));
    }
}

#[test]
fn uniting_decides_nothing_about_files() {
    let place = Place::new();
    for path in ["a/f/x", "a/y", "b/f/x", "b/y"] {
        place.put(path, path);
    }
    let entries = vec![place.entry("a/f", "b/f"), place.entry("a/y", "b/y")];
    let conflicts = asking();
    let disk = place.disk();
    let (outcome, _) = beside(&disk, COPY, entries, &conflicts, |_, _| {
        until(&|| conflicts.count() == 2);
        replace_all(&conflicts, Resolution::Merge);
        until(&|| conflicts.count() == 1);
        decide(&conflicts, "y", Resolution::Skip);
        until(&|| {
            conflicts
                .open(1)
                .iter()
                .any(|c| c.existing.path.ends_with('x'))
        });
        decide(&conflicts, "x", Resolution::Replace);
    });
    assert!(outcome.failures.is_empty());
    assert_eq!(
        (&*place.text("b/f/x"), &*place.text("b/y")),
        ("a/f/x", "b/y")
    );
}

#[test]
fn numbers_of_conflicts_are_never_used_again() {
    let place = Place::new();
    place.put("a/x", "new");
    place.put("b/x", "old");
    let conflicts = asking();
    let disk = place.disk();
    let entries = || vec![place.entry("a/x", "b/x")];
    let mut first = 0;
    beside(&disk, COPY, entries(), &conflicts, |_, _| {
        until(&|| conflicts.count() == 1);
        first = conflicts.open(1)[0].id;
        decide(&conflicts, "x", Resolution::Skip);
    });
    let again = conflicts.again();
    beside(&disk, COPY, entries(), &again, |_, _| {
        until(&|| again.count() == 1);
        assert!(again.open(1)[0].id > first);
        decide(&again, "x", Resolution::Skip);
    });
}

/// Folders and files of two sizes that already exist.
fn existing() -> (Place, Vec<Entry>) {
    let place = Place::new();
    for (path, text) in [
        ("a/big", "new big"),
        ("a/folder/x", "new x"),
        ("a/small", "new small"),
        ("b/big", "old big"),
        ("b/folder/x", "old"),
        ("b/small", "old"),
    ] {
        place.put(path, text);
    }
    let names = ["big", "folder", "small"];
    let entry = |name| place.entry(&format!("a/{name}"), &format!("b/{name}"));
    let entries = names.map(entry).into();
    (place, entries)
}

#[test]
fn a_conflict_says_whether_the_replaced_item_is_kept() {
    for (limit, expected) in [
        (Some(u64::MAX), [true, true, true]),
        (Some(3), [false, true, true]),
        // A folder with everything inside.
        (Some(2), [false, false, false]),
        (None, [false, false, false]),
    ] {
        let (place, entries) = existing();
        let disk = match limit {
            Some(limit) => place.disk().with_small_bin(limit),
            None => place.disk().with_bin(None),
        };
        let conflicts = asking();
        let (outcome, _) = beside(&disk, COPY, entries, &conflicts, |_, _| {
            until(&|| conflicts.count() == 3);
            let mut open = conflicts.open(9);
            open.sort_by(|a, b| a.existing.path.cmp(&b.existing.path));
            let kept: Vec<bool> = open.iter().map(|c| c.replaced_is_kept).collect();
            assert_eq!(kept, expected);
            replace_all(&conflicts, Resolution::Skip);
        });
        assert!(outcome.failures.is_empty());
    }
}

/// How somebody decides that files are replaced.
#[derive(Debug, Clone, Copy)]
enum Decided {
    Alone,
    ForTheRest,
    /// Also where nothing can be kept.
    ForTheRestForGood,
    InAdvance,
}

fn replaces(place: &Place, disk: &dyn Disk, way: Way, decided: Decided) -> Outcome {
    let conflicts = match decided {
        Decided::InAdvance => Conflicts::new(Some(Resolution::Replace)),
        _ => asking(),
    };
    let entries = vec![place.entry("a/x", "b/x")];
    let decide = |_: &Control, _: &Notes| {
        if matches!(decided, Decided::InAdvance) {
            return;
        }
        until(&|| conflicts.count() == 1);
        match decided {
            Decided::Alone => decide(&conflicts, "x", Resolution::Replace),
            Decided::ForTheRest => replace_all(&conflicts, Resolution::Replace),
            _ => for_good(&conflicts, Resolution::Replace),
        }
    };
    let (mut outcome, _) = beside(disk, way, entries, &conflicts, decide);
    // Another attempt knows what was promised.
    for _ in 0..2 {
        let left = outcome.failures.into_iter().map(|failure| failure.entry);
        outcome = way
            .run_again(disk, &conflicts.again(), left.collect(), vec![])
            .0;
    }
    outcome
}

const DECIDED: [Decided; 4] = [
    Decided::Alone,
    Decided::ForTheRest,
    Decided::ForTheRestForGood,
    Decided::InAdvance,
];

#[test]
fn a_file_that_should_be_kept_is_not_replaced_when_the_bin_refuses_it() {
    for way in [COPY, MOVE] {
        for decided in DECIDED {
            for drives in [false, true] {
                let place = Place::new();
                place.put("a/x", "new");
                place.put("b/x", "old");
                let disk = if drives { place.drives() } else { place.disk() };
                disk.refuse_to_recycle(&place.at("b/x"));
                let outcome = replaces(&place, &disk, way, decided);
                let what = format!("{decided:?} {drives}");
                assert_eq!(codes(&outcome), [ErrorCode::NoRecycleBin], "{what}");
                assert_eq!(place.text("a/x"), "new", "{what}");
                assert_eq!(place.text("b/x"), "old", "{what}");
                no_temporary_files(&place);
            }
        }
    }
}

#[test]
fn what_the_user_was_told_holds_when_the_bin_gets_smaller() {
    for alone in [true, false] {
        let place = Place::new();
        place.put("a/x", "new");
        place.put("b/x", "old");
        let conflicts = asking();
        let disk = place.disk();
        let entries = vec![place.entry("a/x", "b/x")];
        let (outcome, _) = beside(&disk, COPY, entries, &conflicts, |_, _| {
            until(&|| conflicts.count() == 1);
            assert!(conflicts.open(1)[0].replaced_is_kept);
            disk.shrink_bin(2);
            if alone {
                decide(&conflicts, "x", Resolution::Replace);
            } else {
                replace_all(&conflicts, Resolution::Replace);
            }
        });
        assert_eq!(codes(&outcome), [ErrorCode::NoRecycleBin], "{alone}");
        assert_eq!(place.text("b/x"), "old");
        no_temporary_files(&place);
        // Nor does another attempt forget it.
        let left = outcome.failures.into_iter().map(|failure| failure.entry);
        let again = conflicts.again();
        let (outcome, _) = COPY.run_again(&disk, &again, left.collect(), vec![]);
        assert_eq!(codes(&outcome), [ErrorCode::NoRecycleBin], "{alone}");
        assert_eq!(place.text("b/x"), "old");
    }
}

#[test]
fn a_file_that_no_bin_can_take_is_replaced_for_good() {
    for way in [COPY, MOVE] {
        for decided in [Decided::Alone, Decided::ForTheRestForGood] {
            for limit in [None, Some(2)] {
                let place = Place::new();
                place.put("a/x", "new");
                place.put("b/x", "old");
                let disk = match limit {
                    Some(limit) => place.disk().with_small_bin(limit),
                    None => place.disk().with_bin(None),
                };
                let outcome = replaces(&place, &disk, way, decided);
                assert_eq!(codes(&outcome), [], "{decided:?} {limit:?}");
                assert_eq!(place.text("b/x"), "new");
                assert_eq!(place.has("a/x"), way.mode == Mode::Copy);
                assert!(place.files("bin").is_empty());
                no_temporary_files(&place);
            }
        }
    }
}

pub(super) fn for_good(conflicts: &Conflicts, resolution: Resolution) {
    let for_good = true;
    let rest = Rest {
        resolution,
        for_good,
    };
    conflicts.decide(&[], Some(rest)).unwrap();
}

/// Only two of the three files fit into the bin.
#[test]
fn a_file_that_would_be_lost_is_asked_about_unless_the_user_agreed() {
    for (rest, in_advance) in [
        (Resolution::Replace, false),
        (Resolution::Replace, true),
        (Resolution::KeepNewer, false),
        (Resolution::KeepNewer, true),
    ] {
        for agreed in [false, true] {
            let place = Place::new();
            let names = ["big", "one", "two"];
            for (name, text) in names.iter().zip(["existing", "old", "old"]) {
                place.put_old(&format!("a/{name}"), "new", 5);
                place.put_old(&format!("b/{name}"), text, 60);
            }
            let disk = place.disk().with_small_bin(4);
            let entry = |name: &&str| place.entry(&format!("a/{name}"), &format!("b/{name}"));
            let entries = names.iter().map(entry).collect();
            let conflicts = Conflicts::new(in_advance.then_some(rest)).asking_first();
            let (mut outcome, _) = beside(&disk, COPY, entries, &conflicts, |_, _| {
                if !in_advance {
                    until(&|| conflicts.count() == 3);
                    replace_all(&conflicts, rest);
                }
                until(&|| conflicts.count() == 1);
                std::thread::sleep(Duration::from_millis(20));
                let open = conflicts.open(9);
                assert_eq!(open.len(), 1, "{rest:?}");
                assert!(open[0].existing.path.ends_with("big") && !open[0].replaced_is_kept);
                assert_eq!(place.text("b/big"), "existing");
                if agreed {
                    for_good(&conflicts, rest);
                } else {
                    replace_all(&conflicts, rest);
                    assert_eq!(conflicts.count(), 1, "asked about still");
                    decide(&conflicts, "big", Resolution::Skip);
                }
            });
            assert!(outcome.failures.is_empty());
            let wanted = if agreed { "new" } else { "existing" };
            assert_eq!(place.text("b/big"), wanted, "{rest:?} {in_advance}");
            assert_eq!(
                (place.text("b/one"), place.files("bin").len()),
                ("new".into(), 2)
            );
            // Another attempt remembers what the user agreed to.
            place.put_old("a/later", "new", 5);
            place.put_old("b/later", "existing", 60);
            let entries = vec![place.entry("a/later", "b/later")];
            let again = conflicts.again();
            (outcome, _) = beside(&disk, COPY, entries, &again, |_, _| {
                if !agreed {
                    until(&|| again.count() == 1);
                    decide(&again, "later", Resolution::Skip);
                }
            });
            assert!(outcome.failures.is_empty());
            assert_eq!(place.text("b/later") == "new", agreed);
        }
    }
}

/// Neither an older file nor one that gets another name makes anybody lose something.
#[test]
fn nobody_is_asked_about_a_loss_that_does_not_happen() {
    for rest in [
        Resolution::KeepNewer,
        Resolution::KeepBoth,
        Resolution::Skip,
    ] {
        let place = Place::new();
        place.put_old("a/x", "older", 60);
        place.put_old("b/x", "newer", 5);
        let entries = vec![place.entry("a/x", "b/x")];
        let conflicts = Conflicts::new(Some(rest)).asking_first();
        let disk = place.disk().with_bin(None);
        let (outcome, _) = beside(&disk, COPY, entries, &conflicts, |_, _| {});
        assert!(outcome.failures.is_empty());
        assert_eq!(place.text("b/x"), "newer", "{rest:?}");
    }
}

#[test]
fn a_name_that_was_free_for_a_moment_is_asked_about_alone() {
    for rest in [Resolution::Replace, Resolution::KeepBoth] {
        let place = Place::new();
        for name in ["one", "two"] {
            place.put(&format!("a/{name}"), &format!("new {name}"));
            place.put(&format!("b/{name}"), &format!("old {name}"));
        }
        let names = ["one", "two"];
        let entries = names.map(|n| place.entry(&format!("a/{n}"), &format!("b/{n}")));
        let conflicts = asking();
        let disk = place.disk();
        let (outcome, _) = beside(&disk, COPY, entries.into(), &conflicts, |_, _| {
            until(&|| conflicts.count() == 2);
            let last = conflicts.open(9).iter().map(|c| c.id).max().unwrap();
            fs::remove_file(place.at("b/one")).unwrap();
            until(&|| conflicts.count() == 1);
            place.put("b/one", "somebody else's");
            replace_all(&conflicts, rest);
            until(&|| conflicts.count() == 1);
            let open = conflicts.open(9);
            assert!(open[0].id > last && open[0].existing.path.ends_with("one"));
            assert_eq!(place.text("b/one"), "somebody else's");
            decide(&conflicts, "one", Resolution::Replace);
        });
        assert!(outcome.failures.is_empty());
        assert_eq!(place.text("b/one"), "new one");
    }
}
