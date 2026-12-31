//! What needs a recycle bin, attributes of the test disk, or a fault at a certain step.

use super::*;

const READ_ONLY: u32 = 1;

#[test]
fn recycling_records_every_place_and_reports_what_stays() {
    let place = Place::new();
    let items: Vec<PathBuf> = (0..150)
        .map(|n| place.put(&format!("a/{n}"), "x"))
        .chain([place.at("a/gone")])
        .collect();
    let mut work = Recycle::new(items);
    let (errors, _) = place.run(&mut work);
    assert_eq!(codes(&errors), [ErrorCode::NotFound]);
    let effects = place.effects();
    assert_eq!(effects.len(), 150);
    for effect in effects {
        assert!(matches!(effect, Effect::Recycled { bin, .. } if bin.exists()));
    }
    // Inside another item, and twice.
    let items = ["a", "a/x", "a", "b"].map(|item| place.at(item));
    assert_eq!(outermost(items.into()), [place.at("a"), place.at("b")]);

    let file = place.put("file", "x");
    let disk = place.disk().with_bin(None);
    let mut work = Recycle::new(vec![file]);
    let (result, _) = place.run_on(&disk, &mut work, &Conflicts::new(None));
    assert_eq!(codes(&result.unwrap()), [ErrorCode::NoRecycleBin]);
    assert!(place.has("file"));
}

/// Windows would delete the oldest items for good later, and those can be of the same operation.
#[test]
fn what_one_operation_recycles_has_to_fit_together() {
    let place = Place::new();
    place.put("a", "1234");
    place.put("folder/inside", "123");
    place.put("folder/deeper/inside", "4");
    place.put("too/much", "123");
    place.put("exactly", "12");
    place.put("empty", "");
    place.put("one more", "1");
    let names = ["a", "folder", "too", "exactly", "empty", "one more"];
    let mut work = Recycle::new(names.map(|name| place.at(name)).into());
    let disk = place.disk().with_bin(Some(place.at("bin")));
    let disk = disk.with_purging_bin(10);
    let (result, _) = place.run_on(&disk, &mut work, &Conflicts::new(None));
    let errors = result.unwrap();
    assert_eq!(codes(&errors), [ErrorCode::NoRecycleBin; 2]);
    let paths = ["too", "one more"].map(|name| Some(shown(&place.at(name))));
    assert_eq!([&errors[0].path, &errors[1].path], [&paths[0], &paths[1]]);
    assert_eq!(place.text("too/much"), "123");
    assert_eq!(place.text("one more"), "1");
    // Nothing of what went to the bin was removed from there.
    let kept = place.tree("bin");
    assert!(
        kept.iter()
            .any(|path| path.ends_with("folder/deeper/inside"))
    );
    let effects = place.effects();
    assert_eq!(effects.len(), 4);
    for effect in effects {
        assert!(matches!(effect, Effect::Recycled { bin, .. } if bin.exists()));
    }
}

#[test]
fn each_drive_has_room_of_its_own_in_its_bin() {
    let place = Place::new();
    let names = ["c/1", "d/1", "c/2", "d/2"];
    let items = names.map(|name| place.put(name, "123"));
    let disk = place.disk().with_drives(&place.at(""));
    let disk = disk.with_bin(Some(place.at("bin"))).with_small_bin(5);
    let mut work = Recycle::new(items.into());
    let (result, _) = place.run_on(&disk, &mut work, &Conflicts::new(None));
    assert_eq!(codes(&result.unwrap()), [ErrorCode::NoRecycleBin; 2]);
    assert!(!place.has("c/1") && !place.has("d/1"));
    assert!(place.has("c/2") && place.has("d/2"));
}

