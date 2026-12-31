//! Trying only some of the failed items again, while the others wait.

use super::*;

/// Tries the failures with these places again, and says which of them are left.
fn part(place: &Place, work: &mut dyn Work, chosen: &[usize]) -> Vec<String> {
    let mut part = work.split(chosen).unwrap();
    let (result, _) = place.run_loosely(&place.disk(), &mut *part, &Conflicts::new(None));
    names(&result.unwrap())
}

fn names(errors: &[ErrorInfo]) -> Vec<String> {
    let name = |error: &ErrorInfo| {
        let path = error.path.as_ref().unwrap();
        path.rsplit(['/', '\\']).next().unwrap().to_owned()
    };
    errors.iter().map(name).collect()
}

fn fails(place: &Place, disk: &dyn Disk, work: &mut dyn Work) -> Vec<String> {
    let (result, _) = place.run_loosely(disk, work, &Conflicts::new(None));
    names(&result.unwrap())
}

#[test]
fn missing_items_are_tried_again_one_by_one() {
    let place = Place::new();
    let items = || ["1", "2", "3", "4"].map(|name| place.at(name)).to_vec();
    fs::create_dir(place.at("to")).unwrap();
    let works: [Box<dyn Work>; 5] = [
        Box::new(Recycle::new(items())),
        Box::new(DeletePermanently::new(items()).unwrap()),
        Box::new(SetAttributes::new(items(), Some(true), None, true)),
        Box::new(Transfers::copy(items(), &place.at("to"), false).unwrap()),
        Box::new(Checksum::new(
            items(),
            gf_contracts::ops::ChecksumAlgorithm::Sha256,
        )),
    ];
    for (number, mut work) in works.into_iter().enumerate() {
        let failed = fails(&place, &place.disk(), &mut *work);
        let at = |name: &str| failed.iter().position(|failed| failed == name).unwrap();
        let mut chosen = [at("2"), at("3")];
        chosen.sort_unstable();
        assert_eq!(failed.len(), 4, "{number}");
        for name in ["1", "2", "3", "4"] {
            place.put(name, name);
        }
        fs::remove_file(place.at("3")).unwrap();
        assert_eq!(part(&place, &mut *work, &chosen), ["3"], "{number}");
        // The others were not touched.
        if number < 2 {
            assert!(place.has("1") && !place.has("2") && place.has("4"));
        }
        if number == 2 {
            let read_only = ["1", "2", "4"].map(|name| is_read_only(&place.at(name)));
            assert_eq!(read_only, [false, true, false]);
        }
        fs::write(place.at("3"), "3").unwrap();
        assert_eq!(fails(&place, &place.disk(), &mut *work), [""; 0]);
        if number < 2 {
            assert!(!place.has("1") && place.has("3") && !place.has("4"));
        }
        for name in ["1", "2", "3", "4"] {
            if place.has(name) {
                let facts = place.disk().facts(&place.at(name)).unwrap();
                place.disk().remove_file(&place.at(name), &facts).unwrap();
            }
        }
    }
}

#[test]
fn chosen_parts_of_a_folder_are_deleted_and_the_folder_with_the_last_of_them() {
    let place = Place::new();
    for name in ["a/x/1", "a/x/2", "a/y/3", "a/4"] {
        place.put(name, name);
    }
    let mut work = DeletePermanently::new(vec![place.at("a")]).unwrap();
    let disk = place.disk().keeping(place.at("a"));
    let failed = fails(&place, &disk, &mut work);
    let mut sorted = failed.clone();
    sorted.sort();
    assert_eq!(sorted, ["1", "2", "3", "4"]);
    let at = |name: &str| failed.iter().position(|failed| failed == name).unwrap();
    let mut chosen = [at("1"), at("3")];
    chosen.sort_unstable();
    // Nobody chose this one.
    place.put("a/x/later", "later");
    assert_eq!(part(&place, &mut work, &chosen), [""; 0]);
    assert_eq!(place.tree("a"), ["4", "x", "x/2", "x/later"]);
    fs::remove_file(place.at("a/x/later")).unwrap();
    assert_eq!(fails(&place, &place.disk(), &mut work), [""; 0]);
    assert!(!place.has("a"));
}

/// While the user looks at the failure, a link takes the place of the folder around it.
#[test]
fn a_part_is_not_deleted_where_a_link_leads() {
    if !can_link() {
        return;
    }
    let place = Place::new();
    place.put("a/x/1", "1");
    place.put("a/2", "2");
    place.put("other/1", "keep");
    let mut work = DeletePermanently::new(vec![place.at("a")]).unwrap();
    let disk = place.disk().keeping(place.at("a"));
    let failed = fails(&place, &disk, &mut work);
    let chosen = failed.iter().position(|name| name == "1").unwrap();
    fs::rename(place.at("a/x"), place.at("away")).unwrap();
    link_folder(&place.at("other"), &place.at("a/x"));
    assert_eq!(part(&place, &mut work, &[chosen]), [""; 0]);
    assert_eq!(place.text("other/1"), "keep");
    assert_eq!(place.text("away/1"), "1");
}

