//! What an operation reports in parts, and what is back after it was deleted: several items can
//! have been deleted at one path. No files are needed for this.

use super::*;

const MINUTE: i64 = 60_000;

impl Test {
    /// GoodFiles has deleted this, and has reported it at `at_ms`.
    fn deleted(&self, path: &str, at_ms: i64) {
        let now = now_ms();
        self.happens(&[], &[], &[path]);
        self.settle();
        for table in following::TABLES {
            self.set(&format!(
                "UPDATE {table} SET removed_ms = {at_ms} WHERE removed_ms >= {now}"
            ));
        }
    }

    fn brings(&self, from: &str, to: &str, deleted_ms: i64) {
        self.brings_back(&[(from, to, Some(deleted_ms))], &[], &[]);
    }
}

fn is_noted(test: &Test, path: &str, note: Option<&str>) {
    assert_eq!(test.noted(path).as_deref(), note, "{path}");
}

/// A library in which three files with the notes 1 to 3 were deleted at one path, and when.
fn deleted_three(name: &str) -> (Test, [i64; 3]) {
    let test = Test::new(name);
    let now = now_ms();
    let times = [now - 60 * MINUTE, now - 30 * MINUTE, now - 29 * MINUTE];
    for (note, at_ms) in ["1", "2", "3"].into_iter().zip(times) {
        test.note(r"D:\a", note);
        test.deleted(r"D:\a", at_ms);
    }
    (test, times)
}

#[test]
fn the_time_tells_which_of_several_deleted_files_is_back() {
    let (test, times) = deleted_three("which");
    // The recycle bin has the time of the deletion, and it was reported a little later.
    test.brings(r"D:\a", r"D:\a", times[1] - 4000);
    is_noted(&test, r"D:\a", Some("2"));
    test.brings(r"D:\a", r"E:\a (2)", times[0] + 1000);
    is_noted(&test, r"E:\a (2)", Some("1"));
    is_noted(&test, r"D:\a", Some("2"));
    test.restores(&[(r"D:\a", r"D:\a (3)")], &[]);
    is_noted(&test, r"D:\a (3)", Some("3"));
}

#[test]
fn several_files_that_were_deleted_at_one_path_are_back_at_once() {
    let (test, times) = deleted_three("at-once-back");
    let back = [
        (r"D:\a", r"D:\a (3)", None),
        (r"D:\a", r"D:\a (2)", Some(times[2])),
        (r"D:\a", r"D:\a", Some(times[0])),
    ];
    test.brings_back(&back, &[], &[]);
    is_noted(&test, r"D:\a", Some("1"));
    is_noted(&test, r"D:\a (2)", Some("3"));
    is_noted(&test, r"D:\a (3)", Some("2"));
}

/// Within a few seconds the nearest time counts, and each file is back only once.
#[test]
fn files_that_were_deleted_shortly_after_each_other_are_told_apart() {
    let test = Test::new("shortly");
    let at_ms = now_ms() - MINUTE;
    for (note, at_ms) in [("1", at_ms), ("2", at_ms + 2000)] {
        test.note(r"D:\a", note);
        test.deleted(r"D:\a", at_ms);
    }
    let back = [
        (r"D:\a", r"D:\3", Some(at_ms + 4000)),
        (r"D:\a", r"D:\2", Some(at_ms + 1900)),
        (r"D:\a", r"D:\1", Some(at_ms - 100)),
    ];
    test.brings_back(&back, &[], &[]);
    is_noted(&test, r"D:\1", Some("1"));
    is_noted(&test, r"D:\2", Some("2"));
    is_noted(&test, r"D:\3", None);
}

#[test]
fn a_restored_file_that_nothing_was_stored_for_has_no_note() {
    let (test, times) = deleted_three("unknown-back");
    test.brings(r"D:\a", r"D:\a", times[0] + 10 * MINUTE);
    is_noted(&test, r"D:\a", None);
    // Nothing is lost by that.
    test.brings(r"D:\a", r"D:\a", times[0]);
    is_noted(&test, r"D:\a", Some("1"));
}

