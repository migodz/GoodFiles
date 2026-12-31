//! Which file an original belongs to after others have changed, moved or deleted it.

use super::*;
use gf_contracts::ops::{ItemsChanged, PathChange, RestoredItem};
use gf_contracts::{TaskId, path_text};

fn nothing() -> ItemsChanged {
    ItemsChanged {
        task: TaskId(1),
        started_ms: 0,
        destination: None,
        created: vec![],
        moved: vec![],
        restored: vec![],
        removed: vec![],
    }
}

fn now() -> i64 {
    let now = std::time::SystemTime::now();
    let since = now.duration_since(std::time::UNIX_EPOCH).unwrap();
    since.as_millis().try_into().unwrap()
}

/// Moves files as `ops` does, and tells about it.
fn move_all(scratch: &Scratch, moves: &[(&Path, &Path)], removed: &[&Path]) {
    let between = |number: usize| scratch.folder.join(format!("between-{number}"));
    for path in removed {
        std::fs::remove_file(path).unwrap();
    }
    for (number, (from, _)) in moves.iter().enumerate() {
        std::fs::rename(from, between(number)).unwrap();
    }
    for (number, (_, to)) in moves.iter().enumerate() {
        std::fs::rename(between(number), to).unwrap();
    }
    let change = |&(from, to): &(&Path, &Path)| PathChange {
        from: path_text(from),
        to: path_text(to),
    };
    scratch.saver.originals.follow(&ItemsChanged {
        moved: moves.iter().map(change).collect(),
        removed: removed.iter().map(path_text).collect(),
        ..nothing()
    });
}

/// An edited picture that another program has changed since, so that only its path is known.
fn changed(scratch: &Scratch, name: &str) -> PathBuf {
    let path = scratch.write(name, &photo(name));
    scratch.turn(&path).unwrap();
    std::fs::write(&path, photo("changed since")).unwrap();
    assert!(scratch.edited(&path).unwrap().edit.is_none());
    path
}

/// The tags of the photos that can be saved as copies.
fn originals(scratch: &Scratch, path: &Path) -> Vec<String> {
    let copies = scratch
        .save(
            path,
            &Work::Restore {
                as_copy: true,
                version: None,
            },
        )
        .unwrap();
    let read = |copy: &PathBuf| {
        let contents = std::fs::read(copy).unwrap();
        std::fs::remove_file(copy).unwrap();
        let tag = contents.strip_prefix(&photo("")[..]).unwrap();
        String::from_utf8(tag.to_owned()).unwrap()
    };
    copies.paths.iter().map(read).collect()
}

#[test]
fn a_program_that_saves_by_replacing_the_file_keeps_its_original() {
    let scratch = Scratch::new("replaced");
    let path = scratch.write("a.jpg", &photo("one"));
    scratch.turn(&path).unwrap();
    // As most programs save.
    let new = scratch.write("a.jpg.new", &photo("two"));
    std::fs::rename(&new, &path).unwrap();
    let edited = scratch.edited(&path).unwrap();
    assert_eq!(edited.edit, None);
    assert_eq!((edited.width, edited.height), (200, 300));
    assert_eq!(code(scratch.restore(&path)), ErrorCode::Changed);
    assert_eq!(std::fs::read(&path).unwrap(), photo("two"));
    assert_eq!(originals(&scratch, &path), ["one"]);

    // Also by another run, and with an edit in between.
    let scratch = scratch.again();
    scratch.turn(&path).unwrap();
    assert_eq!(originals(&scratch, &path), ["two", "one"]);
    let new = scratch.write("a.jpg.new", &photo("three"));
    std::fs::rename(&new, &path).unwrap();
    assert_eq!(scratch.edited(&path).unwrap().edit, None);
    assert_eq!(originals(&scratch, &path), ["two", "one"]);
    // The original itself, from a backup of the user, is not an edited picture.
    std::fs::write(&path, photo("two")).unwrap();
    scratch.turn(&path).unwrap();
    assert_eq!(originals(&scratch, &path), ["two", "one"]);
}

