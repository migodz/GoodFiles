//! What an operation waits for: decisions before anything is written, and a connection.

use super::*;
use crate::disk::frail::Frail;
use gf_contracts::Secret;
use gf_contracts::ops::PauseReason;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

fn until(what: &dyn Fn() -> bool) {
    let start = Instant::now();
    while !what() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "nothing happened"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Runs an operation that asks first, and what somebody does meanwhile.
fn beside(
    place: &Place,
    disk: &dyn Disk,
    work: &mut dyn Work,
    meanwhile: impl FnOnce(&Control, &Conflicts),
) -> Result<Vec<ErrorInfo>> {
    let control = Control::new(Arc::default());
    let conflicts = Conflicts::new(None).asking_first();
    let running = place.journal().begin(&summary(), Step::Do).unwrap();
    let result = std::thread::scope(|scope| {
        let working = scope.spawn(|| {
            work.run(&Tools {
                disk,
                control: &control,
                recorder: &running,
                watch: &Notes::default(),
                conflicts: &conflicts,
            })
        });
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            meanwhile(&control, &conflicts);
        }));
        if let Err(panic) = done {
            control.cancel();
            std::panic::resume_unwind(panic);
        }
        working.join().unwrap()
    });
    running.finish(End::Done, 0).unwrap();
    result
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
fn nothing_is_restored_before_names_are_decided() {
    let place = Place::new();
    place.put("bin/0-gone%deep%x", "x");
    place.put("bin/1-taken", "restored");
    place.put("taken", "present");
    let before = place.tree("");
    let places = ["0-gone%deep%x", "1-taken"].map(|name| place.at(&format!("bin/{name}")));
    let mut work = Restore::of(places.into(), original);
    let result = beside(&place, &place.disk(), &mut work, |_, conflicts| {
        until(&|| conflicts.count() == 1);
        assert_eq!(place.tree(""), before);
        decide(conflicts, "taken", Resolution::Replace);
    });
    assert_eq!(result.unwrap(), []);
    assert_eq!(place.text("taken"), "restored");
    assert_eq!(place.text("gone/deep/x"), "x");
    assert!(place.is_kept("taken"));
}

#[test]
fn nothing_is_unpacked_before_names_are_decided() {
    let place = Place::new();
    for name in ["in/one", "in/same", "in/other", "in/free", "in/folder/x"] {
        place.put(name, name);
    }
    let items = ["one", "same", "other", "free", "folder"];
    let items: Vec<PathBuf> = items.map(|name| place.at(&format!("in/{name}"))).into();
    let secret = || Some(gf_contracts::Secret("p".into()));
    for (name, password) in [
        ("a.zip", None),
        ("b.7z", None),
        ("c.tar", None),
        ("d.zip", secret()),
        ("e.7z", secret()),
    ] {
        let archive = place.at(name);
        let level = gf_contracts::ops::CompressionLevel::Normal;
        let mut pack =
            Compress::new(items.clone(), archive.clone(), level, password.clone()).unwrap();
        assert_eq!(place.run(&mut pack).0, []);
        place.put("to/one", "present, and longer");
        // As large as the new one.
        place.put("to/same", "in/same");
        place.put("to/other", "IN/OTHER");
        place.put("to/folder/y", "y");
        let before = place.tree("");
        let mut work = Extract::new(vec![archive], &place.at("to"), vec![], false, password);
        let result = beside(&place, &place.disk(), &mut work, |_, conflicts| {
            let known = || {
                conflicts
                    .open(9)
                    .iter()
                    .all(|c| c.identical.is_some() || c.existing.path.ends_with("folder"))
            };
            until(&|| conflicts.count() == 4 && known());
            assert_eq!(place.tree(""), before, "{name}");
            for conflict in conflicts.open(9) {
                let path = &conflict.existing.path;
                let same = conflict.identical == Some(true);
                assert_eq!(same, path.ends_with("same"), "{name}: {path}");
                assert!(conflict.incoming.path.contains(name));
            }
            decide(conflicts, "one", Resolution::Replace);
            decide(conflicts, "same", Resolution::Skip);
            decide(conflicts, "other", Resolution::KeepBoth);
            decide(conflicts, "folder", Resolution::Merge);
        });
        assert_eq!(result.unwrap(), [], "{name}");
        assert_eq!(
            place.tree("to"),
            [
                "folder",
                "folder/x",
                "folder/y",
                "free",
                "one",
                "other",
                "other (2)",
                "same"
            ]
        );
        assert_eq!(place.text("to/one"), "in/one");
        assert_eq!(place.text("to/other"), "IN/OTHER");
        place.no_temporary_files();
        fs::remove_dir_all(place.at("to")).unwrap();
    }
}

