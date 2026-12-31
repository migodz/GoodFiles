//! Earlier states of files and folders.

use super::*;

/// `now/item` as it is, and `version` as it was.
pub fn prepare(place: &Place) {
    place.put("version/a", "old a");
    place.put("version/sub/x", "old x");
    place.put("version/gone/y", "y");
    place.put("version/same", "same");
    place.put("now/item/a", "present a");
    place.put("now/item/sub/x", "present x");
    place.put("now/item/later", "later");
    let same = place.put("now/item/same", "same");
    let time = fs::metadata(place.at("version/same")).unwrap();
    let file = fs::File::options().write(true).open(same).unwrap();
    file.set_modified(time.modified().unwrap()).unwrap();
}

pub fn is_back(place: &Place) {
    let texts = [
        ("a", "old a"),
        ("sub/x", "old x"),
        ("gone/y", "y"),
        ("same", "same"),
        ("later", "later"),
    ];
    for (path, text) in texts {
        assert_eq!(place.text(&format!("now/item/{path}")), text);
    }
}

fn restore(place: &Place) -> RestoreVersion {
    RestoreVersion::new(place.at("version"), place.at("now/item")).unwrap()
}

fn replacing() -> Conflicts {
    Conflicts::new(Some(Resolution::Replace))
}

#[test]
fn a_folder_is_united_and_what_is_replaced_goes_to_the_bin() {
    let place = Place::new();
    prepare(&place);
    let (result, _) = place.run_on(&place.disk(), &mut restore(&place), &replacing());
    assert_eq!(result.unwrap(), []);
    is_back(&place);
    // Files that are the same are not touched.
    let bin = place.tree("bin");
    assert_eq!(bin.len(), 2, "{bin:?}");
    assert_eq!(place.text("version/a"), "old a");
}

#[test]
fn an_item_that_is_gone_comes_back_with_its_folders() {
    let place = Place::new();
    let file = place.put("version", "old");
    let target = place.at("gone/deep/new name");
    let mut work = RestoreVersion::new(file, target).unwrap();
    let (result, _) = place.run_on(&place.disk(), &mut work, &replacing());
    assert_eq!(result.unwrap(), []);
    assert_eq!(place.text("gone/deep/new name"), "old");
}

#[test]
fn nothing_is_replaced_where_there_is_no_bin() {
    let place = Place::new();
    prepare(&place);
    let mut work = restore(&place);
    let disk = place.disk().with_bin(None);
    let (result, _) = place.run_on(&disk, &mut work, &replacing());
    let mut errors = result.unwrap();
    errors.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(codes(&errors), [ErrorCode::NoRecycleBin; 2]);
    let paths = ["now/item/a", "now/item/sub/x"].map(|path| Some(shown(&place.at(path))));
    assert_eq!([&errors[0].path, &errors[1].path], [&paths[0], &paths[1]]);
    assert_eq!(place.text("now/item/a"), "present a");
    assert_eq!(place.text("now/item/sub/x"), "present x");
    place.no_temporary_files();

    let (result, _) = place.run_on(&place.disk(), &mut work, &replacing());
    assert_eq!(result.unwrap(), []);
    is_back(&place);
}

#[test]
fn an_earlier_state_that_is_gone_is_not_found() {
    let place = Place::new();
    let target = place.put("now", "present");
    let version = place.at("version");
    let mut work = RestoreVersion::new(version.clone(), target).unwrap();
    let (result, _) = place.run_on(&place.disk(), &mut work, &replacing());
    let errors = result.unwrap();
    assert_eq!(codes(&errors), [ErrorCode::NotFound]);
    assert_eq!(errors[0].path, Some(shown(&version)));
    assert_eq!(place.text("now"), "present");
    assert!(place.tree("bin").is_empty());
}

#[test]
fn a_file_and_a_folder_do_not_replace_each_other() {
    for (version, target) in [("version/a", "now/item/sub"), ("version/sub", "now/item/a")] {
        let place = Place::new();
        prepare(&place);
        let before = place.tree("");
        let mut work = RestoreVersion::new(place.at(version), place.at(target)).unwrap();
        for _ in 0..2 {
            let (result, _) = place.run_on(&place.disk(), &mut work, &replacing());
            let errors = result.unwrap();
            assert_eq!(codes(&errors), [ErrorCode::AlreadyExists]);
            assert_eq!(errors[0].path, Some(shown(&place.at(target))));
            assert_eq!(place.tree(""), before);
        }
    }
    // Inside, only these two stay as they are.
    let place = Place::new();
    prepare(&place);
    place.put("version/odd", "a file");
    place.put("now/item/odd/x", "in a folder");
    place.put("version/even/x", "in a folder");
    place.put("now/item/even", "a file");
    let mut work = restore(&place);
    let (result, _) = place.run_on(&place.disk(), &mut work, &replacing());
    let mut errors = result.unwrap();
    errors.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(codes(&errors), [ErrorCode::AlreadyExists; 2]);
    let paths = ["now/item/even", "now/item/odd"].map(|path| Some(shown(&place.at(path))));
    assert_eq!([&errors[0].path, &errors[1].path], [&paths[0], &paths[1]]);
    assert_eq!(place.text("now/item/odd/x"), "in a folder");
    assert_eq!(place.text("now/item/even"), "a file");
    is_back(&place);

    fs::remove_file(place.at("now/item/even")).unwrap();
    fs::remove_dir_all(place.at("now/item/odd")).unwrap();
    let (result, _) = place.run_on(&place.disk(), &mut work, &replacing());
    assert_eq!(result.unwrap(), []);
    assert_eq!(place.text("now/item/even/x"), "in a folder");
    assert_eq!(place.text("now/item/odd"), "a file");
}

#[test]
fn a_file_that_does_not_fit_into_the_bin_stays_and_the_others_are_replaced() {
    let place = Place::new();
    prepare(&place);
    place.put("now/item/sub/x", "present x, which is long");
    let mut work = restore(&place);
    for _ in 0..2 {
        let disk = place.disk().with_small_bin(9);
        let (result, _) = place.run_on(&disk, &mut work, &replacing());
        let errors = result.unwrap();
        assert_eq!(codes(&errors), [ErrorCode::NoRecycleBin]);
        assert_eq!(errors[0].path, Some(shown(&place.at("now/item/sub/x"))));
        assert_eq!(place.text("now/item/sub/x"), "present x, which is long");
        assert_eq!(place.text("now/item/a"), "old a");
        assert_eq!(place.text("now/item/gone/y"), "y");
    }
    let (result, _) = place.run_on(&place.disk(), &mut work, &replacing());
    assert_eq!(result.unwrap(), []);
    is_back(&place);
}

#[test]
fn drives_have_no_versions_that_could_be_restored() {
    let place = Place::new();
    let drive = place.root.ancestors().last().unwrap().to_owned();
    assert!(RestoreVersion::new(place.at("a"), drive.clone()).is_err());
    assert!(RestoreVersion::new(drive, place.at("a")).is_err());
}
