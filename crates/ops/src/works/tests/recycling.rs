//! What needs a recycle bin, attributes of the test disk, or a fault at a certain step.

use super::*;

const READ_ONLY: u32 = 1;

#[test]
fn recycling_records_every_place_and_reports_what_stays() {
    let place = Place::new();
    let items: Vec<PathBuf> = (0..150)
        .map(|n| place.put(&format!("a/{n}"), "x"))
        .chain([place.at("a/gone")])
        .collect();
    let mut work = Recycle::new(items);
    let (errors, _) = place.run(&mut work);
    assert_eq!(codes(&errors), [ErrorCode::NotFound]);
    let effects = place.effects();
    assert_eq!(effects.len(), 150);
    for effect in effects {
        assert!(matches!(effect, Effect::Recycled { bin, .. } if bin.exists()));
    }
    // Inside another item, and twice.
    let items = ["a", "a/x", "a", "b"].map(|item| place.at(item));
    assert_eq!(outermost(items.into()), [place.at("a"), place.at("b")]);

    let file = place.put("file", "x");
    let disk = place.disk().with_bin(None);
    let mut work = Recycle::new(vec![file]);
    let (result, _) = place.run_on(&disk, &mut work, &Conflicts::new(None));
    assert_eq!(codes(&result.unwrap()), [ErrorCode::NoRecycleBin]);
    assert!(place.has("file"));
}

#[test]
fn restoring_creates_missing_folders_and_asks_about_taken_names() {
    let place = Place::new();
    place.put("bin/0-gone%deep%x.txt", "x");
    place.put("bin/1-folder%inner.txt", "inner");
    place.put("bin/2-folder/outer.txt", "outer");
    place.put("bin/3-taken.txt", "restored");
    place.put("taken.txt", "present");
    let places = fs::read_dir(place.at("bin")).unwrap();
    let places: Vec<PathBuf> = places.map(|entry| entry.unwrap().path()).collect();
    let mut work = Restore::of(places, original);
    let conflicts = Conflicts::new(None);
    let ((result, notes), asked) = std::thread::scope(|scope| {
        let answer = scope.spawn(|| {
            loop {
                if let [conflict] = &*conflicts.open(10) {
                    let decision = ConflictDecision {
                        conflict: conflict.id,
                        resolution: Resolution::KeepBoth,
                    };
                    conflicts.decide(&[decision], None).unwrap();
                    return conflict.incoming.path.clone();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let done = place.run_on(&place.disk(), &mut work, &conflicts);
        (done, answer.join().unwrap())
    });
    assert_eq!(result.unwrap(), []);
    assert_eq!(asked, shown(&place.at("taken.txt")));
    assert_eq!(place.text("gone/deep/x.txt"), "x");
    assert_eq!(place.text("folder/outer.txt"), "outer");
    assert_eq!(place.text("folder/inner.txt"), "inner");
    assert_eq!(place.text("taken (2).txt"), "restored");
    assert!(place.tree("bin").is_empty());
    let shown = lock(&notes.current);
    assert!(shown.iter().all(|path| !path.starts_with(place.at("bin"))));
    // The new folders go with what is in them when this is undone.
    let created = |path: &str| {
        let path = place.at(path);
        let is = |effect: &Effect| matches!(effect, Effect::Created { path: p, .. } if *p == path);
        place.effects().iter().any(is)
    };
    assert!(created("gone") && created("gone/deep") && !created("bin"));
}

#[test]
fn attributes_change_where_they_differ_and_are_recorded() {
    let place = Place::new();
    for n in 0..(GROUP + 10) {
        place.put(&format!("a/{}/{n}", n % 7), "x");
    }
    let read_only = |path: &str| is_read_only(&place.at(path));
    let set = |on| SetAttributes::new(vec![place.at("a")], Some(on), None, true);
    assert_eq!(place.run(&mut set(true)).0, []);
    assert_eq!(place.effects().len(), GROUP + 10);
    assert!(read_only("a/3/3") && !read_only("a/3"));
    place.put("a/new", "x");
    assert_eq!(place.run(&mut set(true)).0, []);
    assert!(matches!(
        place.effects()[..],
        [Effect::Attributes {
            before,
            after,
            ..
        }] if after == before | READ_ONLY && after != before
    ));
    assert_eq!(place.run(&mut set(false)).0, []);
    assert!(!read_only("a/3/3") && !read_only("a/new"));
}