/// The items that come back leave the bin before those that they replace go there.
#[test]
fn restoring_makes_room_before_it_replaces() {
    let texts = ["restored 1", "restored 2"];
    let prepare = || {
        let place = Place::new();
        for (number, text) in texts.iter().enumerate() {
            place.put(&format!("bin/{number}-f%{number}"), text);
            place.put(&format!("f/{number}"), "present");
        }
        place
    };
    let restore = |place: &Place, disk: &dyn Disk| {
        let places = ["bin/0-f%0", "bin/1-f%1"].map(|path| place.at(path));
        let mut work = Restore::of(places.into(), original);
        let conflicts = Conflicts::new(Some(Resolution::Replace));
        place.run_on(disk, &mut work, &conflicts).0
    };
    // For both that are replaced, but not for one of them with one that is restored.
    let limit = 14;
    let place = prepare();
    let small = |place: &Place| {
        let disk = place.disk().with_bin(Some(place.at("bin")));
        disk.with_purging_bin(limit)
    };
    assert_eq!(restore(&place, &small(&place)), Ok(vec![]));
    let all = |place: &Place| {
        let files = place
            .tree("bin")
            .into_iter()
            .map(|path| format!("bin/{path}"));
        let files = files.chain(["f/0", "f/1"].map(String::from));
        let mut texts: Vec<_> = files.map(|path| place.text(&path)).collect();
        texts.sort();
        texts
    };
    let wanted = ["present", "present", "restored 1", "restored 2"];
    assert_eq!(all(&place), wanted);
    assert_eq!([place.text("f/0"), place.text("f/1")], texts);

    // One is refused, so its counterpart stays in the bin, under its old name.
    let place = prepare();
    let disk = small(&place);
    disk.refuse_to_recycle(&place.at("f/1"));
    let result = restore(&place, &disk);
    assert_eq!(codes(&result.unwrap()), [ErrorCode::NoRecycleBin]);
    assert_eq!(place.text("f/1"), "present");
    assert_eq!(place.text("bin/1-f%1"), "restored 2");
    assert_eq!(all(&place), wanted);
}

