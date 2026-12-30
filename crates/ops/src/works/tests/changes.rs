use super::*;
use std::time::SystemTime;

#[test]
fn copying_and_moving_put_items_into_a_folder() {
    let place = Place::new();
    let file = place.put("a/报告.txt", "one");
    place.put("a/folder/x.txt", "x");
    fs::create_dir(place.at("b")).unwrap();
    let items = vec![file.clone(), place.at("a/folder"), place.at("a/missing")];
    let mut copy = Transfers::copy(items, &place.at("b"), true).unwrap();
    let (errors, _) = place.run(&mut copy);
    assert_eq!(codes(&errors), [ErrorCode::NotFound]);
    assert_eq!(
        place.tree("b"),
        ["folder", "folder/x.txt", "报告.txt"].map(String::from)
    );
    // Only what failed is tried again.
    place.put("a/missing", "late");
    let (errors, notes) = place.run(&mut copy);
    assert_eq!(codes(&errors), []);
    assert_eq!(*lock(&notes.seen), ["created missing"]);

    // In the same folder the copy gets a number.
    let mut copy = Transfers::copy(vec![file.clone()], &place.at("a"), false).unwrap();
    assert_eq!(place.run(&mut copy).0, []);
    assert_eq!(place.text("a/报告 (2).txt"), "one");

    let mut relocate = Transfers::relocate(vec![file], &place.at("b/folder"), false).unwrap();
    assert_eq!(place.run(&mut relocate).0, []);
    assert!(place.has("b/folder/报告.txt") && !place.has("a/报告.txt"));
    place.no_temporary_files();
}

#[test]
fn a_new_folder_takes_items_and_never_an_existing_name() {
    let place = Place::new();
    let item = place.put("one.txt", "one");
    let mut create = CreateFolder::new(&place.root, "新建", vec![item.clone()], false).unwrap();
    let (errors, notes) = place.run(&mut create);
    assert_eq!(errors, []);
    assert_eq!(*lock(&notes.seen), ["created 新建", "moved one.txt"]);
    assert_eq!(place.text("新建/one.txt"), "one");
    let effects = place.effects();
    assert!(matches!(&effects[0], Effect::Created { stamp, .. } if stamp.items == 1));
    assert!(matches!(&effects[1], Effect::Moved { from, .. } if *from == item));

    let mut create = CreateFolder::new(&place.root, "新建", vec![], false).unwrap();
    let (errors, _) = place.run(&mut create);
    assert_eq!(codes(&errors), [ErrorCode::AlreadyExists]);
    // Another attempt after the name became free.
    fs::rename(place.at("新建"), place.at("old")).unwrap();
    assert_eq!(place.run(&mut create).0, []);
    assert!(CreateFolder::new(&place.root, "a/b", vec![], false).is_err());
}

#[test]
fn a_new_file_is_empty_or_like_its_template_and_never_replaces() {
    let place = Place::new();
    let template = place.put("template.docx", "template");
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let file = fs::File::options().write(true).open(&template).unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    let create = |name, template| {
        CreateFile::new(&place.root, name, template).map(|mut c| place.run(&mut c).0)
    };
    assert_eq!(create("empty.txt", None).unwrap(), []);
    assert_eq!(place.text("empty.txt"), "");
    assert_eq!(place.effects().len(), 1);
    assert_eq!(create("新.docx", Some(template)).unwrap(), []);
    assert_eq!(place.text("新.docx"), "template");
    let modified = fs::metadata(place.at("新.docx"))
        .unwrap()
        .modified()
        .unwrap();
    assert!(
        modified > old + Duration::from_secs(1),
        "the new file is new"
    );

    let errors = create("新.docx", None).unwrap();
    assert_eq!(errors[0].code, ErrorCode::AlreadyExists);
    assert_eq!(errors[0].path, Some(shown(&place.at("新.docx"))));
    assert_eq!(place.text("新.docx"), "template");
    let errors = create("x.docx", Some(place.at("gone"))).unwrap();
    assert_eq!(errors[0].path, Some(shown(&place.at("gone"))));
    assert!(create("a:b", None).is_err());
    let errors = create("y.docx", Some(place.at("bin"))).unwrap();
    assert_eq!(codes(&errors), [ErrorCode::InvalidRequest]);
    place.no_temporary_files();
}

