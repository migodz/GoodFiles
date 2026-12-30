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
    let found = recycle::listed(&[place.at(drive)]).unwrap();
    recycle::read_listed(&found, &|| Ok(())).unwrap()
}

/// Items in the bin of a drive.
pub fn items(place: &Place, drive: &str) -> usize {
    list(place, drive).len()
}

#[test]
fn emptying_leaves_what_was_not_there_when_it_was_asked_for() {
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
    let mut work = EmptyRecycleBin::new(std::slice::from_ref(&root)).unwrap();
    // While the operation waits for its turn.
    put(&root, "EARLY", &root.join("early"), start() - 1);
    let (result, notes) = place.run_on(&disk, &mut work, &Conflicts::new(None));
    assert!(disk.happened());
    assert_eq!(result.unwrap(), []);
    // Another item can have the path by now.
    assert!(lock(&notes.seen).is_empty());
    // The places in the bin are not shown.
    let known = [root.join("folder"), root.join("gone").join("file")];
    assert!(lock(&notes.current).iter().all(|path| known.contains(path)));
    let left: Vec<_> = list(&place, "C").into_iter().map(|i| i.original).collect();
    assert_eq!(left, [root.join("late"), root.join("early")]);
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
    let result = EmptyRecycleBin::new(&[root]).unwrap().run(&tools);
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
    let mut work = Restore::all(&roots).unwrap();
    put(&place.at("C"), "LATE", &place.at("C/late"), start());
    assert_eq!(place.run(&mut work).0, []);
    for path in ["C/gone/file", "C/folder/inside", "D/gone/file"] {
        assert!(place.has(path), "{path}");
    }
    assert!(!place.has("C/late"));
    assert_eq!((items(&place, "C"), items(&place, "D")), (1, 0));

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

/// The one that was deleted last stays in the bin, because of an error or a decision.
#[test]
fn a_path_that_the_last_item_does_not_get_goes_to_the_next() {
    let place = Place::new();
    place.put("bin/5-x.txt", "middle");
    place.put("bin/2-x.txt", "first");
    let places = ["2-x.txt", "9-x.txt", "5-x.txt"].map(|name| place.at(&format!("bin/{name}")));
    let mut work = Restore::of(places.into(), original);
    let conflicts = Conflicts::new(Some(Resolution::Skip));
    let (result, _) = place.run_on(&place.disk(), &mut work, &conflicts);
    assert_eq!(codes(&result.unwrap()), [ErrorCode::NotFound]);
    assert_eq!(place.text("x.txt"), "middle");
    assert_eq!(place.text("bin/2-x.txt"), "first");
}

/// The user does not want the last one in the place of what is there, but the one before it.
#[test]
fn a_path_that_the_last_item_was_denied_goes_to_the_next() {
    let place = Place::new();
    place.put("x.txt", "present");
    place.put("bin/2-x.txt", "first");
    place.put("bin/5-x.txt", "the middle one");
    place.put("bin/9-x.txt", "last");
    let places = ["2-x.txt", "9-x.txt", "5-x.txt"].map(|name| place.at(&format!("bin/{name}")));
    let mut work = Restore::of(places.into(), original);
    let conflicts = Conflicts::new(None);
    std::thread::scope(|scope| {
        let answer = scope.spawn(|| {
            let mut asked = 0;
            while asked < 3 {
                for conflict in conflicts.open(10) {
                    let resolution = match conflict.incoming.size {
                        Some(14.0) => Resolution::Replace,
                        _ => Resolution::Skip,
                    };
                    let decision = ConflictDecision {
                        conflict: conflict.id,
                        resolution,
                    };
                    conflicts.decide(&[decision], None).unwrap();
                    asked += 1;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let (result, _) = place.run_on(&place.disk(), &mut work, &conflicts);
        assert_eq!(result.unwrap(), []);
        answer.join().unwrap();
    });
    assert_eq!(place.text("x.txt"), "the middle one");
    assert_eq!(place.text("bin/9-x.txt"), "last");
    assert_eq!(place.text("bin/2-x.txt"), "first");
    assert!(
        place
            .tree("bin")
            .iter()
            .any(|name| name.ends_with("-x.txt"))
    );
}

#[test]
fn of_items_from_one_path_the_last_one_gets_its_name() {
    let place = Place::new();
    // In no useful order, and with one below another.
    place.put("bin/5-x.txt", "middle");
    place.put("bin/9-x.txt", "last");
    place.put("bin/2-x.txt", "first");
    place.put("bin/3-f/inside", "older folder");
    place.put("bin/7-f/inside", "newer folder");
    place.put("bin/1-f%below", "below");
    let places = ["5-x.txt", "9-x.txt", "2-x.txt", "3-f", "7-f", "1-f%below"];
    let places = places.map(|name| place.at(&format!("bin/{name}")));
    let mut work = Restore::of(places.into(), original);
    let conflicts = Conflicts::new(None);
    let asked = std::thread::scope(|scope| {
        let answer = scope.spawn(|| {
            let mut asked = vec![];
            while asked.len() < 3 {
                for conflict in conflicts.open(10) {
                    asked.push(conflict.keep_both_name);
                    let decision = ConflictDecision {
                        conflict: conflict.id,
                        resolution: Resolution::KeepBoth,
                    };
                    conflicts.decide(&[decision], None).unwrap();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            asked
        });
        let (result, _) = place.run_on(&place.disk(), &mut work, &conflicts);
        assert_eq!(result.unwrap(), []);
        answer.join().unwrap()
    });
    assert_eq!(asked.len(), 3);
    assert_eq!(place.text("x.txt"), "last");
    assert_eq!(place.text("x (2).txt"), "middle");
    assert_eq!(place.text("x (3).txt"), "first");
    assert_eq!(place.text("f/inside"), "newer folder");
    assert_eq!(place.text("f (2)/inside"), "older folder");
    assert_eq!(place.text("f/below"), "below");
}
