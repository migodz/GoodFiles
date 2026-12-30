use super::*;
use crate::disk::faulty::{Fault, Faulty};
use crate::disk::portable::Portable;
use gf_contracts::ops::ChecksumAlgorithm;

/// Fails to record anything once the disk crashed.
struct Lost<'a>(&'a Running, &'a Faulty<Portable>);

impl Lost<'_> {
    fn check(&self) -> Result<()> {
        if self.1.crashed() {
            return Err(ErrorCode::Internal.into());
        }
        Ok(())
    }
}

impl Recorder for Lost<'_> {
    fn prefix(&self) -> &str {
        self.0.prefix()
    }
    fn staging(&self, folder: &Path) -> Result<()> {
        self.check()?;
        self.0.staging(folder)
    }
    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        self.check()?;
        self.0.announce(changes)
    }
    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
        self.check()?;
        self.0.settle(results)
    }
}

/// What is tested step by step: how the files are prepared, the work, and the checks after
/// it ended somewhere and after another attempt completed it.
pub struct Case {
    pub prepare: fn(&Place),
    pub work: fn(&Place) -> Box<dyn Work>,
    pub always: fn(&Place, usize),
    pub done: fn(&Place),
}

const CASES: [Case; 3] = [
    Case {
        prepare: |place| {
            place.put("template", "template");
        },
        work: |place| {
            let template = Some(place.at("template"));
            Box::new(CreateFile::new(&place.root, "new.txt", template).unwrap())
        },
        always: |place, step| {
            assert!(
                !place.has("new.txt") || place.text("new.txt") == "template",
                "{step}"
            );
        },
        done: |place| assert!(place.has("new.txt")),
    },
    Case {
        prepare: |place| {
            place.put("a/one", "one");
            place.put("a/two/x", "x");
        },
        work: |place| {
            let items = vec![place.at("a/one"), place.at("a/two")];
            Box::new(CreateFolder::new(&place.root, "new", items).unwrap())
        },
        always: |place, step| {
            assert!(place.has("a/one") != place.has("new/one"), "{step}");
            assert!(place.has("a/two/x") != place.has("new/two/x"), "{step}");
        },
        done: |place| assert!(place.has("new/one") && place.has("new/two/x")),
    },
    Case {
        prepare: |place| {
            place.put("a/one", "one");
            place.put("a/two/x", "x");
        },
        work: |place| Box::new(Recycle::new(vec![place.at("a/one"), place.at("a/two")])),
        always: |place, step| {
            let bin = place.tree("bin").join(" ");
            assert!(place.has("a/one") != bin.contains("-one"), "{step}");
            assert!(place.has("a/two/x") != bin.contains("-two/x"), "{step}");
        },
        done: |place| assert!(place.tree("a").is_empty()),
    },
];

#[test]
fn a_crash_at_any_step_leaves_everything_complete_and_recorded() {
    crash(&CASES);
}

#[test]
fn another_attempt_completes_the_work_after_an_error_at_any_step() {
    try_again(&CASES);
}

#[test]
fn cancelling_ends_every_operation_and_removes_unfinished_work() {
    let place = Place::new();
    place.put("in/deep/x.txt", "x");
    place.put("in/one.txt", "one");
    fs::create_dir(place.at("to")).unwrap();
    let all = || vec![place.at("in")];
    let works: Vec<Box<dyn Work>> = vec![
        Box::new(Transfers::copy(all(), &place.at("to"), false).unwrap()),
        Box::new(CreateFile::new(&place.root, "new", None).unwrap()),
        Box::new(Recycle::new(all())),
        Box::new(DeletePermanently::new(all()).unwrap()),
        Box::new(SetAttributes::new(all(), Some(true), None, true)),
        Box::new(Checksum::new(all(), ChecksumAlgorithm::Md5)),
        Box::new(Compare::new(place.at("in"), place.at("to"), true).unwrap()),
    ];
    cancel(&place, works);
}

fn each_case(cases: &[Case], check: impl Fn(usize, &Case) + Sync) {
    std::thread::scope(|scope| {
        for (number, case) in cases.iter().enumerate() {
            let check = &check;
            scope.spawn(move || check(number, case));
        }
    });
}