#[test]
fn a_new_file_can_be_changed_whatever_its_template_is() {
    let place = Place::new();
    let template = place.put("template.txt", "template");
    set_read_only(&template);
    let old = fs::metadata(&template).unwrap().modified().unwrap();
    let create = |name: &str, like: &str| {
        let mut work = CreateFile::new(&place.root, name, Some(place.at(like))).unwrap();
        assert_eq!(place.run(&mut work).0, []);
        assert!(!is_read_only(&place.at(name)));
        fs::write(place.at(name), "changed").unwrap();
        assert_eq!(place.text("template.txt"), "template");
        let now = fs::metadata(&template).unwrap();
        assert!(now.permissions().readonly() && now.modified().unwrap() == old);
    };
    create("a.txt", "template.txt");
    if can_link() {
        link_file(&template, &place.at("link.txt"));
        create("b.txt", "link.txt");
        let new = fs::symlink_metadata(place.at("b.txt")).unwrap();
        assert!(new.is_file());
    }
}

#[test]
fn what_was_prepared_elsewhere_gets_the_permissions_of_its_new_folder() {
    let place = Place::new();
    let folder = place.at("open");
    fs::create_dir(&folder).unwrap();
    #[cfg(windows)]
    if can_link() {
        // Everyone may do everything in here, and nobody else has rights.
        let done = std::process::Command::new("icacls")
            .arg(&*shown(&folder))
            .args(["/inheritance:r", "/grant", "*S-1-1-0:(OI)(CI)F"])
            .output();
        assert!(done.unwrap().status.success());
    }
    let notes = Notes::default();
    let control = Control::new(Arc::default());
    let running = place.journal().begin(&summary(), Step::Do).unwrap();
    let tools = Tools {
        disk: &place.disk(),
        control: &control,
        recorder: &running,
        watch: &notes,
        conflicts: &Conflicts::new(None),
    };
    let staging = Staging::apart(&tools).unwrap();
    assert!(!staging.path.starts_with(&place.root));
    let prepared = staging.path.join("file");
    crate::shortcut::write_new(&prepared, b"new").unwrap();
    let before = place.disk().facts(&prepared).unwrap();
    staging.place_new(prepared, &folder.join("new")).unwrap();
    let left = staging.path.clone();
    drop(staging);
    running.finish(End::Done, 0).unwrap();
    assert!(!left.exists());
    assert_eq!(place.text("open/new"), "new");
    // A copy, because an item that is moved keeps what it has.
    assert_ne!(
        place.disk().facts(&folder.join("new")).unwrap().id,
        before.id
    );
    #[cfg(windows)]
    {
        let usual = place.put("open/usual", "");
        let permissions = crate::disk::windows::tests::permissions;
        assert_eq!(permissions(&folder.join("new")), permissions(&usual));
    }
    place.no_temporary_files();
}

#[test]
fn clipboard_contents_and_shortcuts_get_a_number_when_the_name_is_taken() {
    let place = Place::new();
    place.put("图.png", "old");
    let work = CreateFromClipboard::new(&place.root, Some("图".into())).unwrap();
    assert_eq!(place.run(&mut work.with(picture())).0, []);
    assert_eq!(place.text("图 (2).png"), "new");
    let work = CreateFromClipboard::new(&place.at("bin"), None).unwrap();
    assert_eq!(place.run(&mut work.with(picture())).0, []);
    assert!(place.tree("bin")[0].ends_with(".png"));

    fs::create_dir(place.at("to")).unwrap();
    let items = vec![place.at("图.png"), place.at("bin"), place.at("later")];
    let mut links = Links(CreateShortcut::new(items.clone(), &place.at("to")));
    assert_eq!(codes(&place.run(&mut links).0), [ErrorCode::NotFound]);
    place.put("later", "");
    assert_eq!(place.run(&mut links).0, []);
    let mut again = Links(CreateShortcut::new(items[..1].into(), &place.at("to")));
    assert_eq!(place.run(&mut again).0, []);
    let expected = ["bin.lnk", "later.lnk", "图.png (2).lnk", "图.png.lnk"];
    assert_eq!(place.tree("to"), expected.map(String::from));
    // The longest names leave no room for the ending.
    let name = "x".repeat(255);
    let long = place.put(&name, "");
    let mut links = Links(CreateShortcut::new(vec![long], &place.at("bin")));
    assert_eq!(place.run(&mut links).0, []);
    assert!(place.has(&format!("bin/{}.lnk", &name[..251])));
    place.no_temporary_files();
}