#[test]
fn chosen_items_are_restored_and_others_stay_in_the_bin() {
    let place = Place::new();
    let places = ["0-1", "1-2", "2-3"].map(|name| place.at(&format!("bin/{name}")));
    let read = |path: &Path| {
        if path.exists() {
            original(path)
        } else {
            Err(ErrorInfo::new(ErrorCode::NotFound).at(shown(path)))
        }
    };
    place.put("bin/1-2", "two");
    place.put("bin/2-3", "three");
    let mut work = Restore::of(places.into(), read);
    let closed = place.disk().closed(place.root.clone());
    let failed = fails(&place, &closed, &mut work);
    // The item that was deleted last comes first.
    assert_eq!(failed, ["0-1", "3", "2"]);
    place.put("bin/0-1", "one");
    assert_eq!(part(&place, &mut work, &[0, 1]), [""; 0]);
    assert_eq!(place.tree("bin"), ["1-2"]);
    assert_eq!(
        (place.text("1"), place.text("3")),
        ("one".into(), "three".into())
    );
    assert_eq!(fails(&place, &place.disk(), &mut work), [""; 0]);
    assert_eq!(place.text("2"), "two");
}

#[test]
fn some_items_of_an_archive_are_put_in_place_later() {
    let place = Place::new();
    archives::tar(
        &place,
        "a.tar",
        &[("1", "one"), ("2", "two"), ("3", "three")],
    );
    fs::write(place.at("b.zip"), "no archive").unwrap();
    fs::create_dir(place.at("to")).unwrap();
    let archives = vec![place.at("b.zip"), place.at("a.tar")];
    let mut work = Extract::new(archives, &place.at("to"), vec![], false, None);
    let closed = place.disk().closed(place.at("to"));
    let failed = fails(&place, &closed, &mut work);
    assert_eq!(failed, ["b.zip", "1", "2", "3"]);
    assert_eq!(part(&place, &mut work, &[0, 2]), ["b.zip"]);
    assert_eq!(place.tree("to"), ["2"]);
    assert_eq!(fails(&place, &place.disk(), &mut work), [""; 0]);
    assert_eq!(place.tree("to"), ["1", "2", "3"]);
    assert_eq!(place.text("to/3"), "three");
}

#[test]
fn chosen_differences_are_synchronised() {
    let place = Place::new();
    for name in ["1", "2", "3"] {
        place.put(&format!("l/{name}"), name);
    }
    fs::create_dir(place.at("r")).unwrap();
    let mut work = place.to_the_right();
    let closed = place.disk().closed(place.at("r"));
    let failed = fails(&place, &closed, &mut work);
    assert_eq!(failed.len(), 3);
    assert_eq!(part(&place, &mut work, &[1]), [""; 0]);
    assert_eq!(place.tree("r"), [&*failed[1]]);
    assert_eq!(fails(&place, &place.disk(), &mut work), [""; 0]);
    assert_eq!(place.tree("r"), ["1", "2", "3"]);
}

/// What the user had chosen is gone except for what failed. Nobody agreed to lose anything else.
#[test]
fn deleting_again_takes_nothing_that_came_later() {
    let place = Place::new();
    for name in ["a/kept/locked", "a/kept/x/2", "a/3"] {
        place.put(name, name);
    }
    let mut work = DeletePermanently::new(vec![place.at("a")]).unwrap();
    let disk = place.disk().keeping(place.at("a/kept/locked"));
    assert_eq!(fails(&place, &disk, &mut work), ["locked"]);
    assert_eq!(place.tree("a"), ["kept", "kept/locked"]);
    for name in ["a/new", "a/kept/x/more"] {
        place.put(name, name);
    }
    assert_eq!(fails(&place, &place.disk(), &mut work), [""; 0]);
    assert_eq!(place.tree("a"), ["kept", "kept/x", "kept/x/more", "new"]);
}

#[test]
fn deleting_again_leaves_items_that_took_the_place_of_others() {
    let place = Place::new();
    let locked = place.put("a/kept/locked", "old");
    let single = place.put("single", "old");
    let items = vec![place.at("a"), single.clone()];
    let mut work = DeletePermanently::new(items).unwrap();
    let disk = place.disk().keeping(locked);
    assert_eq!(fails(&place, &disk, &mut work), ["locked"]);
    fs::rename(place.at("a"), place.at("away")).unwrap();
    place.put("a/kept/locked", "new");
    fs::write(&single, "new").unwrap();
    for _ in 0..2 {
        let (result, _) = place.run_loosely(&place.disk(), &mut work, &Conflicts::new(None));
        assert_eq!(codes(&result.unwrap()), [ErrorCode::Changed]);
        assert_eq!(place.text("a/kept/locked"), "new");
        assert_eq!(place.text("single"), "new");
    }
    // An empty folder is another item, too.
    fs::remove_dir_all(place.at("a/kept")).unwrap();
    assert_eq!(fails(&place, &place.disk(), &mut work), [""; 0]);
    assert!(place.has("a") && place.has("away/kept/locked"));
}