#[test]
fn an_original_follows_a_file_that_is_moved_or_renamed_here() {
    let scratch = Scratch::new("followed");
    let path = changed(&scratch, "a.jpg");
    let renamed = scratch.path("b.jpg");
    move_all(&scratch, &[(&path, &renamed)], &[]);
    assert_eq!(originals(&scratch, &renamed), ["a.jpg"]);
    // What comes to its old place is another file.
    scratch.write("a.jpg", &photo("another"));
    assert!(scratch.edited(&path).is_none());

    // With its folder, but not with one whose name only begins the same.
    let (folder, longer) = (scratch.path("trip"), scratch.path("trip 2"));
    for folder in [&folder, &longer] {
        std::fs::create_dir(folder).unwrap();
    }
    let inside = changed(&scratch, "trip/c.jpg");
    let beside = changed(&scratch, "trip 2/c.jpg");
    let moved = scratch.path("journey");
    move_all(&scratch, &[(&folder, &moved)], &[]);
    assert_eq!(originals(&scratch, &moved.join("c.jpg")), ["trip/c.jpg"]);
    assert_eq!(originals(&scratch, &beside), ["trip 2/c.jpg"]);
    std::fs::create_dir(&folder).unwrap();
    scratch.write("trip/c.jpg", &photo("another"));
    assert!(scratch.edited(&inside).is_none());

    // Two that exchange their names, and one that takes the place of another.
    let (one, two) = (changed(&scratch, "1.jpg"), changed(&scratch, "2.jpg"));
    move_all(&scratch, &[(&one, &two), (&two, &one)], &[]);
    assert_eq!(originals(&scratch, &one), ["2.jpg"]);
    assert_eq!(originals(&scratch, &two), ["1.jpg"]);
    move_all(&scratch, &[(&one, &two)], &[&two]);
    assert_eq!(originals(&scratch, &two), ["2.jpg"]);
    // An edited one is found by its contents, wherever others have moved it.
    let edited = scratch.write("3.jpg", &photo("3.jpg"));
    scratch.turn(&edited).unwrap();
    let elsewhere = scratch.path("4.jpg");
    std::fs::rename(&edited, &elsewhere).unwrap();
    assert_eq!(scratch.edit_of(&elsewhere), Some(turned(1)));
    std::fs::write(&elsewhere, photo("later")).unwrap();
    assert_eq!(originals(&scratch, &elsewhere), ["3.jpg"]);
}

#[test]
fn another_file_in_the_same_place_is_never_overwritten_with_the_original() {
    let scratch = Scratch::new("place");
    let path = scratch.write("a.jpg", &photo("one"));
    scratch.turn(&path).unwrap();
    // Nobody has told that the edited one was moved away, so it could be the same picture,
    // changed by another program. The original can only be saved beside it.
    std::fs::rename(&path, scratch.path("away.jpg")).unwrap();
    scratch.write("a.jpg", &photo("another"));
    assert_eq!(scratch.edited(&path).unwrap().edit, None);
    assert_eq!(code(scratch.restore(&path)), ErrorCode::Changed);
    assert_eq!(std::fs::read(&path).unwrap(), photo("another"));
    assert_eq!(originals(&scratch, &path), ["one"]);
    assert_eq!(scratch.edit_of(&scratch.path("away.jpg")), Some(turned(1)));

    // It is known to be deleted: what comes next is another file.
    let path = changed(&scratch, "b.jpg");
    move_all(&scratch, &[], &[&path]);
    scratch.write("b.jpg", &photo("another"));
    assert!(scratch.edited(&path).is_none());
    std::fs::remove_file(&path).unwrap();
    // Until it comes back from the recycle bin, here to another place.
    let back = scratch.write("back.jpg", &photo("changed since"));
    scratch.saver.originals.follow(&ItemsChanged {
        restored: vec![RestoredItem {
            from: path_text(&path),
            to: path_text(&back),
            deleted_ms: None,
        }],
        ..nothing()
    });
    assert_eq!(originals(&scratch, &back), ["b.jpg"]);
    assert!(scratch.edited(&scratch.write("b.jpg", b"third")).is_none());
}