/// The user has decided about another file than the one that is there when the archive is
/// unpacked.
#[test]
fn a_decision_about_an_archive_holds_only_for_the_file_that_was_seen() {
    let place = Place::new();
    let archive = archives::tar(&place, "a.tar", &[("x", "new")]);
    place.put("to/x", "seen");
    let mut work = Extract::new(vec![archive], &place.at("to"), vec![], false, None);
    let (path, disk) = (place.at("to/x"), place.disk());
    let result = beside(&place, &disk, &mut work, |_, conflicts| {
        until(&|| conflicts.count() == 1);
        disk.at_step(1, move || fs::write(path, "not seen by anybody").unwrap());
        decide(conflicts, "x", Resolution::Replace);
        until(&|| conflicts.count() == 1);
        assert_eq!(place.text("to/x"), "not seen by anybody");
        decide(conflicts, "x", Resolution::KeepBoth);
    });
    assert_eq!(result.unwrap(), []);
    assert_eq!(place.text("to/x"), "not seen by anybody");
    assert_eq!(place.text("to/x (2)"), "new");
}

/// Copying differences, and putting what was prepared in place, which goes through the same steps.
#[test]
fn other_operations_go_on_when_the_connection_is_back_or_there_is_space() {
    for full in [false, true] {
        let place = Place::new();
        for number in 0..5 {
            place.put(&format!("l/{number}"), "12345");
        }
        fs::create_dir(place.at("r")).unwrap();
        let mut work = place.to_the_right();
        let disk = Frail::new(place.disk());
        if full {
            disk.claims_at_first(1000);
            disk.has(Some(12));
        } else {
            disk.lose_after(&place.at("r"), 2);
        }
        let result = beside(&place, &disk, &mut work, |control, _| {
            until(&|| control.is_paused());
            match control.paused() {
                Some(PauseReason::DiskFull { missing_bytes, .. }) if full => {
                    assert!(missing_bytes >= 3.0);
                }
                Some(PauseReason::ConnectionLost { .. }) if !full => {}
                other => panic!("{other:?}"),
            }
            disk.has(None);
            disk.find();
            control.resume();
        });
        assert_eq!(result.unwrap(), []);
        assert_eq!(place.tree("r").len(), 5);
        place.no_temporary_files();
    }

    let place = Place::new();
    let archive = archives::tar(&place, "a.tar", &[("1", "one"), ("2", "two")]);
    fs::create_dir(place.at("to")).unwrap();
    let disk = Frail::new(place.disk());
    let mut work = Extract::new(vec![archive], &place.at("to"), vec![], false, None);

    disk.lose_at_rename(&place.at("to"));
    let result = beside(&place, &disk, &mut work, |control, _| {
        until(&|| control.is_paused());
        assert!(matches!(
            control.paused(),
            Some(PauseReason::ConnectionLost { .. })
        ));

        disk.find();
        control.resume();
    });
    assert_eq!(result.unwrap(), []);

    assert_eq!(place.tree("to"), ["1", "2"]);
}

/// Tells when it is done.
struct Ending<'a>(Extract, &'a AtomicBool);

impl Work for Ending<'_> {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let result = self.0.run(tools);
        self.1.store(true, Ordering::Relaxed);
        result
    }
}

/// Found out before the user decides about names, although the password opens one of the files.
#[test]
fn nobody_is_asked_about_names_when_the_files_have_different_passwords() {
    let place = Place::new();
    let path = place.at("two.zip");
    let mut archive = ::zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, key) in [("one.txt", "eins"), ("two.txt", "zwei")] {
        let options = ::zip::write::SimpleFileOptions::default()
            .with_aes_encryption(::zip::AesMode::Aes256, key);
        archive.start_file(name, options).unwrap();
        std::io::Write::write_all(&mut archive, name.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
    place.put("to/two.txt", "mine");
    for password in ["eins", "zwei"] {
        let password = Some(Secret(password.into()));
        let archives = vec![path.clone()];
        let done = AtomicBool::new(false);
        let work = Extract::new(archives, &place.at("to"), vec![], false, password);
        let mut work = Ending(work, &done);
        let result = beside(&place, &place.disk(), &mut work, |_, conflicts| {
            until(&|| done.load(Ordering::Relaxed) || conflicts.count() > 0);
            assert_eq!(conflicts.count(), 0);
        });
        assert_eq!(codes(&result.unwrap()), [ErrorCode::PasswordRequired]);
        assert_eq!(place.tree("to"), ["two.txt"]);
        assert_eq!(place.text("to/two.txt"), "mine");
    }
}
