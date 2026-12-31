//! Interrupts transfers at every step.

use super::*;

/// What a test does with the files of [`conflicting`].
struct Case {
    way: Way,
    drives: bool,
    bin: bool,
}

const CASES: [Case; 5] = {
    const REPLACE: Option<Resolution> = Some(Resolution::Replace);
    const ONE: Way = Way {
        workers: 1,
        rest: REPLACE,
        ..COPY
    };
    const MOVING: Way = Way {
        mode: Mode::Move,
        verify: true,
        ..ONE
    };
    const fn case(way: Way, drives: bool, bin: bool) -> Case {
        Case { way, drives, bin }
    }
    [
        case(ONE, false, true),
        case(MOVING, false, true),
        case(MOVING, true, true),
        case(ONE, false, false),
        case(MOVING, true, false),
    ]
};

impl Case {
    /// Files, a new folder and a folder to merge.
    fn place(&self) -> Place {
        let place = conflicting();
        place.put("a/new/deep/z.txt", "incoming z");
        place.put("a/one.txt", "incoming one");
        place
    }

    fn entries(place: &Place) -> Vec<Entry> {
        ["f", "new", "one.txt"]
            .map(|name| place.entry(&format!("a/{name}"), &format!("b/{name}")))
            .into()
    }

    fn disk(&self, place: &Place, at: usize, fault: Fault) -> Faulty<Real> {
        let bin = self.bin.then(|| place.at("bin"));
        let disk = Faulty::new(real(), at, fault).with_bin(bin).quick();
        if self.drives {
            disk.with_drives(&place.0)
        } else {
            disk
        }
    }

    /// Everything is somewhere, and nothing incomplete has a real name.
    fn check(&self, place: &Place, step: usize) {
        let all = place.files("");
        let texts = [
            "incoming new",
            "incoming same",
            "incoming x",
            "incoming z",
            "incoming one",
            "existing y",
        ];
        for text in texts {
            assert!(all.iter().any(|(_, t)| t == text), "step {step}: {text}");
        }
        let replaced = all.iter().any(|(_, text)| text == "existing same");
        assert!(replaced || !self.bin, "step {step}: replaced file");
        for (path, text) in &all {
            let known = texts.contains(&&**text) || text == "existing same";
            assert!(known, "step {step}: {} has {text:?}", path.display());
        }
    }
}

/// What the journal does after a crash.
fn recover(notes: &Notes) {
    let mut folders = lock(&notes.staged).clone();
    let mut new = vec![];
    for (effect, _) in lock(&notes.effects).iter() {
        if let Effect::Created { path, .. } | Effect::Moved { to: path, .. } = effect {
            new.push(path.clone());
        }
    }
    while let Some(folder) = new.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                new.push(path);
            }
        }
        folders.push(folder);
    }
    for folder in folders {
        for entry in fs::read_dir(folder).into_iter().flatten() {
            let entry = entry.unwrap();
            if entry.file_name().to_string_lossy().starts_with(PREFIX) {
                fs::remove_file(entry.path()).unwrap();
            }
        }
    }
}

