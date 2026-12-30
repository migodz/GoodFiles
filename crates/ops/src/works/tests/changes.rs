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
    let mut create = CreateFolder::new(&place.root, "新建", vec![item.clone()]).unwrap();
    let (errors, notes) = place.run(&mut create);
    assert_eq!(errors, []);
    assert_eq!(*lock(&notes.seen), ["created 新建", "moved one.txt"]);
    assert_eq!(place.text("新建/one.txt"), "one");
    let effects = place.effects();
    assert!(matches!(&effects[0], Effect::Created { stamp, .. } if stamp.items == 1));
    assert!(matches!(&effects[1], Effect::Moved { from, .. } if *from == item));

    let mut create = CreateFolder::new(&place.root, "新建", vec![]).unwrap();
    let (errors, _) = place.run(&mut create);
    assert_eq!(codes(&errors), [ErrorCode::AlreadyExists]);
    // Another attempt after the name became free.
    fs::rename(place.at("新建"), place.at("old")).unwrap();
    assert_eq!(place.run(&mut create).0, []);
    assert!(CreateFolder::new(&place.root, "a/b", vec![]).is_err());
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
    place.no_temporary_files();
}

#[test]
fn clipboard_contents_and_shortcuts_get_a_number_when_the_name_is_taken() {
    let place = Place::new();
    place.put("图.png", "old");
    let content = || Content {
        bytes: b"new".into(),
        extension: "png",
    };
    let work = CreateFromClipboard::new(&place.root, Some("图".into())).unwrap();
    assert_eq!(place.run(&mut work.with(content())).0, []);
    assert_eq!(place.text("图 (2).png"), "new");
    let work = CreateFromClipboard::new(&place.at("bin"), None).unwrap();
    assert_eq!(place.run(&mut work.with(content())).0, []);
    assert!(place.tree("bin")[0].ends_with(".png"));

    /// Makes shortcuts without the help of Windows.
    struct Links(CreateShortcut);
    impl Work for Links {
        fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
            self.0.create(tools, &|path: &Path| {
                let there = fs::metadata(path).map_err(|e| failed(&e, path));
                there.map(|_| shown(path).into_bytes())
            })
        }
    }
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
    place.no_temporary_files();
}

#[test]
fn deleting_for_good_goes_on_after_a_failure_and_follows_no_links() {
    let place = Place::new();
    for n in 0..5 {
        place.put(&format!("a/{n}/deep/{n}.txt"), "x");
    }
    let locked = place.put("a/2/locked.txt", "x");
    let mut permissions = fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&locked, permissions).unwrap();
    let kept = place.put("kept/file", "x");
    #[cfg(unix)]
    std::os::unix::fs::symlink(place.at("kept"), place.at("a/link")).unwrap();
    // What is inside another item goes with it.
    let items = vec![
        place.at("a/1"),
        place.at("a"),
        kept.clone(),
        place.at("gone"),
    ];
    let mut delete = DeletePermanently::new(items).unwrap();
    let (errors, notes) = place.run(&mut delete);
    assert_eq!(codes(&errors), [ErrorCode::NotFound]);
    assert_eq!(*lock(&notes.seen), ["removed a", "removed file"]);
    assert!(!place.has("a") && place.has("kept"));
    assert!(place.effects().is_empty(), "cannot be undone");
    let drive = place.root.ancestors().last().unwrap().to_owned();
    assert!(DeletePermanently::new(vec![drive]).is_err());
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
    let mut recycle = Recycle::new(vec![place.at("folder")]);
    assert_eq!(place.run(&mut recycle).0, []);
    assert!(!place.has("folder"));
    let (first, bin) = id(&place);
    let mut restore = Restore::new(&[first]).unwrap();
    assert_eq!(place.run(&mut restore).0, []);
    assert_eq!(place.text("folder/报告.txt"), "text");
    let listed = crate::recycle::list(&|| Ok(())).unwrap();
    assert!(listed.iter().all(|item| item.place != bin));
    assert!(crate::recycle::original(&bin).is_err());

    assert_eq!(place.run(&mut Recycle::new(vec![place.at("folder")])).0, []);
    let (second, bin) = id(&place);
    assert_eq!(place.run(&mut Purge::new(&[second]).unwrap()).0, []);
    assert!(!bin.exists() && !place.has("folder"));
    assert!(Purge::new(&[]).is_err());
    assert!(Purge::new(&[shown(&place.root)]).is_err());
}
