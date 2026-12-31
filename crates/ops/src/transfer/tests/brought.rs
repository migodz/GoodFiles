//! Names that this operation gave to items itself, and names that others take at the same time.

use super::waiting::{asking, beside, until};
use super::*;

/// Decides about the only open conflict, once there is one with a higher number than `last`.
fn decide_next(conflicts: &Conflicts, last: u32, resolution: Resolution) -> Conflict {
    until(&|| conflicts.open(1).iter().any(|open| open.id > last));
    let open = conflicts.open(9);
    assert_eq!(open.len(), 1);
    let decision = ConflictDecision {
        conflict: open[0].id,
        resolution,
    };
    conflicts.decide(&[decision], None).unwrap();
    open.into_iter().next().unwrap()
}

/// What another program puts there afterwards is not taken for something of this operation, which
/// would be kept.
#[test]
fn a_name_from_which_the_item_was_withdrawn_belongs_to_nobody() {
    // The copy cannot get its name, or is deleted again because the original cannot be.
    for named in [false, true] {
        let place = Place::new();
        place.put("a/x", "new");
        fs::create_dir(place.at("b")).unwrap();
        let conflicts = Conflicts::new(Some(Resolution::Replace)).agreed();
        let disk = if named {
            place.drives().keeping(place.at("a"))
        } else {
            place.drives().closed(place.at("b"))
        };
        let entries = vec![place.entry("a/x", "b/x")];
        let (outcome, _) = MOVE.run_again(&disk, &conflicts, entries, vec![]);
        assert_eq!(outcome.failures.len(), 1, "{named}");
        assert!(!place.has("b/x"), "{named}");
        place.put("b/x", "somebody else's");
        let left = outcome.failures.into_iter().map(|failure| failure.entry);
        let (outcome, _) =
            MOVE.run_again(&place.drives(), &conflicts.again(), left.collect(), vec![]);
        assert_eq!(codes(&outcome), [], "{named}");
        assert_eq!(place.files("b").len(), 1, "{named}");
        assert_eq!(place.text("b/x"), "new", "{named}");
    }
}

/// Nobody can say which of them "replace all" means.
#[test]
fn a_file_and_a_folder_with_the_same_name_are_asked_about() {
    for file_first in [true, false] {
        for (resolution, names) in [
            (Resolution::KeepBoth, ["x", "x (2)"]),
            (Resolution::Skip, ["x", "x"]),
        ] {
            let place = Place::new();
            place.put("a/one/x", "file");
            place.put("a/two/x/y", "in the folder");
            fs::create_dir(place.at("b")).unwrap();
            let mut entries = vec![place.entry("a/one/x", "b/x"), place.entry("a/two/x", "b/x")];
            if !file_first {
                entries.reverse();
            }
            let conflicts = Conflicts::new(Some(Resolution::Replace)).agreed();
            let disk = place.disk();
            let way = Way { workers: 1, ..COPY };
            let (outcome, _) = beside(&disk, way, entries, &conflicts, |_, _| {
                decide_next(&conflicts, 0, resolution);
            });
            assert_eq!(codes(&outcome), []);
            let there = |name: &str| fs::exists(place.at("b").join(name)).unwrap();
            assert!(names.iter().all(|name| there(name)), "{file_first}");
            let count = fs::read_dir(place.at("b")).unwrap().count();
            assert_eq!(count == 2, names[0] != names[1], "{file_first}");
            assert!(place.files("bin").is_empty());
        }
    }
}

/// Another program saves the file whenever the user has just decided to replace it.
#[test]
fn a_file_that_changes_again_and_again_is_asked_about_every_time() {
    const TIMES: usize = 6;
    for way in [COPY, MOVE] {
        let place = Arc::new(Place::new());
        place.put("a/x", "new");
        place.put("b/x", "old");
        let (there, count) = (place.clone(), AtomicUsize::new(0));
        let disk = place.drives().after_copy(move |_, _| {
            let time = count.fetch_add(1, Ordering::Relaxed) + 1;
            if time <= TIMES {
                there.put("b/x", &format!("old{}", "!".repeat(time)));
            }
        });
        let conflicts = asking();
        let entries = vec![place.entry("a/x", "b/x")];
        let (outcome, _) = beside(&disk, way, entries, &conflicts, |_, _| {
            let mut last = 0;
            for time in 0..=TIMES {
                let open = decide_next(&conflicts, last, Resolution::Replace);
                // It is always the latest one that the user sees.
                assert_eq!(open.existing.size, Some((3 + time) as f64));
                last = open.id;
            }
        });
        assert_eq!(codes(&outcome), []);
        assert_eq!(place.text("b/x"), "new");
        let bin = place.files("bin");
        assert_eq!(bin.len(), 1, "only what was seen last was replaced");
        assert_eq!(bin[0].1, "old!!!!!!");
        no_temporary_files(&place);
    }
}

/// A decision for all keeps both of two sources with the same name. One about these two does not
/// have to, also where nothing can be kept.
#[test]
fn a_source_replaces_another_one_when_the_user_says_so() {
    for way in [COPY, MOVE] {
        for drives in [false, true] {
            for bin in [true, false] {
                let place = Place::new();
                place.put("a/one/x", "first");
                place.put("a/two/x", "second");
                fs::create_dir(place.at("b")).unwrap();
                let disk = if drives { place.drives() } else { place.disk() };
                let disk = disk.with_bin(bin.then(|| place.at("bin")));
                let entries = vec![place.entry("a/one/x", "b/x"), place.entry("a/two/x", "b/x")];
                let conflicts = asking();
                let way = Way { workers: 1, ..way };
                let (outcome, _) = beside(&disk, way, entries, &conflicts, |_, _| {
                    let open = decide_next(&conflicts, 0, Resolution::Replace);
                    assert_eq!(open.replaced_is_kept, bin);
                });
                let what = format!("{:?} {drives} {bin}", way.mode);
                assert_eq!(codes(&outcome), [], "{what}");
                assert_eq!(place.files("b").len(), 1, "{what}");
                assert_eq!(place.text("b/x"), "second", "{what}");
                let kept = place.files("bin");
                assert_eq!(kept.len(), usize::from(bin), "{what}");
                assert!(kept.iter().all(|(_, text)| text == "first"), "{what}");
            }
        }
    }
}
