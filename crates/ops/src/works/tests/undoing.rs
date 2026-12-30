//! What is recorded is enough to take every change back.

use super::*;
use crate::reverse::Reverse;

/// Does the work and takes it back. In between and at the end `check` looks at the disk.
fn there_and_back(place: &Place, work: &mut dyn Work, done: &dyn Fn() -> bool) {
    let state = || -> Vec<(String, Option<String>, bool)> {
        let ours = |path: &String| !path.starts_with("bin") && !path.starts_with("journal");
        let paths = place.tree("").into_iter().filter(ours);
        let state = |path: String| {
            let text = fs::read_to_string(place.at(&path)).ok();
            let locked = is_read_only(&place.at(&path));
            (path, text, locked)
        };
        paths.map(state).collect()
    };
    let before = state();
    let conflicts = Conflicts::new(Some(Resolution::Replace));
    let (result, _) = place.run_on(&place.disk(), work, &conflicts);
    assert_eq!(result.unwrap(), []);
    assert!(done(), "{:?}", state());
    let reverse = |redo: bool| {
        let journal = place.journal();
        let found = if redo {
            journal.redoable()
        } else {
            journal.undoable()
        };
        let found = found.unwrap().unwrap();
        let step = if redo { Step::Redo } else { Step::Undo };
        let running = journal.begin(&found.summary, step(found.entry)).unwrap();
        let tools = Tools {
            disk: &place.disk(),
            control: &Control::new(Arc::default()),
            recorder: &running,
            watch: &Notes::default(),
            conflicts: &Conflicts::new(None),
        };
        assert_eq!(Reverse::new(found.effects).run(&tools).unwrap(), []);
        running.finish(End::Done, 0).unwrap();
    };
    reverse(false);
    assert_eq!(state(), before);
    assert!(place.journal().undoable().unwrap().is_none());
    reverse(true);
    assert!(done(), "{:?}", state());
    reverse(false);
    assert_eq!(state(), before);
    place.no_temporary_files();
}

#[test]
fn new_items_disappear_again() {
    let place = Place::new();
    let template = place.put("template", "template");
    let items = vec![place.put("a/one", "one"), place.at("a/two")];
    place.put("a/two/x", "x");
    let new = |name| place.at(name).exists();
    let file = |template| CreateFile::new(&place.root, "new", template).unwrap();
    there_and_back(&place, &mut file(None), &|| new("new"));
    there_and_back(&place, &mut file(Some(template)), &|| new("new"));
    for copy in [false, true] {
        let work = CreateFolder::new(&place.root, "new", items.clone(), copy);
        let done = || new("new/one") && new("new/two/x") && new("a/one") == copy;
        there_and_back(&place, &mut work.unwrap(), &done);
    }
    let clipboard = CreateFromClipboard::new(&place.root, Some("new".into()));
    there_and_back(&place, &mut clipboard.unwrap().with(picture()), &|| {
        new("new.png")
    });
    let mut links = Links(CreateShortcut::new(items, &place.at("a/two")));
    there_and_back(&place, &mut links, &|| new("a/two/one.lnk"));
}

#[test]
fn restored_items_and_attributes_go_back() {
    let place = Place::new();
    place.put("bin/0-gone%deep%x", "x");
    place.put("a/one", "one");
    set_read_only(&place.at("a/one"));
    place.put("a/two/x", "x");
    let mut restore = Restore::of(vec![place.at("bin/0-gone%deep%x")], original);
    there_and_back(&place, &mut restore, &|| place.has("gone/deep/x"));
    let items = vec![place.at("a")];
    let mut set = SetAttributes::new(items, Some(true), None, true);
    there_and_back(&place, &mut set, &|| is_read_only(&place.at("a/two/x")));
    // The new name and the attributes are one step.
    let set = SetAttributes::new(vec![place.at("a/two")], Some(true), None, true);
    let mut set = set.renaming(Some("2".into())).unwrap();
    there_and_back(&place, &mut set, &|| is_read_only(&place.at("a/2/x")));
    let set = |items| SetAttributes::new(items, Some(true), None, false);
    let several = set(vec![place.at("a/one"), place.at("a/two")]);
    assert!(several.renaming(Some("2".into())).is_err());
    // Without the name nothing is changed.
    let taken = set(vec![place.at("a/two/x")]).renaming(Some("a?".into()));
    let (errors, _) = place.run(&mut taken.unwrap());
    assert_eq!(codes(&errors), [ErrorCode::InvalidName]);
    assert!(!is_read_only(&place.at("a/two/x")));
}

#[test]
fn an_earlier_state_is_taken_back() {
    let place = Place::new();
    versions::prepare(&place);
    let work = RestoreVersion::new(place.at("version"), place.at("now/item"));
    there_and_back(&place, &mut work.unwrap(), &|| place.has("now/item/gone/y"));
}