/// Runs a test for step 1, 2, 3 and so on, several at once, until it returns `false` because
/// the work ended before the step. Returns the number of steps.
fn every_step(test: impl Fn(usize) -> bool + Sync) -> usize {
    let next = AtomicUsize::new(1);
    let end = AtomicBool::new(false);
    let threads = std::thread::available_parallelism().map_or(4, |threads| threads.get() * 2);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while !end.load(Ordering::Relaxed) {
                    if !test(next.fetch_add(1, Ordering::Relaxed)) {
                        end.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let steps = next.into_inner() - threads;
    assert!(steps > 20, "{steps}");
    steps
}

#[test]
fn nothing_is_lost_when_the_power_fails_at_any_step() {
    for case in CASES {
        every_step(|step| {
            let place = case.place();
            let disk = case.disk(&place, step, Fault::Crash);
            let notes = Notes::default();
            let entries = Case::entries(&place);
            let crashed = || disk.crashed();
            let control = Control::new(Arc::default());
            let conflicts = Conflicts::new(case.way.rest).agreed().asking_first();
            case.way.run_with(
                &control,
                &disk,
                &conflicts,
                entries,
                vec![],
                &notes,
                &crashed,
            );
            recover(&notes);
            case.check(&place, step);
            no_temporary_files(&place);
            disk.reached()
        });
    }
}

#[test]
fn a_transfer_can_be_cancelled_at_any_step() {
    for case in CASES {
        every_step(|step| {
            let place = case.place();
            let control = Arc::new(Control::new(Arc::default()));
            let cancel = control.clone();
            let disk = case.disk(&place, step, Fault::Call);
            let disk = disk.calling(move || cancel.cancel());
            let notes = Notes::default();
            let entries = Case::entries(&place);
            let conflicts = Conflicts::new(case.way.rest).agreed().asking_first();
            let lost = || false;
            let way = case.way;
            let outcome = way.run_with(&control, &disk, &conflicts, entries, vec![], &notes, &lost);
            assert_eq!(codes(&outcome), [], "step {step}");
            case.check(&place, step);
            // Without the recovery that follows a crash.
            no_temporary_files(&place);
            check_stamps_of_files(&place, &notes);
            assert!(place.has("b/f/same.txt"), "step {step}");
            for name in ["f/new.txt", "f/same.txt", "new/deep/z.txt", "one.txt"] {
                let sources = usize::from(place.has(&format!("a/{name}")));
                let copies = place.text_or_none(&format!("b/{name}"));
                let copies = usize::from(copies.is_some_and(|text| text.starts_with("incoming")));
                let both = way.mode == Mode::Copy && sources == 1;
                assert!(both || sources + copies == 1, "step {step}: {name}");
            }
            disk.reached()
        });
    }
}

/// Another program can have opened a copy for a moment. Nobody else would delete it.
#[test]
fn a_copy_that_is_given_up_is_deleted_when_that_fails_at_first() {
    for way in [COPY, MOVE] {
        for step in 1.. {
            let place = Arc::new(Place::new());
            place.put("a/x", "new");
            fs::create_dir(place.at("b")).unwrap();
            let disk = place.failing(step, Fault::Error(ErrorKind::PermissionDenied));
            // The name is taken while the file is copied.
            let there = place.clone();
            let disk = disk.with_drives(&place.0).after_copy(move |_, _| {
                there.put("b/x", "somebody else's");
            });
            let entries = vec![place.entry("a/x", "b/x")];
            let way = way.rest(Resolution::KeepBoth);
            let (outcome, _) = way.run(&disk, entries);
            no_temporary_files(&place);
            if !disk.reached() {
                assert_eq!(codes(&outcome), []);
                assert_eq!(place.text("b/x (2)"), "new");
                break;
            }
        }
    }
}

#[test]
fn after_an_error_at_any_step_another_attempt_completes_the_work() {
    for case in CASES {
        for kind in [ErrorKind::PermissionDenied, ErrorKind::StorageFull] {
            every_step(|step| {
                let place = case.place();
                let disk = case.disk(&place, step, Fault::Error(kind));
                let notes = Notes::default();
                let lost = || false;
                // Counting ahead leaves out what cannot be read, so progress is not checked.
                let control = Control::new(Arc::default());
                let entries = Case::entries(&place);
                let way = case.way;
                let conflicts = Conflicts::new(way.rest).agreed().asking_first();
                let first =
                    way.run_with(&control, &disk, &conflicts, entries, vec![], &notes, &lost);
                case.check(&place, step);
                // Replaced or put back, never just gone.
                assert!(place.has("b/f/same.txt"), "step {step}");

                let entries = first.failures.into_iter().map(|f| f.entry).collect();
                let again = Notes::default();
                let conflicts = conflicts.again();
                let folders = first.folders;
                let second =
                    way.run_with(&control, &disk, &conflicts, entries, folders, &again, &lost);
                assert_eq!(codes(&second), [], "step {step}");
                recover(&notes);
                case.check(&place, step);
                no_temporary_files(&place);
                for name in ["f/new.txt", "f/sub/x.txt", "new/deep/z.txt", "one.txt"] {
                    assert!(place.has(&format!("b/{name}")), "step {step}: {name}");
                }
                assert_eq!(place.text("b/f/same.txt"), "incoming same", "step {step}");
                if way.mode == Mode::Move {
                    let left = fs::read_dir(place.at("a")).unwrap().count();
                    assert_eq!(left, 0, "step {step}");
                }
                disk.reached()
            });
        }
    }
}