/// All of them leave the bin before the first one that they replace goes there.
#[test]
fn what_is_not_restored_in_the_end_goes_back_to_the_bin() {
    enum Ending {
        Cancelled(usize),
        Failed(usize),
        Skipped,
    }
    /// Whether the end was not reached before.
    fn restore(ending: &Ending) -> bool {
        let place = Place::new();
        for number in 0..3 {
            place.put(
                &format!("bin/{number}-f%{number}"),
                &format!("back {number}"),
            );
            place.put(&format!("f/{number}"), &format!("now {number}"));
        }
        let (at, fault) = match ending {
            Ending::Failed(at) => (*at, Fault::Error(ErrorKind::PermissionDenied)),
            _ => (0, Fault::Call),
        };
        #[cfg(windows)]
        let real = crate::disk::windows::WindowsDisk;
        #[cfg(not(windows))]
        let real = Real::new(None);
        let disk = Faulty::new(real, at, fault).quick();
        let disk = disk.with_bin(Some(place.at("bin"))).with_purging_bin(100);
        let control = Arc::new(Control::new(Arc::default()));
        if let Ending::Cancelled(at) = ending {
            let cancel = control.clone();
            disk.at_step(*at, move || cancel.cancel());
        }
        let conflicts = match ending {
            Ending::Skipped => Conflicts::new(None).asking_first(),
            _ => Conflicts::new(Some(Resolution::Replace)),
        };
        let running = place.journal().begin(&summary(), Step::Do).unwrap();
        let contents = Contents::default();
        let room = Room::new(&disk, &running, &control, &contents);
        std::thread::scope(|scope| {
            if matches!(ending, Ending::Skipped) {
                scope.spawn(|| {
                    while conflicts.count() < 3 {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    for conflict in conflicts.open(9) {
                        let last = conflict.existing.path.ends_with('2');
                        let resolution = if last {
                            Resolution::Replace
                        } else {
                            Resolution::Skip
                        };
                        let conflict = conflict.id;
                        let decision = ConflictDecision {
                            conflict,
                            resolution,
                        };
                        conflicts.decide(&[decision], None).unwrap();
                    }
                });
            }
            let places = (0..3).map(|number| place.at(&format!("bin/{number}-f%{number}")));
            let _ = Restore::of(places.collect(), original).run(&Tools {
                disk: &room,
                control: &control,
                recorder: &running,
                watch: &Notes::default(),
                conflicts: &conflicts,
            });
        });
        room.close();
        if running.finish(End::Done, 0).is_err() {
            assert_eq!(place.journal().recover().unwrap().waiting, 0);
        }
        let bin = place.tree("bin");
        for number in 0..3 {
            let (old, back) = (format!("{number}-f%{number}"), format!("back {number}"));
            let restored = place.text(&format!("f/{number}")) == back;
            // Under its own name, where Windows and the interface find it.
            assert_eq!(bin.contains(&old), !restored, "{number}: {bin:?}");
            assert!(restored || place.text(&format!("bin/{old}")) == back);
        }
        assert!(!bin.iter().any(|name| name.contains("~gf-")), "{bin:?}");
        match ending {
            Ending::Skipped => {
                assert_eq!(place.text("f/0"), "now 0");
                assert_eq!(place.text("f/2"), "back 2");
                true
            }
            Ending::Cancelled(_) => disk.happened(),
            Ending::Failed(_) => disk.reached(),
        }
    }
    assert!(restore(&Ending::Skipped));
    for ending in [Ending::Cancelled as fn(usize) -> Ending, Ending::Failed] {
        let steps = (1..).take_while(|step| restore(&ending(*step))).count();
        assert!(steps > 8, "{steps}");
    }
}

#[test]
fn restoring_creates_missing_folders_and_asks_about_taken_names() {
    let place = Place::new();
    place.put("bin/0-gone%deep%x.txt", "x");
    place.put("bin/1-folder%inner.txt", "inner");
    place.put("bin/2-folder/outer.txt", "outer");
    place.put("bin/3-taken.txt", "restored");
    place.put("taken.txt", "present");
    let places = fs::read_dir(place.at("bin")).unwrap();
    let places: Vec<PathBuf> = places.map(|entry| entry.unwrap().path()).collect();
    let mut work = Restore::of(places, original);
    let conflicts = Conflicts::new(None);
    let ((result, notes), asked) = std::thread::scope(|scope| {
        let answer = scope.spawn(|| {
            loop {
                if let [conflict] = &*conflicts.open(10) {
                    let decision = ConflictDecision {
                        conflict: conflict.id,
                        resolution: Resolution::KeepBoth,
                    };
                    conflicts.decide(&[decision], None).unwrap();
                    return conflict.incoming.path.clone();
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        let done = place.run_on(&place.disk(), &mut work, &conflicts);
        (done, answer.join().unwrap())
    });
    assert_eq!(result.unwrap(), []);
    assert_eq!(asked, shown(&place.at("taken.txt")));
    assert_eq!(place.text("gone/deep/x.txt"), "x");
    assert_eq!(place.text("folder/outer.txt"), "outer");
    assert_eq!(place.text("folder/inner.txt"), "inner");
    assert_eq!(place.text("taken (2).txt"), "restored");
    assert!(place.tree("bin").is_empty());
    let shown = lock(&notes.current);
    assert!(shown.iter().all(|path| !path.starts_with(place.at("bin"))));
    // The new folders go with what is in them when this is undone.
    let created = |path: &str| {
        let path = place.at(path);
        let is = |effect: &Effect| matches!(effect, Effect::Created { path: p, .. } if *p == path);
        place.effects().iter().any(is)
    };
    assert!(created("gone") && created("gone/deep") && !created("bin"));
}

#[test]
fn attributes_change_where_they_differ_and_are_recorded() {
    let place = Place::new();
    for n in 0..(GROUP + 10) {
        place.put(&format!("a/{}/{n}", n % 7), "x");
    }
    let read_only = |path: &str| is_read_only(&place.at(path));
    let set = |on| SetAttributes::new(vec![place.at("a")], Some(on), None, true);
    assert_eq!(place.run(&mut set(true)).0, []);
    assert_eq!(place.effects().len(), GROUP + 10);
    assert!(read_only("a/3/3") && !read_only("a/3"));
    place.put("a/new", "x");
    assert_eq!(place.run(&mut set(true)).0, []);
    assert!(matches!(
        place.effects()[..],
        [Effect::Attributes {
            before,
            after,
            ..
        }] if after == before | READ_ONLY && after != before
    ));
    assert_eq!(place.run(&mut set(false)).0, []);
    assert!(!read_only("a/3/3") && !read_only("a/new"));
}