#[test]
fn other_names_of_the_same_file_keep_what_they_have() {
    let scratch = Scratch::new("hard links");
    let path = scratch.write("a.jpg", &photo("one"));
    let other = scratch.path("b.jpg");
    std::fs::hard_link(&path, &other).unwrap();
    // The new picture gets a file of its own, and the other name keeps the old one.
    let saved = scratch.turn(&path).unwrap();
    assert_eq!(std::fs::read(&other).unwrap(), photo("one"));
    assert!(scratch.edited(&other).is_none());
    assert_eq!(scratch.edit_of(&path), Some(turned(1)));
    scratch.undo(&saved).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), photo("one"));

    // Another name for the edited one belongs to the same original.
    scratch.turn(&path).unwrap();
    let link = scratch.path("c.jpg");
    std::fs::hard_link(&path, &link).unwrap();
    assert_eq!(scratch.edit_of(&link), Some(turned(1)));
    let edited = std::fs::read(&path).unwrap();
    scratch.restore(&link).unwrap();
    assert_eq!(std::fs::read(&link).unwrap(), photo("one"));
    assert_eq!(std::fs::read(&path).unwrap(), edited);
    assert_eq!(scratch.edit_of(&path), Some(turned(1)));

    // Written to under one of two names that both were seen: both know the original.
    let second = scratch.path("d.jpg");
    std::fs::hard_link(&path, &second).unwrap();
    assert_eq!(scratch.edit_of(&second), Some(turned(1)));
    std::fs::write(&second, photo("two")).unwrap();
    for path in [&path, &second] {
        assert_eq!(scratch.edited(path).unwrap().edit, None);
        assert_eq!(originals(&scratch, path), ["one"]);
    }
}

#[test]
fn copies_that_are_made_here_need_the_original_too() {
    let scratch = Scratch::new("copied");
    let path = scratch.write("a.jpg", &photo("one"));
    scratch.turn(&path).unwrap();
    let folder = scratch.path("copies");
    std::fs::create_dir_all(folder.join("deep")).unwrap();
    let copy = folder.join("deep").join("b.jpg");
    std::fs::copy(&path, &copy).unwrap();
    // Of the same length, but another file.
    let mut other = std::fs::read(&path).unwrap();
    other[4000] ^= 1;
    let other = scratch.write("copies/other.jpg", &other);
    let kept = &scratch.saver.originals;
    kept.follow(&ItemsChanged {
        created: vec![path_text(&folder), path_text(scratch.path("gone"))],
        ..nothing()
    });
    kept.look_at_new(&CancelToken::new());
    // Nobody has shown the copy before another program changes it.
    for path in [&copy, &other] {
        std::fs::write(path, photo("two")).unwrap();
    }
    assert_eq!(originals(&scratch, &copy), ["one"]);
    assert!(scratch.edited(&other).is_none());
}

#[test]
fn of_several_files_deleted_at_one_place_the_right_one_comes_back() {
    let scratch = Scratch::new("which one");
    let mut times = vec![];
    for tag in ["first", "second"] {
        let path = scratch.write("a.jpg", &photo(tag));
        scratch.turn(&path).unwrap();
        std::fs::write(&path, photo("changed since")).unwrap();
        times.push(now());
        move_all(&scratch, &[], &[&path]);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let restore = |time: i64, name: &str| {
        let to = scratch.write(name, &photo("changed since"));
        scratch.saver.originals.follow(&ItemsChanged {
            restored: vec![RestoredItem {
                from: path_text(scratch.path("a.jpg")),
                to: path_text(&to),
                deleted_ms: Some(time),
            }],
            ..nothing()
        });
        originals(&scratch, &to)
    };
    assert_eq!(restore(times[0], "b.jpg"), ["first"]);
    assert_eq!(restore(times[1], "c.jpg"), ["second"]);
}