#[test]
fn deleting_for_good_goes_on_after_a_failure() {
    let place = Place::new();
    for n in 0..5 {
        place.put(&format!("a/{n}/deep/{n}.txt"), "x");
        place.put(&format!("a/{n}/one.txt"), "x");
    }
    set_read_only(&place.at("a/2/one.txt"));
    let other = place.put("other/file", "x");
    // What is inside another item goes with it.
    let items = ["a/1", "a", "other/file", "gone"].map(|item| place.at(item));
    let mut delete = DeletePermanently::new(items.into()).unwrap();
    let disk = place.disk().keeping(place.at("a/3/deep"));
    let (result, notes) = place.run_on(&disk, &mut delete, &Conflicts::new(None));
    let errors = result.unwrap();
    assert_eq!(
        codes(&errors),
        [ErrorCode::NotFound, ErrorCode::AccessDenied]
    );
    let path = |error: &ErrorInfo| error.path.clone().unwrap();
    assert_eq!(path(&errors[0]), shown(&place.at("gone")));
    assert_eq!(path(&errors[1]), shown(&place.at("a/3/deep/3.txt")));
    // Everything else is gone, and that is told.
    assert_eq!(
        place.tree("a"),
        ["3", "3/deep", "3/deep/3.txt"].map(String::from)
    );
    assert!(!other.exists());
    let mut told = lock(&notes.seen).clone();
    told.sort();
    let gone = ["0", "1", "2", "4", "file", "one.txt"];
    assert_eq!(told, gone.map(|name| format!("removed {name}")));
    // Another attempt does the rest.
    let (errors, notes) = place.run(&mut delete);
    assert_eq!(codes(&errors), [ErrorCode::NotFound]);
    assert_eq!(*lock(&notes.seen), ["removed a"]);
    assert!(!place.has("a") && place.has("other"));
    assert!(place.effects().is_empty(), "cannot be undone");
    let drive = place.root.ancestors().last().unwrap().to_owned();
    assert!(DeletePermanently::new(vec![drive]).is_err());
}

#[test]
fn a_cancelled_deletion_tells_everything_that_is_gone() {
    let names = ["a/one", "a/two", "a/x/one", "a/x/y/one", "a/z/one", "b"];
    for step in 1.. {
        let place = Place::new();
        names.iter().for_each(|name| drop(place.put(name, "x")));
        let control = Arc::new(Control::new(Arc::default()));
        let disk = Faulty::new(place.disk(), 0, Fault::Call);
        let cancelled = control.clone();
        disk.at_step(step, move || cancelled.cancel());
        let notes = Told::default();
        let running = place.journal().begin(&summary(), Step::Do).unwrap();
        let tools = Tools {
            disk: &disk,
            control: &control,
            recorder: &running,
            watch: &notes,
            conflicts: &Conflicts::new(None),
        };
        let items = vec![place.at("a"), place.at("b")];
        let result = DeletePermanently::new(items).unwrap().run(&tools);
        running.finish(End::Cancelled, 0).unwrap();
        let told = lock(&notes.0);
        for name in ["a", "a/x", "a/x/y", "a/z"].iter().chain(&names) {
            let path = place.at(name);
            let gone = told.iter().any(|told| path.starts_with(told));
            assert_eq!(gone, !path.exists(), "step {step}: {name}");
        }
        if !disk.happened() {
            assert_eq!(result.unwrap(), []);
            break;
        }
        if place.has("b") {
            assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
        }
    }
}