#[test]
fn what_was_deleted_in_a_folder_before_it_does_not_come_back_with_it() {
    let test = Test::new("before-folder");
    test.define(&["a"]);
    let at_ms = now_ms() - 10 * MINUTE;
    for path in [r"D:\F", r"D:\F\gone", r"D:\F\left", r"D:\F\in\gone"] {
        test.note(path, path);
        test.assign(path, "a");
    }
    test.set_favorites(&[r"D:\F\gone", r"D:\F\in"]);
    test.deleted(r"D:\F\gone", at_ms - MINUTE);
    // This is not known from the time of the folder alone.
    test.deleted(r"D:\F\in\gone", at_ms - 3000);
    test.deleted(r"D:\F", at_ms);

    test.brings(r"D:\F", r"E:\G", at_ms - 500);
    assert_eq!(test.tagged("a"), [r"E:\G", r"E:\G\left"]);
    assert_eq!(test.favorites(), [r"E:\G\in"]);
    // Later on their own.
    test.brings(r"D:\F\gone", r"E:\G\gone", at_ms - MINUTE);
    is_noted(&test, r"E:\G\gone", Some(r"D:\F\gone"));
    assert_eq!(test.favorites(), [r"E:\G\gone", r"E:\G\in"]);
    test.brings(r"D:\F\in\gone", r"E:\G\in\gone", at_ms - 3000);
    is_noted(&test, r"E:\G\in\gone", Some(r"D:\F\in\gone"));
}

#[test]
fn of_two_folders_that_were_deleted_at_one_path_the_right_one_is_back() {
    let test = Test::new("two-folders");
    let at_ms = now_ms() - 10 * MINUTE;
    for (i, name) in ["one", "two"].into_iter().enumerate() {
        let at_ms = at_ms + i as i64 * MINUTE;
        test.note(&format!(r"D:\F\{name}"), name);
        test.note(r"D:\F\both", name);
        test.deleted(r"D:\F", at_ms);
    }
    test.brings(r"D:\F", r"D:\F", at_ms);
    is_noted(&test, r"D:\F\one", Some("one"));
    is_noted(&test, r"D:\F\both", Some("one"));
    is_noted(&test, r"D:\F\two", None);
    test.brings(r"D:\F", r"D:\F (2)", at_ms + MINUTE);
    is_noted(&test, r"D:\F (2)\two", Some("two"));
    is_noted(&test, r"D:\F (2)\both", Some("two"));
}

/// A folder is created again, and of its files some come from the recycle bin.
#[test]
fn single_files_in_a_restored_folder_have_their_own_time() {
    let test = Test::new("own-time");
    let at_ms = now_ms() - 10 * MINUTE;
    for (note, at_ms) in [("1", at_ms), ("2", at_ms + MINUTE)] {
        test.note(r"D:\F\a", note);
        test.deleted(r"D:\F\a", at_ms);
    }
    test.note(r"D:\F", "folder");
    test.deleted(r"D:\F", at_ms + 2 * MINUTE);
    let back = [
        (r"D:\F", r"D:\F", None),
        (r"D:\F\a", r"D:\F\a", Some(at_ms)),
    ];
    test.brings_back(&back, &[], &[]);
    is_noted(&test, r"D:\F", Some("folder"));
    is_noted(&test, r"D:\F\a", Some("1"));
}