/// The power fails before each step in turn. Everything is complete then, and recorded.
pub fn crash(cases: &[Case]) {
    each_case(cases, |number, case| {
        let mut step = 1;
        loop {
            let place = Place::new();
            (case.prepare)(&place);
            let before = place.tree("");
            let disk = Faulty::new(place.disk(), step, Fault::Crash);
            let running = place.journal().begin(&summary(), Step::Do).unwrap();
            let conflicts = Conflicts::new(Some(Resolution::Replace));
            let tools = Tools {
                disk: &disk,
                control: &Control::new(Arc::default()),
                recorder: &Lost(&running, &disk),
                watch: &Notes::default(),
                conflicts: &conflicts,
            };
            let _ = (case.work)(&place).run(&tools);
            drop(running);
            let recovered = place.journal().recover().unwrap();
            assert_eq!(recovered.waiting, 0, "case {number}, step {step}");
            (case.always)(&place, step);
            place.no_temporary_files();
            // Whatever is new can be undone.
            let known: Vec<PathBuf> = place
                .effects()
                .into_iter()
                .filter_map(|effect| match effect {
                    Effect::Created { path, .. } | Effect::Moved { to: path, .. } => Some(path),
                    _ => None,
                })
                .collect();
            for path in place.tree("") {
                let new = !before.contains(&path);
                let path = place.at(&path);
                let recorded = known.iter().any(|known| path.starts_with(known));
                let ours =
                    path.starts_with(place.at("bin")) || path.starts_with(place.at("journal"));
                assert!(
                    !new || recorded || ours,
                    "case {number}, step {step}: {path:?}"
                );
            }
            if !disk.reached() {
                break;
            }
            step += 1;
        }
        assert!(step > 2, "case {number}: {step}");
    });
}

/// Each step fails in turn, and another attempt completes the work.
pub fn try_again(cases: &[Case]) {
    each_case(cases, |number, case| {
        let mut step = 1;
        loop {
            let place = Place::new();
            (case.prepare)(&place);
            let kind = ErrorKind::PermissionDenied;
            let disk = Faulty::new(place.disk(), step, Fault::Error(kind));
            let mut work = (case.work)(&place);
            let rest = || Conflicts::new(Some(Resolution::Replace));
            let (first, _) = place.run_loosely(&disk, &mut *work, &rest());
            (case.always)(&place, step);
            if !first.unwrap().is_empty() {
                let (second, _) = place.run_loosely(&disk, &mut *work, &rest());
                assert_eq!(second.unwrap(), [], "case {number}, step {step}");
            }
            (case.done)(&place);
            place.no_temporary_files();
            if !disk.reached() {
                break;
            }
            step += 1;
        }
    });
}

impl Place {
    /// Without checking the progress, because counting leaves out what cannot be read.
    fn run_loosely(
        &self,
        disk: &dyn Disk,
        work: &mut dyn Work,
        conflicts: &Conflicts,
    ) -> (Result<Vec<ErrorInfo>>, Notes) {
        let notes = Notes::default();
        let running = self.journal().begin(&summary(), Step::Do).unwrap();
        let tools = Tools {
            disk,
            control: &Control::new(Arc::default()),
            recorder: &running,
            watch: &notes,
            conflicts,
        };
        let result = work.run(&tools);
        running.finish(End::Done, 0).unwrap();
        (result, notes)
    }
}

/// Work that was cancelled before it began changes nothing.
pub fn cancel(place: &Place, works: Vec<Box<dyn Work>>) {
    let before = place.tree("");
    for (number, mut work) in works.into_iter().enumerate() {
        let control = Control::new(Arc::default());
        control.cancel();
        let running = place.journal().begin(&summary(), Step::Do).unwrap();
        let conflicts = Conflicts::new(None);
        let tools = Tools {
            disk: &place.disk(),
            control: &control,
            recorder: &running,
            watch: &Notes::default(),
            conflicts: &conflicts,
        };
        let error = work.run(&tools).unwrap_err();
        assert_eq!(error.code, ErrorCode::Cancelled, "{number}");
        running.finish(End::Cancelled, 0).unwrap();
    }
    assert_eq!(place.tree(""), before);
}
