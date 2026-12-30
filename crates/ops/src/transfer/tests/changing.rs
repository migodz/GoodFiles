//! Sources that change while they move, and targets that are looked at meanwhile.

use super::*;

/// The user saves a file again at any moment while it goes to another drive, also when that is
/// tried a second time. What was saved is never deleted.
#[test]
fn a_source_that_changes_at_any_moment_is_not_deleted_unless_it_was_copied() {
    // The first attempt succeeds, or cannot delete the source, and leaves the copy where the
    // file that it replaced is lost.
    for (first_fails, bin) in [(false, true), (true, true), (true, false)] {
        let mut changed = 0;
        for step in 1.. {
            let place = Place::new();
            place.put_old("a/x", "before", 5);
            place.put_old("b/x", "existing", 60);
            let conflicts = Conflicts::new(Some(Resolution::Replace)).agreed();
            let mut entries = vec![place.entry("a/x", "b/x")];
            let bins = |disk: Faulty<Real>| {
                let bin = bin.then(|| place.at("bin"));
                disk.with_bin(bin)
            };
            if first_fails {
                let disk = bins(place.drives().keeping(place.at("a")));
                let (outcome, _) = MOVE.run_again(&disk, &conflicts, entries, vec![]);
                assert_eq!(codes(&outcome), [ErrorCode::AccessDenied]);
                assert_eq!(place.text("a/x"), "before");
                assert_eq!(place.text("b/x") == "existing", bin);
                let failures = outcome.failures.into_iter();
                entries = failures.map(|failure| failure.entry).collect();
            }
            let disk = bins(place.drives());
            let source = place.at("a/x");
            let there = Arc::new(AtomicI64::new(0));
            let seen = there.clone();
            disk.at_step(step, move || {
                if source.exists() {
                    fs::write(source, "saved by the user").unwrap();
                    seen.store(1, Ordering::Relaxed);
                }
            });
            let again = conflicts.again();
            let outcome = std::thread::scope(|scope| {
                // Without checking the progress, because the size is another one than at first.
                let run = || {
                    let control = Control::new(Arc::default());
                    let (notes, lost) = (Notes::default(), || false);
                    MOVE.run_with(&control, &disk, &again, entries, vec![], &notes, &lost)
                };
                let running = scope.spawn(run);
                while !running.is_finished() {
                    // Somebody who decides about what was saved meanwhile.
                    for conflict in again.open(9) {
                        let replace = ConflictDecision {
                            conflict: conflict.id,
                            resolution: Resolution::Replace,
                        };
                        let _ = again.decide(&[replace], None);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                running.join().unwrap()
            });
            if !disk.happened() {
                assert_eq!(codes(&outcome), []);
                break;
            }
            no_temporary_files(&place);
            if there.load(Ordering::Relaxed) == 0 {
                continue;
            }
            changed += 1;
            let what = format!(
                "{first_fails}, bin {bin}, step {step}, {:?} {:#?}",
                codes(&outcome),
                place.files("")
            );
            // Beside its former version where the first attempt had left that.
            let mut files = place.files("a").into_iter().chain(place.files("b"));
            assert!(files.any(|(_, text)| text == "saved by the user"), "{what}");
            // It is only gone when all of it arrived.
            assert_eq!(place.has("a/x"), !outcome.failures.is_empty(), "{what}");
            assert!(place.has("b/x"), "{what}");
        }
        assert!(changed > 5, "{changed}");
    }
}

/// Whoever looks at the target at any moment finds the old file or the whole new one, or nothing
/// while the old one is in the recycle bin and the new one is ready.
#[test]
fn an_existing_file_stays_until_the_new_one_is_complete() {
    for way in [COPY, MOVE] {
        for drives in [false, true] {
            for bin in [true, false] {
                let mut places = [0, 0];
                for step in 1.. {
                    let place = Arc::new(Place::new());
                    place.put("a/x", "all of the new file");
                    place.put("b/x", "the old file");
                    let disk = place.failing(step, Fault::Call);
                    let disk = if drives {
                        disk.with_drives(&place.0)
                    } else {
                        disk
                    };
                    let there = place.clone();
                    let found = Arc::new(Mutex::new(None));
                    let seen = found.clone();
                    let disk = disk
                        .with_bin(bin.then(|| place.at("bin")))
                        .calling(move || {
                            let new = there.text_or_none("b/x");
                            let kept = there.files("bin").into_iter().map(|(_, text)| text);
                            let ready = there.files("").into_iter().filter(|(path, text)| {
                                text == "all of the new file" && !path.starts_with("bin")
                            });
                            *lock(&seen) = Some((new, kept.collect::<Vec<_>>(), ready.count()));
                        });
                    let conflicts = Conflicts::new(Some(Resolution::Replace)).agreed();
                    let entries = vec![place.entry("a/x", "b/x")];
                    let (outcome, _) = way.run_again(&disk, &conflicts, entries, vec![]);
                    assert_eq!(codes(&outcome), []);
                    let Some((now, kept, ready)) = lock(&found).take() else {
                        break;
                    };
                    let what = format!("{:?}, {drives}, {bin}, step {step}", way.mode);
                    match now.as_deref() {
                        Some("the old file") => places[0] += 1,
                        Some("all of the new file") => places[1] += 1,
                        None => {
                            assert!(bin, "{what}");
                            assert_eq!(kept, ["the old file"], "{what}");
                            assert!(ready > 0, "{what}");
                        }
                        Some(other) => panic!("{what}: {other}"),
                    }
                    if !bin {
                        assert!(kept.is_empty(), "{what}");
                    }
                }
                assert!(places[0] > 3, "{places:?}");
            }
        }
    }
}

/// "Keep the newer one" says nothing about two folders.
#[test]
fn folders_are_not_compared_by_their_dates() {
    let place = Place::new();
    for path in ["a/f/x", "b/f/x", "a/one", "b/one/x", "a/two/x", "b/two"] {
        place.put(path, path);
    }
    let names = ["f", "one", "two"];
    let entries = names.map(|name| Entry {
        source: place.at("a").join(name),
        target: place.at("b").join(name),
        decision: None,
    });
    let conflicts = Conflicts::new(None).asking_first();
    let disk = place.disk();
    std::thread::scope(|scope| {
        let run = || COPY.run_again(&disk, &conflicts, entries.into(), vec![]);
        let running = scope.spawn(run);
        let start = Instant::now();
        while conflicts.count() < 3 {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(2));
        }
        for conflict in conflicts.open(9) {
            let newer = ConflictDecision {
                conflict: conflict.id,
                resolution: Resolution::KeepNewer,
            };
            let result = conflicts.decide(&[newer], None);
            assert_eq!(result.unwrap_err().code, ErrorCode::InvalidRequest);
        }
        assert_eq!(conflicts.count(), 3, "all are still open");
        conflicts
            .decide(&[], Some(Resolution::Skip.into()))
            .unwrap();
        for conflict in conflicts.open(9) {
            let skip = ConflictDecision {
                conflict: conflict.id,
                resolution: Resolution::Skip,
            };
            conflicts.decide(&[skip], None).unwrap();
        }
        running.join().unwrap();
    });
    assert_eq!(place.text("b/f/x"), "b/f/x");
}