/// The move of a folder that is stopped and goes on, or merges with another folder.
#[test]
fn a_folder_that_moves_in_parts_takes_everything_along() {
    let test = Test::new("in-parts");
    test.define(&["a"]);
    let inside = ["1", r"in\2", r"in\3", "4"];
    for name in inside {
        let path = format!(r"D:\F\{name}");
        test.note(&path, name);
        test.assign(&path, "a");
    }
    test.set_favorites(&[r"D:\F\in", r"D:\F\4"]);
    test.note(r"E:\F\there", "there");
    let moves = |names: &[&str], removed: &[&str]| {
        let path = |drive: &str, name: &&str| format!(r"{drive}:\F\{name}");
        let paths = names.iter().map(|name| (path("D", name), path("E", name)));
        let paths: Vec<_> = paths.collect();
        let moved: Vec<_> = paths.iter().map(|(a, b)| (&a[..], &b[..])).collect();
        test.happens(&[], &moved, removed);
    };
    // It was stopped in the middle.
    moves(&["1", r"in\2"], &[]);
    let tagged = [r"D:\F\4", r"D:\F\in\3", r"E:\F\1", r"E:\F\in\2"];
    assert_eq!(test.tagged("a"), tagged);
    // What is written meanwhile is for what has arrived.
    test.note(r"E:\F\1", "new");
    moves(&[r"in\3"], &[r"D:\F\in"]);
    moves(&["4"], &[r"D:\F"]);
    let tagged = [r"E:\F\1", r"E:\F\4", r"E:\F\in\2", r"E:\F\in\3"];
    assert_eq!(test.tagged("a"), tagged);
    is_noted(&test, r"E:\F\1", Some("new"));
    is_noted(&test, r"E:\F\in\3", Some(r"in\3"));
    is_noted(&test, r"E:\F\there", Some("there"));
    assert!(test.favorites().contains(&r"E:\F\4".to_owned()));
}

/// A folder from another drive replaces one, which goes long before the other has arrived.
#[test]
fn what_is_written_while_a_folder_is_being_replaced_is_for_the_new_one() {
    for (name, in_parts) in [("replaced-whole", false), ("replaced-in-parts", true)] {
        let test = Test::new(name);
        test.define(&["old", "own", "new"]);
        for file in ["1", "2", "3"] {
            test.note(&format!(r"E:\F\{file}"), "old");
            test.assign(&format!(r"E:\F\{file}"), "old");
        }
        test.note(r"E:\F", "old");
        test.note(r"D:\F\1", "own");
        test.assign(r"D:\F\1", "own");
        std::thread::sleep(Duration::from_millis(5));
        let started_ms = now_ms();
        std::thread::sleep(Duration::from_millis(5));
        // For the file that goes, although it has already begun.
        test.note(r"E:\F\3", "late");
        test.happens_since(started_ms, &[], &[], &[r"E:\F"]);
        for path in [r"E:\F", r"E:\F\1", r"E:\F\2", r"E:\F\3"] {
            is_noted(&test, path, None);
        }
        test.settle();
        test.note(r"E:\F\1", "new");
        for path in [r"E:\F\1", r"E:\F\2"] {
            test.assign(path, "new");
        }
        test.note(r"E:\F", "new folder");
        if in_parts {
            let moves = [(r"D:\F\1", r"E:\F\1"), (r"D:\F\2", r"E:\F\2")];
            test.happens_since(started_ms, &[], &moves, &[]);
            test.happens_since(started_ms, &[], &[], &[r"D:\F"]);
        } else {
            test.happens_since(started_ms, &[], &[(r"D:\F", r"E:\F")], &[]);
        }
        let record = test.record(r"E:\F\1").unwrap();
        assert_eq!(record.note.as_deref(), Some("new"));
        assert_eq!(record.tags, ["own", "new"]);
        let record = test.record(r"E:\F\2").unwrap();
        assert!(record.note.is_none() && record.tags == ["new"]);
        is_noted(&test, r"E:\F", Some("new folder"));
        is_noted(&test, r"E:\F\3", None);
        assert!(test.tagged("old").is_empty());
        test.look();
        assert_eq!(test.tagged("new"), [r"E:\F\1", r"E:\F\2"]);
    }
}

/// The time that the recycle bin has can be wrong, for example after the clock was set.
#[test]
fn a_file_with_another_time_is_recognised_by_its_number() {
    let test = Test::new("other-time");
    let (path, bin) = (test.known("a.txt"), test.at("bin"));
    fs::rename(&path, &bin).unwrap();
    test.happens(&[], &[], &[&path]);
    test.settle();
    fs::rename(&bin, &path).unwrap();
    test.brings(&path, &path, now_ms() - 60 * MINUTE);
    test.settle();
    is_noted(&test, &path, Some("a.txt"));
}

