//! Sources whose names are the same, and decisions that hold for one item only.

use super::*;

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
    let failing = |at| place.failing(at, Fault::Error(ErrorKind::PermissionDenied));
    let way = COPY.rest(Resolution::KeepNewer);
    let mut failed = vec![];
    for at in 1.. {
        let disk = failing(at);
        let conflicts = Conflicts::new(way.rest);
        let (outcome, _) = way.run_again(&disk, &conflicts, entries.clone(), vec![]);
        if !disk.reached() {
            break;
        }
        for failure in outcome.failures {
            failed.push(at);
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
    assert!(failed.len() > 3, "{failed:?}");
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