/// The folder was empty when it could not be deleted.
#[test]
fn a_folder_that_only_could_not_be_deleted_itself_keeps_what_comes_into_it() {
    let place = Place::new();
    fs::create_dir_all(place.at("a/x")).unwrap();
    let mut work = DeletePermanently::new(vec![place.at("a")]).unwrap();
    let disk = place.disk().keeping(place.at("a/x"));
    assert_eq!(fails(&place, &disk, &mut work), ["x"]);
    assert_eq!(place.tree("a"), ["x"]);
    place.put("a/x/later", "later");
    assert_eq!(fails(&place, &place.disk(), &mut work), ["x"]);
    assert_eq!(place.text("a/x/later"), "later");
    fs::remove_file(place.at("a/x/later")).unwrap();
    assert_eq!(fails(&place, &place.disk(), &mut work), [""; 0]);
    assert!(!place.has("a"));
}

/// Nothing is found on a drive that is not there, and nothing was deleted from it either.
#[test]
fn what_is_on_a_drive_that_is_gone_is_not_deleted() {
    let place = Place::new();
    for name in ["b/a/1", "b/a/x/2", "b/3"] {
        place.put(name, name);
    }
    for step in 1..30 {
        let items = vec![place.at("b/a"), place.at("b/3")];
        let mut work = DeletePermanently::new(items).unwrap();
        let (from, to) = (place.at("b"), place.at("gone"));
        let disk = place.disk();
        let (gone, there) = (to.clone(), from.clone());
        disk.at_step(step, move || fs::rename(from, to).unwrap());
        let (result, _) = place.run_loosely(&disk, &mut work, &Conflicts::new(None));
        if disk.happened() {
            let left = |name: &str| fs::exists(gone.join(name)).unwrap();
            let left = usize::from(left("a")) + usize::from(left("3"));
            let told = result.unwrap().len();
            assert!(told >= left.min(1), "step {step}: {left} are left");
            fs::rename(gone, &there).unwrap();
        }
        assert_eq!(fails(&place, &place.disk(), &mut work), [""; 0]);
        assert_eq!(place.tree("b"), [""; 0], "step {step}");
        for name in ["b/a/1", "b/a/x/2", "b/3"] {
            place.put(name, name);
        }
    }
}

/// The journal cannot be written any more in the middle of the work.
#[test]
fn what_could_not_be_recorded_is_done_by_the_next_attempt() {
    type IsDone = fn(&Place) -> bool;
    type Make = fn(&Place) -> Box<dyn Work>;
    let works: [(Make, IsDone); 3] = [
        (
            |place| {
                Box::new(Recycle::new(
                    (0..150).map(|n| place.at(&format!("a/{n}"))).collect(),
                ))
            },
            |place| place.tree("a").is_empty(),
        ),
        (
            |place| {
                let items = (0..150).map(|n| place.at(&format!("a/{n}"))).collect();
                Box::new(SetAttributes::new(items, Some(true), None, false))
            },
            |place| {
                place
                    .tree("a")
                    .iter()
                    .all(|name| is_read_only(&place.at("a").join(name)))
            },
        ),
        (
            |place| {
                let items = vec![place.at("a"), place.at("b")];
                Box::new(SetAttributes::new(items, Some(true), None, true))
            },
            |place| {
                let read_only = |name: &String| is_read_only(&place.at("a").join(name));
                place.tree("a").iter().all(read_only) && is_read_only(&place.at("b/1"))
            },
        ),
    ];
    for (make, is_done) in works {
        let mut failed = 0;
        for writes in 1..8 {
            let place = Place::new();
            for number in 0..150 {
                place.put(&format!("a/{number}"), "x");
            }
            place.put("b/1", "x");
            let mut work = make(&place);
            place.journal().limit(usize::MAX, writes);
            let (result, _) = place.run_loosely(&place.disk(), &mut *work, &Conflicts::new(None));
            place.journal().limit(usize::MAX, usize::MAX);
            place.journal().recover().unwrap();
            failed += usize::from(result.is_err());
            if result.is_err() {
                assert_eq!(fails(&place, &place.disk(), &mut *work), [""; 0]);
            }
            assert!(is_done(&place), "{writes} writes");
        }
        assert!(failed > 0);
    }
}