/// The operation has made the folder on the other drive itself, and the source is deleted at the
/// end.
#[test]
fn a_folder_that_has_moved_in_parts_joins_what_has_arrived() {
    // Whether it went on at once or was tried again later.
    for (name, again) in [("parts-at-once", false), ("parts-again", true)] {
        let test = Test::new(name);
        test.define(&["a", "b", "c"]);
        for (path, tag) in [
            (r"D:\S", "a"),
            (r"D:\S\1", "a"),
            (r"D:\S\in\2", "b"),
            (r"D:\S\left", "c"),
            (r"D:\S\twice", "a"),
        ] {
            test.note(path, path);
            test.assign(path, tag);
        }
        test.ask::<SetView>(SetFolderView {
            path: r"D:\S".into(),
            view: json!({ "sort": "size" }),
        })
        .unwrap();
        test.set_favorites(&[r"D:\S\1", r"D:\S", r"D:\S\in"]);
        let started_ms = now_ms();
        let arrived = [r"1", r"in\2", "twice"].map(|name| {
            let path = |drive: &str| format!(r"{drive}\S\{name}");
            (path("D:"), path(r"E:\T"))
        });
        let moves: Vec<_> = arrived.iter().map(|(a, b)| (&a[..], &b[..])).collect();
        test.happens_since(started_ms, &[], &moves, &[]);
        // Of what has arrived, one item had nothing before.
        test.note(r"E:\T\S\new", "new");
        test.assign(r"E:\T\S\in", "c");
        // From a window that still shows the old folder.
        test.assign(r"D:\S\twice", "b");
        test.settle();
        std::thread::sleep(Duration::from_millis(5));
        let started_ms = if again { now_ms() } else { started_ms };
        test.happens_since(started_ms, &[], &[(r"D:\S", r"E:\T\S")], &[]);
        for _ in 0..2 {
            let record = test.record(r"E:\T\S").unwrap();
            assert_eq!(record.note.as_deref(), Some(r"D:\S"));
            assert_eq!(record.tags, ["a"]);
            assert_eq!(record.view, Some(json!({ "sort": "size" })));
            for (name, note, tags) in [
                ("1", Some(r"D:\S\1"), &["a"][..]),
                (r"in\2", Some(r"D:\S\in\2"), &["b"]),
                ("left", Some(r"D:\S\left"), &["c"]),
                ("twice", Some(r"D:\S\twice"), &["a", "b"]),
                ("new", Some("new"), &[]),
                ("in", None, &["c"]),
            ] {
                let record = test.record(&format!(r"E:\T\S\{name}")).unwrap();
                assert_eq!(record.note.as_deref(), note, "{name}");
                assert_eq!(record.tags, tags, "{name}");
            }
            assert_eq!(
                test.favorites(),
                [r"E:\T\S\1", r"E:\T\S", r"E:\T\S\in"],
                "{name}"
            );
            let left = r"SELECT count(*) FROM items WHERE key LIKE 'D:%' OR removed_ms NOTNULL";
            assert_eq!(test.number(left), 0);
            test.look();
        }

        // In place of another folder, nothing of that one stays.
        test.note(r"D:\R\1", "of the new one");
        test.happens(&[], &[(r"D:\R", r"E:\T\S")], &[r"E:\T\S"]);
        is_noted(&test, r"E:\T\S\1", Some("of the new one"));
        for path in [r"E:\T\S", r"E:\T\S\new", r"E:\T\S\left"] {
            assert!(test.record(path).is_none(), "{path}");
        }
        assert_eq!(test.favorites(), [r"E:\T\S"]);
    }
}

/// What was written about the folder that the operation has made joins what the source had.
#[test]
fn a_note_on_a_folder_that_moves_in_parts_stays() {
    let test = Test::new("parts-noted");
    test.define(&["a", "b"]);
    test.assign(r"D:\S", "a");
    test.note(r"D:\S", "source");
    test.note(r"D:\S\1", "1");
    test.happens(&[], &[(r"D:\S\1", r"E:\S\1")], &[]);
    std::thread::sleep(Duration::from_millis(5));
    test.assign(r"E:\S", "b");
    test.note(r"E:\S", "target");
    std::thread::sleep(Duration::from_millis(5));
    test.happens(&[], &[(r"D:\S", r"E:\S")], &[]);
    let record = test.record(r"E:\S").unwrap();
    assert_eq!(record.note.as_deref(), Some("target"));
    assert_eq!(record.tags, ["a", "b"]);
    is_noted(&test, r"E:\S\1", Some("1"));
}

