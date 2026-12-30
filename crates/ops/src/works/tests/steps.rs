use super::*;
use gf_contracts::ops::ChecksumAlgorithm;

/// Fails to record anything once the disk crashed.
struct Lost<'a>(&'a Running, &'a Faulty<Test>);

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

const CASES: [Case; 14] = [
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
            Box::new(CreateFolder::new(&place.root, "new", items, false).unwrap())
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
    Case {
        prepare: |_| {},
        work: |place| Box::new(CreateFile::new(&place.root, "empty", None).unwrap()),
        always: |_, _| {},
        done: |place| assert_eq!(place.text("empty"), ""),
    },
    Case {
        prepare: |place| {
            place.put("图.png", "old");
        },
        work: |place| {
            let work = CreateFromClipboard::new(&place.root, Some("图".into()));
            Box::new(work.unwrap().with(picture()))
        },
        always: |place, step| {
            assert_eq!(place.text("图.png"), "old", "{step}");
            let new = "图 (2).png";
            assert!(!place.has(new) || place.text(new) == "new", "{step}");
        },
        done: |place| assert!(place.has("图 (2).png")),
    },
    Case {
        prepare: |place| {
            place.put("a/one", "one");
            place.put("two", "two");
            place.put("to/one.lnk", "old");
        },
        work: |place| {
            let items = vec![place.at("a/one"), place.at("two")];
            Box::new(Links(CreateShortcut::new(items, &place.at("to"))))
        },
        always: |place, step| {
            assert_eq!(place.text("to/one.lnk"), "old", "{step}");
            for (link, item) in [("one (2).lnk", "a/one"), ("two.lnk", "two")] {
                let link = format!("to/{link}");
                let whole = || place.text(&link) == shown(&place.at(item));
                assert!(!place.has(&link) || whole(), "{step}");
            }
        },
        done: |place| assert!(place.has("to/one (2).lnk") && place.has("to/two.lnk")),
    },
    Case {
        prepare: |place| {
            place.put("bin/0-gone%deep%x", "x");
            place.put("bin/1-folder%inner", "inner");
            place.put("bin/2-taken", "restored");
            place.put("taken", "present");
        },
        work: |place| {
            let names = ["0-gone%deep%x", "1-folder%inner", "2-taken"];
            let places = names.map(|name| place.at("bin").join(name));
            Box::new(Restore::of(places.into(), original))
        },
        always: |place, step| {
            assert!(
                place.has("gone/deep/x") != place.has("bin/0-gone%deep%x"),
                "{step}"
            );
            assert!(
                place.has("folder/inner") != place.has("bin/1-folder%inner"),
                "{step}"
            );
            let texts = place.tree("");
            let texts = texts.iter().filter(|path| path.ends_with("taken"));
            let mut texts: Vec<_> = texts.map(|path| place.text(path)).collect();
            texts.sort();
            assert_eq!(texts, ["present", "restored"], "{step}");
        },
        done: |place| assert_eq!(place.text("taken"), "restored"),
    },
    Case {
        prepare: |place| {
            place.put("a/one", "one");
            place.put("a/two/x", "x");
        },
        work: |place| {
            let items = vec![place.at("a")];
            Box::new(SetAttributes::new(items, Some(true), None, true))
        },
        always: |place, step| {
            for effect in place.effects() {
                let Effect::Attributes { path, .. } = effect else {
                    panic!("{step}: {effect:?}");
                };
                assert!(is_read_only(&path), "{step}: {path:?}");
            }
        },
        done: |place| {
            assert!(is_read_only(&place.at("a/one")) && is_read_only(&place.at("a/two/x")));
        },
    },
    Case {
        prepare: |place| {
            place.put("a/one", "one");
            place.put("a/two/x", "x");
        },
        work: |place| {
            let items = vec![place.at("a/one"), place.at("a/two")];
            Box::new(CreateFolder::new(&place.root, "new", items, true).unwrap())
        },
        always: |place, step| {
            assert!(place.has("a/one") && place.has("a/two/x"), "{step}");
            for (path, text) in [("new/one", "one"), ("new/two/x", "x")] {
                assert!(!place.has(path) || place.text(path) == text, "{step}");
            }
        },
        done: |place| assert!(place.has("new/one") && place.has("new/two/x")),
    },
    Case {
        prepare: |place| {
            place.put("a/one", "one");
            place.put("a/two/x", "x");
        },
        work: |place| Box::new(DeletePermanently::new(vec![place.at("a")]).unwrap()),
        always: |_, _| {},
        done: |place| assert!(!place.has("a")),
    },
    Case {
        prepare: |place| {
            bins::fill(place, "C");
            bins::fill(place, "D");
        },
        work: |place| Box::new(EmptyRecycleBin::new(&[place.at("C")]).unwrap()),
        always: |place, step| assert_eq!(bins::items(place, "D"), 2, "{step}"),
        done: |place| assert_eq!(bins::items(place, "C"), 0),
    },
    Case {
        prepare: |place| {
            bins::fill(place, "C");
            bins::fill(place, "D");
        },
        work: |place| Box::new(Restore::all(&[place.at("C")]).unwrap()),
        always: |place, step| {
            assert_eq!(bins::items(place, "D"), 2, "{step}");
            let back = ["C/gone/file", "C/folder"].map(|path| usize::from(place.has(path)));
            assert_eq!(bins::items(place, "C") + back[0] + back[1], 2, "{step}");
        },
        done: |place| assert!(place.has("C/gone/file") && place.has("C/folder/inside")),
    },
    Case {
        prepare: |place| {
            place.put("a/one", "one");
        },
        work: |place| {
            let set = SetAttributes::new(vec![place.at("a/one")], Some(true), None, false);
            Box::new(set.renaming(Some("two".into())).unwrap())
        },
        always: |place, step| assert!(place.has("a/one") != place.has("a/two"), "{step}"),
        done: |place| assert!(is_read_only(&place.at("a/two"))),
    },
    Case {
        prepare: versions::prepare,
        work: |place| {
            let work = RestoreVersion::new(place.at("version"), place.at("now/item"));
            Box::new(work.unwrap())
        },
        always: |place, step| {
            for (path, before) in [("item/a", "present a"), ("item/sub/x", "present x")] {
                let text = place.text(&format!("now/{path}"));
                let after = before.replace("present", "old");
                assert!(text == before || text == after, "{step}: {text}");
            }
            assert_eq!(place.text("now/item/later"), "later", "{step}");
        },
        done: versions::is_back,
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
    place.put("bin/0-back", "back");
    bins::fill(&place, "C");
    let all = || vec![place.at("in")];
    let clipboard = CreateFromClipboard::new(&place.root, None).unwrap();
    let back = vec![place.at("bin/0-back")];
    let works: Vec<Box<dyn Work>> = vec![
        Box::new(Transfers::copy(all(), &place.at("to"), false).unwrap()),
        Box::new(CreateFile::new(&place.root, "new", None).unwrap()),
        Box::new(CreateFolder::new(&place.root, "new", all(), false).unwrap()),
        Box::new(clipboard.with(picture())),
        Box::new(Links(CreateShortcut::new(all(), &place.at("to")))),
        Box::new(Restore::of(back, original)),
        Box::new(Recycle::new(all())),
        Box::new(DeletePermanently::new(all()).unwrap()),
        Box::new(SetAttributes::new(all(), Some(true), None, true)),
        Box::new(Checksum::new(all(), ChecksumAlgorithm::Md5)),
        Box::new(Compare::new(place.at("in"), place.at("to"), true, true).unwrap()),
        Box::new(EmptyRecycleBin::new(&[place.at("C")]).unwrap()),
        Box::new(Restore::all(&[place.at("C")]).unwrap()),
        Box::new(RestoreVersion::new(place.at("in"), place.at("missing/in")).unwrap()),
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
            let bin = Some(place.at("bin"));
            let disk = Faulty::new(place.disk(), step, Fault::Error(kind)).with_bin(bin);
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
