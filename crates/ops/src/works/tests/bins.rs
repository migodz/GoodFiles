//! Emptying whole recycle bins, of drives that are folders in fact.

use super::*;
use crate::recycle::bins_tests::{put, start};
use crate::recycle::{self, Recycled};

/// Puts a file and a folder into the bin of a drive.
pub fn fill(place: &Place, drive: &str) {
    let root = place.at(drive);
    put(&root, "FILE", &root.join("gone").join("file"), start());
    let folder = put(&root, "FOLDER", &root.join("folder"), start());
    fs::remove_file(&folder).unwrap();
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("inside"), "").unwrap();
}

fn list(place: &Place, drive: &str) -> Vec<Recycled> {
    recycle::list(&[place.at(drive)], &|| Ok(())).unwrap()
}

/// Items in the bin of a drive.
pub fn items(place: &Place, drive: &str) -> usize {
    list(place, drive).len()
}

#[test]
fn emptying_leaves_what_was_not_there_when_it_began() {
    let place = Place::new();
    fill(&place, "C");
    fill(&place, "D");
    let root = place.at("C");
    // Without a record, and so in no list.
    let odd = list(&place, "C")[0].place.with_file_name("$RODD");
    fs::write(&odd, "").unwrap();
    let disk = place.disk();
    let late = root.clone();
    disk.at_step(2, move || {
        put(&late, "LATE", &late.join("late"), start());
    });
    let mut work = EmptyRecycleBin::new(vec![root.clone()]);
    let (result, notes) = place.run_on(&disk, &mut work, &Conflicts::new(None));
    assert!(disk.happened());
    assert_eq!(result.unwrap(), []);
    // The places in the bin are not shown.
    let known = [root.join("folder"), root.join("gone").join("file")];
    assert!(lock(&notes.current).iter().all(|path| known.contains(path)));
    let left: Vec<_> = list(&place, "C").into_iter().map(|i| i.original).collect();
    assert_eq!(left, [root.join("late")]);
    assert!(odd.exists());
    assert_eq!(items(&place, "D"), 2);
}

#[test]
fn emptying_ends_when_it_is_cancelled() {
    let place = Place::new();
    let root = place.at("C");
    for number in 0..10 {
        put(&root, &format!("{number}"), &root.join("x"), start());
    }
    let control = Arc::new(Control::new(Arc::default()));
    let disk = place.disk();
    let cancel = control.clone();
    disk.at_step(8, move || cancel.cancel());
    let running = place.journal().begin(&summary(), Step::Do).unwrap();
    let tools = Tools {
        disk: &disk,
        control: &control,
        recorder: &running,
        watch: &Notes::default(),
        conflicts: &Conflicts::new(None),
    };
    let result = EmptyRecycleBin::new(vec![root]).run(&tools);
    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
    running.finish(End::Cancelled, 0).unwrap();
    let left = items(&place, "C");
    assert!((5..10).contains(&left), "{left}");
}

#[test]
fn everything_goes_back_or_into_one_folder() {
    let place = Place::new();
    fill(&place, "C");
    fill(&place, "D");
    let roots = vec![place.at("C"), place.at("D")];
    assert_eq!(place.run(&mut Restore::all(roots)).0, []);
    for path in ["C/gone/file", "C/folder/inside", "D/gone/file"] {
        assert!(place.has(path), "{path}");
    }
    assert_eq!(items(&place, "C") + items(&place, "D"), 0);

    let place = Place::new();
    place.put("bin/0-gone%x", "x");
    place.put("bin/1-other%x", "another");
    let places = ["bin/0-gone%x", "bin/1-other%x"].map(|path| place.at(path));
    let target = place.at("new/folder");
    let mut work = Restore::of(places.into(), original).into_folder(Some(target));
    let conflicts = Conflicts::new(Some(Resolution::KeepBoth));
    let (result, _) = place.run_on(&place.disk(), &mut work, &conflicts);
    assert_eq!(result.unwrap(), []);
    let mut texts = ["x", "x (2)"].map(|name| place.text(&format!("new/folder/{name}")));
    texts.sort();
    assert_eq!(texts, ["another", "x"]);
    assert!(!place.has("gone") && !place.has("other"));
}