/// On the same drive the files have numbers. The new folder has another one than the source.
#[test]
fn what_has_arrived_in_parts_is_followed_from_there() {
    let test = Test::new("parts-files");
    test.define(&["a"]);
    let (one, two) = (test.known("S/1"), test.known("S/2"));
    let (from, to) = (test.at("S"), test.at("T/S"));
    test.note(&from, "folder");
    test.settle();
    fs::create_dir_all(&to).unwrap();
    fs::rename(&one, test.at("T/S/1")).unwrap();
    test.happens(&[], &[(&one, &test.at("T/S/1"))], &[]);
    test.look();
    // A window still shows this one, which is another file by now.
    test.file("S/1");
    test.assign(&one, "a");
    test.assign(&to, "a");
    test.settle();
    test.delete(&one);
    fs::rename(&two, test.at("T/S/2")).unwrap();
    test.happens(&[], &[(&two, &test.at("T/S/2"))], &[]);
    fs::remove_dir(&from).unwrap();
    test.happens(&[], &[(&from, &to)], &[]);
    let check = |folder: &str| {
        let at = |name: &str| test.at(&format!("{folder}{name}"));
        is_noted(&test, &at(""), Some("folder"));
        is_noted(&test, &at("/1"), Some("S/1"));
        is_noted(&test, &at("/2"), Some("S/2"));
        // Windows writes the separators in its own way.
        let tagged = test.tagged("a").into_iter().map(|path| paths::key(&path));
        assert!(tagged.eq([at(""), at("/1")].map(|path| paths::key(&path))));
    };
    check("T/S");
    test.look();
    check("T/S");
    fs::rename(&to, test.at("T/U")).unwrap();
    test.look();
    check("T/U");
}

/// Nobody writes `target_ms` yet, but it must not be lost until then.
#[test]
fn two_recent_folders_that_become_one_keep_what_is_known_about_both() {
    for known in [["1", "NULL"], ["NULL", "1"], ["1", "0"]] {
        let test = Test::new("recent-parts");
        test.file("S/1");
        test.file("T/S/2");
        let folders = [test.at("S"), test.at("T/S")];
        for (path, target_ms) in folders.iter().zip(known) {
            test.open(&[path]);
            test.set(&format!(
                "UPDATE recent SET target_ms = {target_ms} WHERE path = '{path}'"
            ));
        }
        test.happens(&[], &[(&folders[0], &folders[1])], &[]);
        assert_eq!(test.recent(), [folders[1].as_str()]);
        let both = "SELECT count(*) FROM recent WHERE target_ms = 1 AND score > 1.5";
        assert_eq!(test.number(both), 1, "{known:?}");
    }
}

/// Another application has deleted what was at the target, and nobody has noticed yet.
#[test]
fn a_folder_that_moves_keeps_its_notes_where_another_one_was() {
    let test = Test::new("stale-target");
    let (from, to) = (test.at("S"), test.at("T/S"));
    test.known("S/1");
    test.note(&from, "folder");
    let old = [test.known("T/S/1"), test.known("T/S/2")];
    test.note(&to, "old");
    test.settle();
    fs::create_dir(test.at("$RECYCLE.BIN")).unwrap();
    fs::rename(&to, test.at("$RECYCLE.BIN/$R1")).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    test.note(&test.at("S/1"), "own");
    test.note(&from, "own");
    test.settle();
    fs::rename(&from, &to).unwrap();
    test.happens(&[], &[(&from, &to)], &[]);
    for _ in 0..2 {
        is_noted(&test, &to, Some("own"));
        is_noted(&test, &old[0], Some("own"));
        test.look();
    }
    // Nothing is there.
    assert_eq!(test.number(MISSING), 1);
}