/// Everything that was said to be gone.
#[derive(Default)]
struct Told(Mutex<Vec<PathBuf>>);

impl Watch for Told {
    fn total(&self, _: i64, _: i64) {}
    fn current(&self, _: &Path) {}
    fn phase(&self, _: Phase) {}
    fn conflicts(&self) {}
    fn created(&self, _: &Path) {}
    fn moved(&self, _: &Path, _: &Path) {}
    fn removed(&self, path: &Path) {
        lock(&self.0).push(path.to_owned());
    }
    fn found(&self, _: Found) {}
}

/// With the recycle bin of this computer; touches only what the test put there.
#[cfg(windows)]
#[test]
fn an_item_goes_to_the_recycle_bin_and_is_restored_or_deleted_there() {
    let place = Place::new();
    place.put("folder/报告.txt", "text");
    let id = |place: &Place| {
        let mut effects = place.effects();
        let Some(Effect::Recycled { bin, .. }) = effects.pop() else {
            panic!("{effects:?}");
        };
        (shown(&bin), bin)
    };
    let run = |work: &mut dyn Work| {
        let disk = crate::disk::windows::WindowsDisk;
        let (result, _) = place.run_on(&disk, work, &Conflicts::new(None));
        result.unwrap()
    };
    assert_eq!(run(&mut Recycle::new(vec![place.at("folder")])), []);
    assert!(!place.has("folder"));
    let (first, bin) = id(&place);
    let mut restore = Restore::new(&[first], None).unwrap();
    assert_eq!(run(&mut restore), []);
    assert_eq!(place.text("folder/报告.txt"), "text");
    let root = crate::recycle::choose(&gf_contracts::ops::RecycleScope::All {}).unwrap();
    let listed = crate::recycle::listed(&root).unwrap();
    let listed = crate::recycle::read_listed(&listed, &|| Ok(())).unwrap();
    assert!(listed.iter().all(|item| item.place != bin));
    assert!(crate::recycle::original(&bin).is_err());

    assert_eq!(run(&mut Recycle::new(vec![place.at("folder")])), []);
    let (second, bin) = id(&place);
    assert_eq!(run(&mut Purge::new(&[second]).unwrap()), []);
    assert!(!bin.exists() && !place.has("folder"));
    assert!(Purge::new(&[]).is_err());
    assert!(Purge::new(&[shown(&place.root)]).is_err());
}

/// Notes whether it was said that something is deleted for good before that happened.
struct Spy<'a>(&'a Running, std::sync::atomic::AtomicBool);

impl Recorder for Spy<'_> {
    fn prefix(&self) -> &str {
        self.0.prefix()
    }
    fn staging(&self, folder: &Path) -> Result<()> {
        self.0.staging(folder)
    }
    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        self.0.announce(changes)
    }
    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
        self.0.settle(results)
    }
    fn erasing(&self) {
        self.1.store(true, Ordering::Relaxed);
    }
}

#[test]
fn deleting_for_good_is_said_before_it_begins() {
    let place = Place::new();
    place.put("a/x", "x");
    bins::fill(&place, "C");
    let works: [Box<dyn Work>; 2] = [
        Box::new(DeletePermanently::new(vec![place.at("a")]).unwrap()),
        Box::new(EmptyRecycleBin::new(&[place.at("C")]).unwrap()),
    ];
    for mut work in works {
        let running = place.journal().begin(&summary(), Step::Do).unwrap();
        let spy = Spy(&running, false.into());
        let notes = Told::default();
        let result = work.run(&Tools {
            disk: &place.disk(),
            control: &Control::new(Arc::default()),
            recorder: &spy,
            watch: &notes,
            conflicts: &Conflicts::new(None),
        });
        assert_eq!(result.unwrap(), []);
        assert!(spy.1.into_inner());
        running.finish(End::Done, 0).unwrap();
        // What leaves the recycle bin is not gone from where it was: that can be another item.
        assert!(lock(&notes.0).iter().all(|path| *path == place.at("a")));
    }
    assert!(!place.has("a") && bins::items(&place, "C") == 0);
}
