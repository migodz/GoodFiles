//! How what is stored follows files that are moved, replaced, deleted and put back, in GoodFiles
//! and in other applications.

use super::*;
use crate::follow as following;
use crate::identity::Identity;
use following::Seen;
use std::sync::mpsc;

/// Another file gets a name, and Windows gives it the date of the one that had the name just
/// before.
fn rename_onto_free_name(from: &str, to: &str, date: SystemTime) {
    fs::rename(from, to).unwrap();
    pretend::tunnelled(Path::new(to), date);
}

fn swap(one: &str, other: &str) {
    let between = format!("{one}.swap");
    fs::rename(one, &between).unwrap();
    fs::rename(other, one).unwrap();
    fs::rename(&between, other).unwrap();
}

fn created(path: &str) -> SystemTime {
    fs::metadata(path).unwrap().created().unwrap()
}

#[test]
fn names_that_another_application_exchanges_take_their_notes_along() {
    let test = Test::new("exchange");
    let (a, b) = (test.known("a.txt"), test.known("b.txt"));
    test.set_favorites(&[&a, &b]);
    test.open(&[&a, &b]);
    test.look();
    swap(&a, &b);
    test.look();
    assert_eq!(test.noted(&a).as_deref(), Some("b.txt"));
    assert_eq!(test.noted(&b).as_deref(), Some("a.txt"));
    assert_eq!(test.favorites(), [b.as_str(), a.as_str()]);
    assert_eq!(test.recent(), [a.as_str(), b.as_str()]);
}

/// Windows gives each file the date of the one that had its name just before.
#[test]
fn exchanged_names_are_not_taken_for_files_that_were_saved() {
    let test = Test::new("exchange-dates");
    let a = test.known("a.txt");
    std::thread::sleep(Duration::from_millis(5));
    let b = test.known("b.txt");
    let (first, second) = (created(&a), created(&b));
    swap(&a, &b);
    pretend::tunnelled(Path::new(&a), first);
    pretend::tunnelled(Path::new(&b), second);
    test.look();
    assert_eq!(test.noted(&a).as_deref(), Some("b.txt"));
    assert_eq!(test.noted(&b).as_deref(), Some("a.txt"));
}

#[test]
fn a_new_file_under_the_name_of_a_renamed_one_has_no_note() {
    let test = Test::new("renamed");
    let path = test.known("contract.txt");
    let date = created(&path);
    let old = test.at("contract-old.txt");
    fs::rename(&path, &old).unwrap();
    test.file("contract.txt");
    pretend::tunnelled(Path::new(&path), date);
    test.look();
    assert_eq!(test.noted(&old).as_deref(), Some("contract.txt"));
    assert_eq!(test.noted(&path), None);
}

/// Only one of the two files has a note, so nothing else tells that they were exchanged.
#[test]
fn a_file_that_gets_the_name_of_one_with_a_note_does_not_get_the_note() {
    let test = Test::new("exchange-one");
    let (a, b) = (test.known("a.txt"), test.file("b.txt"));
    std::thread::sleep(Duration::from_millis(5));
    let c = test.file("c.txt");
    let (first, second) = (created(&a), created(&b));
    swap(&a, &b);
    pretend::tunnelled(Path::new(&a), first);
    pretend::tunnelled(Path::new(&b), second);
    test.look();
    assert_eq!(test.noted(&b).as_deref(), Some("a.txt"));
    assert_eq!(test.noted(&a), None);

    // Files that get the names of their neighbours one after another.
    let d = test.at("d.txt");
    fs::rename(&b, &d).unwrap();
    rename_onto_free_name(&c, &b, first);
    test.look();
    assert_eq!(test.noted(&d).as_deref(), Some("a.txt"));
    assert_eq!(test.noted(&b), None);
}

/// An application puts the old file aside while it saves, and the backup stays.
#[test]
fn a_backup_with_another_ending_does_not_take_the_note() {
    let test = Test::new("backups");
    for (name, backup) in [("a.dwg", "a.bak"), ("b.txt", "b.txt~"), ("c", "~c")] {
        let path = test.known(name);
        let (date, new) = (created(&path), test.file("new.tmp"));
        fs::rename(&path, test.at(backup)).unwrap();
        rename_onto_free_name(&new, &path, date);
        test.look();
        assert_eq!(test.noted(&path).as_deref(), Some(name));
    }
}

/// As above, but the user has done this: both files have notes, so it is certain who is who.
#[test]
fn a_backup_that_is_put_back_brings_its_own_note() {
    let test = Test::new("backup-back");
    let (path, backup) = (test.known("a.txt"), test.known("a.bak"));
    let (date, old) = (created(&path), test.at("a.old"));
    fs::rename(&path, &old).unwrap();
    rename_onto_free_name(&backup, &path, date);
    test.look();
    assert_eq!(test.noted(&path).as_deref(), Some("a.bak"));
    assert_eq!(test.noted(&old).as_deref(), Some("a.txt"));
}

/// Version control and many exports write files anew.
#[test]
fn a_file_that_is_deleted_and_soon_written_again_elsewhere_keeps_its_note() {
    at_once(&[(0, true), (6, true), (8, false)], |&(days, kept)| {
        let test = Test::new(&format!("rewritten-{days}"));
        let path = test.known("branch.txt");
        test.delete(&path);
        test.look();
        test.set(&format!(
            "UPDATE items SET missing_ms = missing_ms - {}",
            days * DAY_MS
        ));
        if days > 0 && pretend::is_windows() {
            // Until the date of the deleted file is forgotten.
            std::thread::sleep(Duration::from_secs(16));
        }
        test.file("branch.txt");
        test.look();
        let note = test.noted(&path);
        assert_eq!(note.is_some(), kept, "{days} days");
    });
}

/// What GoodFiles creates is certainly not the file that another application has deleted.
#[test]
fn a_file_that_is_created_here_does_not_get_the_note_of_a_missing_one() {
    let test = Test::new("created-here");
    let (one, two) = (test.known("1.txt"), test.known("2.txt"));
    let away = test.at("$RECYCLE.BIN/2");
    fs::create_dir(test.at("$RECYCLE.BIN")).unwrap();
    test.set_favorites(&[&one]);
    test.delete(&one);
    fs::rename(&two, &away).unwrap();
    test.look();
    let started_ms = now_ms();
    test.file("1.txt");
    fs::rename(&away, &two).unwrap();
    test.happens_since(started_ms, &[&one, &two], &[], &[]);
    test.look();
    assert_eq!(test.noted(&one), None);
    assert_eq!(test.favorites(), [one.as_str()]);
    // Unless it is the same file after all.
    assert_eq!(test.noted(&two).as_deref(), Some("2.txt"));
}

#[test]
fn a_new_file_does_not_get_the_note_of_one_in_the_recycle_bin() {
    let test = Test::new("recycled");
    let path = test.known("a.txt");
    let bin = test.at("$RECYCLE.BIN/$R1.txt");
    fs::create_dir(test.at("$RECYCLE.BIN")).unwrap();
    fs::rename(&path, &bin).unwrap();
    test.look();
    test.file("a.txt");
    test.look();
    assert_eq!(test.noted(&path), None);

    // The user puts the old one back.
    fs::remove_file(&path).unwrap();
    fs::rename(&bin, &path).unwrap();
    test.look();
    assert_eq!(test.noted(&path).as_deref(), Some("a.txt"));
}

/// Some file systems give the number of a deleted file to a new one, which can be in the
/// recycle bin by now.
#[test]
fn another_file_in_the_recycle_bin_does_not_matter() {
    let test = Test::new("other-recycled");
    let path = test.known("a.txt");
    test.delete(&path);
    fs::create_dir(test.at("$RECYCLE.BIN")).unwrap();
    for item in fs::read_dir(&test.folder).unwrap() {
        let name = item.unwrap().file_name().into_string().unwrap();
        if name.starts_with("deleted-") {
            let binned = format!("$RECYCLE.BIN/{name}");
            fs::rename(test.at(&name), test.at(&binned)).unwrap();
        }
    }
    test.file("a.txt");
    test.look();
    assert_eq!(test.noted(&path).as_deref(), Some("a.txt"));
}

#[test]
fn a_file_that_another_application_replaces_loses_its_note_to_the_new_one() {
    let test = Test::new("replaced-outside");
    test.define(&["a", "b"]);
    let (one, two) = (test.known("one/r.txt"), test.known("two/r.txt"));
    test.assign(&one, "a");
    test.assign(&two, "b");
    test.settle();
    fs::rename(&one, &two).unwrap();
    test.look();
    let record = test.record(&two).unwrap();
    assert_eq!(record.note.as_deref(), Some("one/r.txt"));
    assert_eq!(record.tags, ["a"]);
    assert_eq!(test.noted(&one), None);
    // What belonged to the replaced file is kept for a while.
    let kept = "SELECT count(*) FROM items WHERE note = 'two/r.txt' AND removed_ms NOTNULL";
    assert_eq!(test.number(kept), 1);
}

/// As above, when the moved file has got the date of the replaced one.
#[test]
fn a_replaced_file_is_not_taken_for_one_that_was_saved() {
    let test = Test::new("replaced-dates");
    let one = test.known("one/r.txt");
    std::thread::sleep(Duration::from_millis(5));
    let two = test.known("two/r.txt");
    let date = created(&two);
    fs::rename(&one, &two).unwrap();
    pretend::tunnelled(Path::new(&two), date);
    test.look();
    assert_eq!(test.noted(&two).as_deref(), Some("one/r.txt"));
}

#[test]
fn another_drive_with_the_same_letter_changes_nothing() {
    let test = Test::new("letter");
    let (gone, there) = (test.known("gone.txt"), test.known("there.txt"));
    // The files belong to a drive that is not connected now.
    test.set("UPDATE items SET volume = volume + 1");
    let state = "SELECT count(*) FROM items WHERE missing_ms ISNULL AND removed_ms ISNULL";
    let away = test.at("away.txt");
    fs::rename(&gone, &away).unwrap();
    let old = test.at("there-old.txt");
    fs::rename(&there, &old).unwrap();
    test.file("there.txt");
    test.look();
    assert_eq!(test.number(state), 2);

    // It is back.
    test.set("UPDATE items SET volume = volume - 1");
    test.look();
    assert_eq!(test.noted(&away).as_deref(), Some("gone.txt"));
    assert_eq!(test.noted(&old).as_deref(), Some("there.txt"));
}

#[test]
fn a_missing_file_is_forgotten_only_when_its_drive_is_there() {
    let test = Test::new("forget-missing");
    let (one, two) = (test.known("one.txt"), test.known("two.txt"));
    for path in [&one, &two] {
        fs::remove_file(path).unwrap();
    }
    test.look();
    let rows = "SELECT count(*) FROM items";
    test.set(&format!(
        "UPDATE items SET missing_ms = missing_ms - {}",
        91 * DAY_MS
    ));
    test.set("UPDATE items SET volume = volume + 1 WHERE note = 'two.txt'");
    test.look();
    assert_eq!(test.number(rows), 1);
    assert_eq!(test.noted(&two).as_deref(), Some("two.txt"));
}

#[test]
fn what_was_deleted_stays_as_long_as_the_operation_can_be_undone() {
    for (days, kept) in [(Some(0), 1), (Some(365), 1), (Some(30), 0), (None, 0)] {
        let name = format!("undo-days-{days:?}");
        let others = Others {
            days,
            ..Others::default()
        };
        let test = Test::with(&name, others);
        let path = test.known("a.txt");
        fs::rename(&path, test.at("bin")).unwrap();
        test.happens(&[], &[], &[&path]);
        test.settle();
        test.set(&format!(
            "UPDATE items SET removed_ms = removed_ms - {}",
            100 * DAY_MS
        ));
        test.look();
        assert_eq!(test.number("SELECT count(*) FROM items"), kept, "{days:?}");
    }
}

#[test]
fn a_file_that_was_saved_by_replacing_it_comes_back_after_undo() {
    let test = Test::new("saved-undo");
    let path = test.known("text.txt");
    let new = test.file("text.tmp");
    fs::rename(&new, &path).unwrap();
    // Deleted before the background has seen the new file.
    let bin = test.at("bin.txt");
    fs::rename(&path, &bin).unwrap();
    test.happens(&[], &[], &[&path]);
    fs::rename(&bin, &path).unwrap();
    test.restores(&[(&path, &path)], &[]);
    assert_eq!(test.noted(&path).as_deref(), Some("text.txt"));
    test.look();
    assert_eq!(test.noted(&path).as_deref(), Some("text.txt"));
}

/// The place of a deleted file is taken by one that is older than the deletion.
#[test]
fn another_file_does_not_get_the_note_of_a_deleted_one() {
    let test = Test::new("deleted-name");
    let bin = test.at("$RECYCLE.BIN/$R.txt");
    fs::create_dir(test.at("$RECYCLE.BIN")).unwrap();
    // Deleted for good, or recycled before the recycle bin is emptied.
    for recycled in [false, true] {
        for by_us in [true, false] {
            let name = format!("{recycled}-{by_us}.txt");
            let other = test.file(&format!("downloads/{name}"));
            std::thread::sleep(Duration::from_millis(5));
            let path = test.known(&name);
            fs::rename(&path, &bin).unwrap();
            if !recycled {
                test.delete(&bin);
            }
            test.happens(&[], &[], &[&path]);
            fs::rename(&other, &path).unwrap();
            if by_us {
                test.happens(&[], &[(&other, &path)], &[]);
            }
            test.look();
            assert_eq!(test.noted(&path), None, "{name}");
            if recycled {
                test.delete(&bin);
                test.look();
                assert_eq!(test.noted(&path), None, "{name}");
            }
        }
    }
}

#[test]
fn a_copy_that_replaces_a_file_does_not_get_its_note() {
    let test = Test::new("copy-replaces");
    let (path, far) = (test.known("a.txt"), test.at("far"));
    pretend::far(Path::new(&far), true);
    let slow = test.known("far/b.txt");
    let older = SystemTime::now() - Duration::from_secs(3600);
    for path in [&path, &slow] {
        fs::rename(path, format!("{path}.bin")).unwrap();
        fs::write(path, "copy").unwrap();
        test.happens(&[path], &[], &[path]);
        assert_eq!(test.noted(path), None);
        test.look();
        assert_eq!(test.noted(path), None);
        // What the copied file has as its date makes no difference.
        pretend::tunnelled(Path::new(path), older);
        test.look();
        assert_eq!(test.noted(path), None);
    }
}

#[test]
fn a_restored_file_with_another_name_has_its_note_again() {
    let test = Test::new("restored-name");
    let path = test.known("a.txt");
    let bin = test.at("bin");
    fs::rename(&path, &bin).unwrap();
    test.happens(&[], &[], &[&path]);
    test.known("a.txt");
    test.note(&path, "the new one");
    let second = test.at("a (2).txt");
    fs::rename(&bin, &second).unwrap();
    test.restores(&[(&path, &second)], &[]);
    test.look();
    assert_eq!(test.noted(&second).as_deref(), Some("a.txt"));
    assert_eq!(test.noted(&path).as_deref(), Some("the new one"));

    // Restored to the old name, it replaces the new one.
    fs::rename(&second, &bin).unwrap();
    test.happens(&[], &[], &[&second]);
    fs::rename(&bin, &path).unwrap();
    test.restores(&[(&second, &path)], &[&path]);
    test.look();
    assert_eq!(test.noted(&path).as_deref(), Some("a.txt"));
    assert_eq!(test.noted(&second), None);
}

/// Where files have no numbers, only GoodFiles can say that they are back.
#[test]
fn a_restored_folder_brings_everything_back_wherever_it_is() {
    let test = Test::new("restored-far");
    test.define(&["a"]);
    let (one, two) = (r"D:\F\1.txt", r"D:\F\in\2.txt");
    test.note(one, "1");
    test.assign(two, "a");
    test.set_favorites(&[r"D:\F\in"]);
    test.happens(&[], &[], &[r"D:\F"]);
    assert!(test.tagged("a").is_empty() && test.favorites().is_empty());
    test.look();
    // An item with the same name is no reason.
    test.happens(&[r"D:\F"], &[], &[]);
    test.look();
    assert_eq!(test.noted(one), None);

    test.restores(&[(r"D:\F", r"E:\F (2)")], &[]);
    assert_eq!(test.noted(r"E:\F (2)\1.txt").as_deref(), Some("1"));
    assert_eq!(test.tagged("a"), [r"E:\F (2)\in\2.txt"]);
    assert_eq!(test.favorites(), [r"E:\F (2)\in"]);
    test.look();
    assert_eq!(test.tagged("a"), [r"E:\F (2)\in\2.txt"]);
}

/// Merging a folder and undoing that lists each file, and the folder that is created again.
#[test]
fn a_folder_that_is_created_again_does_not_mix_its_files_with_older_ones() {
    let test = Test::new("created-again");
    test.define(&["a"]);
    for path in [r"D:\F\1", r"D:\F\2", r"D:\F\left"] {
        test.note(path, "old");
        test.assign(path, "a");
    }
    test.happens(&[], &[], &[r"D:\F\1", r"D:\F\2"]);
    test.note(r"D:\F\1", "new");
    let there = [(r"D:\F\1", r"E:\F\1"), (r"D:\F\2", r"E:\F\2")];
    test.happens(&[], &there, &[r"D:\F"]);
    assert_eq!(test.noted(r"E:\F\1").as_deref(), Some("new"));
    let back = there.map(|(from, to)| (to, from));
    test.undoes(&[(r"D:\F", r"D:\F")], &back, &[]);
    let record = test.record(r"D:\F\1").unwrap();
    assert!(record.note.as_deref() == Some("new") && record.tags.is_empty());
    // Nothing is known about this one.
    assert!(test.record(r"D:\F\2").is_none());
    assert_eq!(test.tagged("a"), [r"D:\F\left"]);
}

#[test]
fn of_what_was_written_before_and_after_a_deletion_the_later_stays() {
    let test = Test::new("restored-noted");
    test.define(&["a", "b"]);
    test.note(r"D:\1", "old");
    test.assign(r"D:\1", "a");
    test.happens(&[], &[], &[r"D:\1"]);
    std::thread::sleep(Duration::from_millis(5));
    test.note(r"D:\1", "new");
    test.assign(r"D:\1", "b");
    test.restores(&[(r"D:\1", r"D:\1")], &[]);
    let record = test.record(r"D:\1").unwrap();
    assert_eq!(record.note.as_deref(), Some("new"));
    assert_eq!(record.tags, ["a", "b"]);
}

#[test]
fn a_file_that_windows_restores_has_its_note_again() {
    let test = Test::new("restored");
    let path = test.known("in/a.txt");
    let folder = test.at("in");
    test.set_favorites(&[&folder]);
    test.open(&[&path]);
    test.look();
    let bin = test.at("bin");
    fs::rename(&folder, &bin).unwrap();
    test.happens(&[], &[], &[&folder]);
    test.look();
    assert_eq!(test.noted(&path), None);
    fs::rename(&bin, &folder).unwrap();
    test.look();
    assert_eq!(test.noted(&path).as_deref(), Some("in/a.txt"));
    assert_eq!(test.favorites(), [folder.as_str()]);
    assert_eq!(test.recent(), [path.as_str()]);
}

#[test]
fn a_write_waits_for_what_has_happened_before_it() {
    let test = Test::new("write-order");
    let one = test.known("1.txt");
    let two = test.at("2.txt");
    let other = test.busy();
    fs::rename(&one, &two).unwrap();
    test.happens(&[], &[(&one, &two)], &[]);
    let (path, note) = (two.clone(), "new".into());
    let refused = std::thread::scope(|scope| {
        let asked = scope.spawn(|| test.ask::<SetItemNote>(SetNote { path, note }).is_err());
        std::thread::sleep(Duration::from_secs(3));
        drop(other);
        asked.join().unwrap()
    });
    if refused {
        test.note(&two, "new");
    }
    test.settle();
    assert_eq!(test.noted(&two).as_deref(), Some("new"));
    assert_eq!(test.noted(&one), None);
}

#[test]
fn reading_hardly_waits_for_what_cannot_be_stored_yet() {
    let test = Test::new("read-order");
    let one = test.known("1.txt");
    let two = test.at("2.txt");
    let other = test.busy();
    fs::rename(&one, &two).unwrap();
    test.happens(&[], &[(&one, &two)], &[]);
    let start = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..20 {
            scope.spawn(|| assert_eq!(test.noted(&one).as_deref(), Some("1.txt")));
        }
    });
    assert!(start.elapsed() < Duration::from_secs(1));
    drop(other);
    // Nothing is lost by that.
    test.wait_for_note(&two, "1.txt");
}

#[test]
fn a_note_on_a_file_that_was_just_moved_stays() {
    let test = Test::new("just-moved");
    test.define(&["a"]);
    let one = test.known("1.txt");
    test.assign(&one, "a");
    let two = test.at("2.txt");
    fs::rename(&one, &two).unwrap();
    test.note(&two, "new");
    test.settle();
    // The number tells that it is the same file.
    test.happens(&[], &[(&one, &two)], &[]);
    let record = test.record(&two).unwrap();
    assert_eq!(record.note.as_deref(), Some("new"));
    assert_eq!(record.tags, ["a"]);
}

/// Places without numbers, where only the time tells what a note was written for. Moving a
/// folder there can take hours.
#[test]
fn a_note_on_a_target_is_for_the_file_that_was_there_when_it_was_written() {
    let test = Test::new("note-on-target");
    test.define(&["a", "b"]);
    let minute = 60_000;
    let started_ms = now_ms() - 60 * minute;
    let note = |path: &str, minutes: i64| {
        test.note(path, path);
        let at_ms = started_ms + minutes * minute;
        test.set(&format!(
            "UPDATE items SET changed_ms = {at_ms} WHERE path = '{path}'"
        ));
    };
    let is_noted = |path: &str, note: Option<&str>| {
        assert_eq!(test.noted(path).as_deref(), note, "{path}");
    };
    // While the folder was on its way; one of the files had a note before.
    note(r"D:\F\1", -5);
    test.assign(r"D:\F\1", "a");
    note(r"D:\F\1", -5);
    note(r"E:\F\1", 5);
    test.assign(r"E:\F\1", "b");
    note(r"E:\F\1", 5);
    note(r"E:\F\2", 5);
    // Before that, as what has arrived with an attempt before this one.
    note(r"E:\F\3", -1);
    note(r"D:\F\4", -5);
    note(r"E:\F\4", -1);
    test.happens_since(started_ms, &[], &[(r"D:\F", r"E:\F")], &[]);
    is_noted(r"E:\F\1", Some(r"E:\F\1"));
    assert_eq!(test.record(r"E:\F\1").unwrap().tags, ["a", "b"]);
    is_noted(r"E:\F\2", Some(r"E:\F\2"));
    is_noted(r"E:\F\3", Some(r"E:\F\3"));
    is_noted(r"E:\F\4", Some(r"E:\F\4"));

    // A single file that was there before is gone.
    note(r"D:\7", -5);
    note(r"E:\7", -1);
    note(r"E:\8", -1);
    let moves = [(r"D:\7", r"E:\7"), (r"D:\8", r"E:\8")];
    test.happens_since(started_ms, &[], &moves, &[]);
    is_noted(r"E:\7", Some(r"D:\7"));
    is_noted(r"E:\8", None);

    // A file that is reported as replaced had the note, even if it was written lately.
    note(r"D:\5", -5);
    for to in [r"E:\5", r"E:\6"] {
        note(to, 5);
        let from = to.replace('E', "D");
        test.happens_since(started_ms, &[], &[(&from, to)], &[to]);
    }
    is_noted(r"E:\5", Some(r"D:\5"));
    is_noted(r"E:\6", None);
    test.look();
    is_noted(r"E:\6", None);
    // It is back when that is undone.
    test.restores(&[(r"E:\6", r"E:\6")], &[]);
    is_noted(r"E:\6", Some(r"E:\6"));
}

/// The number tells more than the time, where there is one.
#[test]
fn a_note_on_a_new_file_that_has_replaced_one_stays() {
    let test = Test::new("noted-replacement");
    let (one, two) = (test.file("1.txt"), test.known("2.txt"));
    let started_ms = now_ms();
    fs::rename(&two, test.at("bin")).unwrap();
    fs::rename(&one, &two).unwrap();
    test.look();
    test.note(&two, "for the new one");
    test.settle();
    test.happens_since(started_ms - 1, &[], &[(&one, &two)], &[&two]);
    test.wait_for_note(&two, "for the new one");
}

#[test]
fn a_note_in_a_folder_that_another_application_renamed_stays() {
    let test = Test::new("renamed-folder");
    test.define(&["a"]);
    let (before, after) = (test.at("F"), test.at("G"));
    let path = test.file("F/x.txt");
    test.note(&before, "folder");
    test.note(&path, "F/x.txt");
    test.assign(&path, "a");
    test.settle();
    fs::rename(&before, &after).unwrap();
    let now = test.at("G/x.txt");
    test.note(&now, "new");
    test.look();
    let record = test.record(&now).unwrap();
    assert_eq!(record.note.as_deref(), Some("new"));
    assert_eq!(record.tags, ["a"]);
    assert_eq!(test.noted(&after).as_deref(), Some("folder"));
}

#[test]
fn a_replaced_file_that_is_reported_does_not_take_the_note_of_the_new_one() {
    let test = Test::new("reported");
    let (one, two) = (test.known("Y"), test.known("X"));
    let inside = test.known("F/in");
    test.note(&test.at("F"), "folder");
    test.settle();
    fs::rename(&one, &two).unwrap();
    test.happens(&[], &[(&one, &two)], &[&two]);
    assert_eq!(test.noted(&two).as_deref(), Some("Y"));

    // A folder whose contents were moved out before it was deleted.
    let out = test.at("out");
    fs::rename(&inside, &out).unwrap();
    fs::remove_dir(test.at("F")).unwrap();
    test.happens(&[], &[(&inside, &out)], &[&test.at("F")]);
    assert_eq!(test.noted(&out).as_deref(), Some("F/in"));
    assert_eq!(test.noted(&test.at("F")), None);

    // A folder that takes the place of another one.
    for path in [r"D:\old\x", r"D:\old\y", r"D:\new\x"] {
        test.note(path, path);
    }
    test.set("UPDATE items SET volume = 1, file = CAST(path AS BLOB) WHERE path LIKE 'D:%'");
    test.happens(&[], &[(r"D:\new", r"D:\old")], &[r"D:\old"]);
    assert_eq!(test.noted(r"D:\old\x").as_deref(), Some(r"D:\new\x"));
}

#[test]
fn a_look_while_another_application_saves_changes_nothing() {
    let test = Test::new("while-saving");
    let path = test.known("text.txt");
    let backup = test.at("text.bak");
    fs::rename(&path, &backup).unwrap();
    test.library.wake(test.runtime.context(), true);
    std::thread::sleep(Duration::from_millis(150));
    test.file("text.txt");
    fs::remove_file(&backup).unwrap();
    test.settle();
    assert_eq!(test.noted(&path).as_deref(), Some("text.txt"));
    test.look();
    assert_eq!(test.noted(&path).as_deref(), Some("text.txt"));
}

/// The new version takes longer to write than the background waits.
#[test]
fn a_note_returns_from_a_backup_that_is_deleted_when_the_file_was_saved() {
    let test = Test::new("slow-save");
    test.define(&["a", "b"]);
    let path = test.known("text.txt");
    test.assign(&path, "a");
    test.settle();
    let backup = test.at("text.bak");
    fs::rename(&path, &backup).unwrap();
    test.look();
    // Nobody can know better yet.
    assert_eq!(test.noted(&backup).as_deref(), Some("text.txt"));
    test.file("text.txt");
    test.assign(&path, "b");
    test.delete(&backup);
    test.look();
    test.look();
    let record = test.record(&path).unwrap();
    assert_eq!(record.note.as_deref(), Some("text.txt"));
    assert_eq!(record.tags, ["a", "b"]);
    assert_eq!(test.noted(&backup), None);
    let known = "SELECT count(*) FROM items WHERE origin ISNULL AND missing_ms ISNULL";
    assert_eq!(test.number(known), 1);

    // Neither has a file that the user has given another ending in GoodFiles, nor one that got
    // it long ago.
    let markdown = test.at("text.markdown");
    fs::rename(&path, &markdown).unwrap();
    test.happens(&[], &[(&path, &markdown)], &[]);
    test.look();
    assert_eq!(test.number(known), 1);
    fs::rename(&markdown, &path).unwrap();
    test.happens(&[], &[(&markdown, &path)], &[]);
    test.settle();
    let renamed = test.at("text.md");
    fs::rename(&path, &renamed).unwrap();
    test.look();
    assert_eq!(test.noted(&renamed).as_deref(), Some("text.txt"));
    test.set(&format!(
        "UPDATE items SET seen_ms = seen_ms - {}",
        2 * DAY_MS
    ));
    test.delete(&renamed);
    test.file("text.txt");
    test.look();
    assert_eq!(test.noted(&path), None);
}

/// A file that was a backup only for a moment has no origin: a later backup is another file.
#[test]
fn a_note_does_not_go_to_a_backup_of_a_file_that_was_put_back() {
    let test = Test::new("put-back");
    let path = test.known("text.txt");
    let backup = test.at("text.bak");
    for (from, to) in [(&path, &backup), (&backup, &path)] {
        fs::rename(from, to).unwrap();
        test.look();
    }
    test.file("text.bak");
    test.delete(&path);
    test.look();
    assert_eq!(test.noted(&backup), None);
    assert_eq!(test.noted(&path).as_deref(), Some("text.txt"));
}

#[test]
fn a_new_file_in_a_moved_folder_keeps_its_note() {
    let test = Test::new("new-inside");
    test.known("old/1.txt");
    let (old, new) = (test.at("old"), test.at("new"));
    test.note(&old, "folder");
    test.settle();
    let date = created(&old);
    test.delete(&test.at("old/1.txt"));
    fs::rename(&old, &new).unwrap();
    // Not every system keeps the date of a folder when its contents change.
    pretend::tunnelled(Path::new(&new), date);
    let path = test.known("new/1.txt");
    test.look();
    assert_eq!(test.noted(&new).as_deref(), Some("folder"));
    assert_eq!(test.noted(&path).as_deref(), Some("new/1.txt"));
}

/// Nothing was there, even if nobody has noticed yet that the old file is gone.
#[test]
fn a_note_on_a_file_that_was_just_created_stays() {
    let test = Test::new("just-created");
    let path = r"D:\1.txt";
    let cases = [None, Some("new")].map(|new| [(new, "1"), (new, "NULL")]);
    for (new, missing) in cases.into_iter().flatten() {
        test.note(path, "old");
        test.settle();
        test.set(&format!("UPDATE items SET missing_ms = {missing}"));
        std::thread::sleep(Duration::from_millis(5));
        let started_ms = now_ms();
        std::thread::sleep(Duration::from_millis(5));
        if let Some(new) = new {
            test.note(path, new);
        }
        test.happens_since(started_ms, &[path], &[], &[]);
        test.settle();
        assert_eq!(test.noted(path).as_deref(), new);
    }
}

/// A file can come back as a copy, which has another number.
#[test]
fn a_restored_copy_is_followed_at_once() {
    let test = Test::new("restored-copy");
    let path = test.known("1.txt");
    test.delete(&path);
    test.happens(&[], &[], &[&path]);
    test.settle();
    test.file("1.txt");
    test.restores(&[(&path, &path)], &[]);
    test.settle();
    let away = test.at("2.txt");
    fs::rename(&path, &away).unwrap();
    test.look();
    assert_eq!(test.noted(&away).as_deref(), Some("1.txt"));
}

/// Whoever puts a deleted file back can report it as a new one.
#[test]
fn a_file_that_is_reported_as_new_is_recognised_at_once() {
    let test = Test::new("reported-as-new");
    let path = test.known("1.txt");
    let away = test.at("away");
    fs::rename(&path, &away).unwrap();
    test.happens(&[], &[], &[&path]);
    test.settle();
    fs::rename(&away, &path).unwrap();
    test.happens(&[&path], &[], &[]);
    test.settle();
    let there = "SELECT count(*) FROM items WHERE removed_ms ISNULL";
    assert_eq!(test.number(there), 1);
}

#[test]
fn whoever_moves_files_does_not_wait_for_the_database() {
    let test = Test::new("listener");
    let one = test.known("1.txt");
    let two = test.at("2.txt");
    fs::rename(&one, &two).unwrap();
    let data = lock(&test.library.data);
    let (done, told) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            test.happens(&[], &[(&one, &two)], &[]);
            done.send(()).unwrap();
        });
        let told = told.recv_timeout(Duration::from_secs(2));
        drop(data);
        assert!(told.is_ok());
    });
    assert_eq!(test.noted(&two).as_deref(), Some("1.txt"));
}

#[test]
fn many_files_without_records_are_moved_deleted_and_created_quickly() {
    let test = Test::new("without-records");
    test.define(&["a"]);
    let tagged = |folder: &str| {
        let paths = (0..10_000).map(|i| format!(r"D:\{folder}\{i}")).collect();
        let (add, remove) = (strings(&["a"]), vec![]);
        test.ask::<AssignItemTags>(AssignTags { paths, add, remove })
            .unwrap();
    };
    tagged("kept");
    tagged("deleted");
    test.settle();
    let names =
        |folder: &str| -> Vec<String> { (0..1000).map(|i| format!(r"D:\{folder}\{i}")).collect() };
    let (from, to) = (names("from"), names("to"));
    let [from, to]: [Vec<&str>; 2] =
        [&from, &to].map(|names| names.iter().map(String::as_str).collect());
    let moves: Vec<(&str, &str)> = from.iter().copied().zip(to.iter().copied()).collect();
    let measure = |what: &str, happens: &dyn Fn()| {
        let start = Instant::now();
        happens();
        assert!(test.record(r"D:\kept\1").is_some());
        let time = start.elapsed();
        eprintln!("1,000 files {what}: {time:?}");
        // Looking at all records for each file takes several times as long.
        assert!(time < Duration::from_millis(1200), "{what}: {time:?}");
    };
    measure("moved", &|| test.happens(&[], &moves, &[]));
    measure("deleted", &|| test.happens(&[], &[], &to));
    test.happens(&[], &[], &[r"D:\deleted"]);
    test.settle();
    measure("created", &|| test.happens(&from, &[], &[]));
}

#[test]
fn recent_items_that_are_gone_are_marked() {
    let test = Test::new("recent-gone");
    let (one, two) = (test.file("1.txt"), test.file("2.txt"));
    test.open(&[&one, &two]);
    test.look();
    fs::remove_file(&one).unwrap();
    test.events();
    test.look();
    let marked = "SELECT count(*) FROM recent WHERE missing_ms NOTNULL";
    assert_eq!(test.number(marked), 1);
    assert!(test.events().iter().any(|event| event.recent));
}

#[test]
fn a_missing_file_stays_missing_when_its_folder_moves() {
    let test = Test::new("missing-moves");
    test.define(&["a"]);
    let path = test.known("F/x.txt");
    test.known("F/y.txt");
    test.assign(&path, "a");
    fs::remove_file(&path).unwrap();
    test.look();
    assert_eq!(test.number(MISSING), 1);
    let (before, after) = (test.at("F"), test.at("G"));
    fs::rename(&before, &after).unwrap();
    test.happens(&[], &[(&before, &after)], &[]);
    assert_eq!(test.number(MISSING), 1);
    assert!(test.record(&test.at("G/x.txt")).is_some());
    assert!(test.noted(&test.at("G/y.txt")).is_some());
}

#[test]
fn a_file_on_another_drive_is_recognised_anew() {
    let test = Test::new("other-drive");
    let one = test.known("1.txt");
    let known = "SELECT count(*) FROM items WHERE file NOTNULL";
    assert_eq!(test.number(known), 1);
    test.happens(&[], &[(&one, r"E:\1.txt")], &[]);
    assert_eq!(test.noted(r"E:\1.txt").as_deref(), Some("1.txt"));
    assert_eq!(test.number(known), 0);
}

#[test]
fn what_happened_last_is_stored_when_the_application_ends() {
    let test = Test::new("ends");
    let one = test.known("1.txt");
    let two = test.at("2.txt");
    fs::rename(&one, &two).unwrap();
    let data = lock(&test.library.data);
    std::thread::scope(|scope| {
        scope.spawn(|| test.happens(&[], &[(&one, &two)], &[]));
        // Nobody has had a chance to store it before the end begins.
        std::thread::sleep(Duration::from_millis(100));
        scope.spawn(|| test.runtime.stop());
        std::thread::sleep(Duration::from_millis(100));
        drop(data);
    });
    assert_eq!(test.again().noted(&two).as_deref(), Some("1.txt"));
}

#[test]
fn files_in_places_that_say_nothing_are_not_read_again_and_again() {
    let test = Test::new("far-new");
    let folder = test.folder.join("far");
    pretend::far(&folder, true);
    test.known("far/1.txt");
    assert_eq!(
        test.number("SELECT count(*) FROM items WHERE file ISNULL"),
        1
    );
    assert_eq!(
        test.number("SELECT count(*) FROM items WHERE unseen = 1"),
        0
    );
    test.look();
    assert_eq!(pretend::looks(&folder), 0);
}

/// Some file systems give the number of a deleted file to a new one.
#[test]
fn a_file_with_the_same_number_and_another_date_is_another_file() {
    let test = Test::new("number-again");
    let later = || SystemTime::now() + Duration::from_secs(5);
    let (one, two) = (test.known("1.txt"), test.known("2.txt"));
    let away = test.at("away.txt");
    fs::rename(&one, &away).unwrap();
    pretend::numbered_again(Path::new(&away), later());
    test.look();
    assert_eq!(test.noted(&away), None);

    test.happens(&[], &[], &[&two]);
    pretend::numbered_again(Path::new(&two), later());
    test.happens(&[&two], &[], &[]);
    test.settle();
    test.look();
    assert_eq!(test.noted(&two), None);
}

#[test]
fn what_was_seen_is_not_stored_for_a_row_that_has_moved_since() {
    let test = Test::new("seen-late");
    let path = test.known("1.txt");
    let context = test.runtime.context();
    let read = |data: &Connection| following::to_look_at(data, "items", true, 0, 10);
    let rows = test.library.read(context, read).unwrap();
    let [row] = &rows[..] else { panic!("one row") };
    let elsewhere = test.at("elsewhere");
    test.happens(&[], &[(&path, &elsewhere)], &[]);
    let other = Identity {
        file: Some((1, vec![1])),
        created_ns: Some(1),
        folder: Some(false),
    };
    for seen in [Seen::Missing, Seen::There(other.clone())] {
        let store = |data: &Connection, changes: &mut Changes| {
            following::saw(data, "items", row, &seen, now_ms(), changes)
        };
        test.library.write(context, store).unwrap();
    }
    let replaced = Seen::Other {
        now: other.clone(),
        backup: None,
    };
    for seen in [Seen::Moved(r"D:\wrong".into()), replaced] {
        let store = |data: &Connection, changes: &mut Changes| {
            following::settle(data, "items", &[(row, &seen)], &[], now_ms(), changes)
        };
        test.library.write(context, store).unwrap();
    }
    assert_eq!(test.noted(&elsewhere).as_deref(), Some("1.txt"));
    let changed = "SELECT count(*) FROM items WHERE missing_ms NOTNULL OR created_ns = 1";
    assert_eq!(test.number(changed), 0);
}

#[test]
fn every_question_about_a_file_uses_an_index() {
    let test = Test::new("plans");
    test.define(&["a"]);
    let plan = |data: &Connection, sql: &str| -> rusqlite::Result<Vec<String>> {
        let mut plan = data.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        // The plan does not depend on the values.
        let mut rows = plan.raw_query();
        let mut steps = vec![];
        while let Some(row) = rows.next()? {
            steps.push(row.get(3)?);
        }
        Ok(steps)
    };
    for table in following::TABLES {
        for sql in following::questions(table) {
            let steps = test
                .library
                .read(test.runtime.context(), |data| Ok(plan(data, &sql)?))
                .unwrap();
            assert!(!steps.is_empty());
            for step in steps {
                let whole = step.contains("SCAN") || step.contains("PRIMARY KEY (rowid>?)");
                assert!(!whole, "{sql}: {step}");
            }
        }
    }
}

#[test]
fn a_file_that_nothing_is_stored_for_has_none_of_what_it_replaced() {
    let test = Test::new("unknown-mover");
    let path = test.known("report.txt");
    let other = test.file("draft.txt");
    test.set_favorites(&[&path]);
    test.settle();
    let bin = test.at("$RECYCLE.BIN/$R1.txt");
    fs::create_dir(test.at("$RECYCLE.BIN")).unwrap();
    fs::rename(&path, &bin).unwrap();
    fs::rename(&other, &path).unwrap();
    test.happens(&[], &[(&other, &path)], &[]);
    assert_eq!(test.noted(&path), None);
    test.look();
    assert_eq!(test.noted(&path), None);
    // The favorite leads to the file that is there now.
    assert_eq!(test.favorites(), [path.as_str()]);

    fs::rename(&path, &other).unwrap();
    fs::rename(&bin, &path).unwrap();
    test.happens(&[], &[(&path, &other)], &[]);
    test.restores(&[(&path, &path)], &[]);
    assert_eq!(test.noted(&path).as_deref(), Some("report.txt"));
}

#[test]
fn what_comes_back_and_moves_on_at_once_keeps_its_note() {
    let test = Test::new("back-and-on");
    let (one, two, bin) = (test.known("1.txt"), test.at("2.txt"), test.at("bin"));
    fs::rename(&one, &bin).unwrap();
    test.happens(&[], &[], &[&one]);
    test.settle();
    fs::rename(&bin, &two).unwrap();
    {
        // Nobody can look in between.
        let _data = lock(&test.library.data);
        test.restores(&[(&one, &one)], &[]);
        test.happens(&[], &[(&one, &two)], &[]);
    }
    test.wait_for_note(&two, "1.txt");
}

#[test]
fn a_note_on_a_file_that_was_just_put_back_joins_the_old_tags() {
    let test = Test::new("back-and-noted");
    test.define(&["a"]);
    let (path, bin) = (test.known("1.txt"), test.at("bin"));
    test.assign(&path, "a");
    fs::rename(&path, &bin).unwrap();
    test.happens(&[], &[], &[&path]);
    fs::rename(&bin, &path).unwrap();
    // Before the event arrives.
    test.note(&path, "new");
    test.restores(&[(&path, &path)], &[]);
    let record = test.record(&path).unwrap();
    assert_eq!(record.note.as_deref(), Some("new"));
    assert_eq!(record.tags, ["a"]);
}

/// As above, when Windows restores the file and nothing reports it.
#[test]
fn a_note_on_a_file_that_windows_has_restored_joins_the_old_tags() {
    for known in [false, true] {
        let test = Test::new(&format!("windows-noted-{known}"));
        test.define(&["a"]);
        let (path, bin) = (test.known("1.txt"), test.at("bin"));
        test.assign(&path, "a");
        fs::rename(&path, &bin).unwrap();
        test.happens(&[], &[], &[&path]);
        test.settle();
        fs::rename(&bin, &path).unwrap();
        test.note(&path, "new");
        test.settle();
        if !known {
            test.set("UPDATE items SET volume = NULL, file = NULL, unseen = 1 WHERE note = 'new'");
        }
        test.look();
        let record = test.record(&path).unwrap();
        assert_eq!(record.note.as_deref(), Some("new"));
        assert_eq!(record.tags, ["a"]);
    }
}

#[test]
fn what_stays_in_a_new_folder_of_the_old_name_does_not_move_along() {
    let test = Test::new("new-folder");
    let (before, after) = (test.at("F"), test.at("G"));
    let (stays, goes) = (test.known("F/stays"), test.known("F/goes"));
    test.known("F/gone");
    test.note(&before, "folder");
    test.settle();
    let date = created(&before);
    fs::rename(&before, &after).unwrap();
    // Not every system keeps the date of a folder when its contents change.
    pretend::tunnelled(Path::new(&after), date);
    fs::create_dir(&before).unwrap();
    test.delete(&test.at("G/gone"));
    fs::rename(test.at("G/stays"), &stays).unwrap();
    test.look();
    assert_eq!(test.noted(&after).as_deref(), Some("folder"));
    assert_eq!(test.noted(&stays).as_deref(), Some("F/stays"));
    assert_eq!(test.noted(&goes), None);
    assert_eq!(test.noted(&test.at("G/goes")).as_deref(), Some("F/goes"));
    assert_eq!(test.noted(&test.at("G/gone")).as_deref(), Some("F/gone"));
}

#[test]
fn the_end_does_not_wait_for_a_second_look() {
    let test = Test::new("end-of-doubt");
    let path = test.known("1.txt");
    let away = test.at("2.txt");
    fs::rename(&path, &away).unwrap();
    test.library.wake(test.runtime.context(), true);
    std::thread::sleep(Duration::from_millis(150));
    let start = Instant::now();
    test.runtime.stop();
    assert!(start.elapsed() < Duration::from_millis(200));
    // Nothing was decided, and the next start finds it.
    let again = test.again();
    assert_eq!(again.noted(&path).as_deref(), Some("1.txt"));
    again.look();
    assert_eq!(again.noted(&away).as_deref(), Some("1.txt"));
}

/// Drives without a recycle bin leave nothing of it.
#[test]
fn a_file_that_was_replaced_for_good_does_not_come_back_as_the_new_one() {
    let test = Test::new("for-good");
    let (one, two) = (test.known("1.txt"), test.file("2.txt"));
    std::thread::sleep(Duration::from_millis(5));
    test.delete(&one);
    fs::rename(&two, &one).unwrap();
    test.happens(&[], &[(&two, &one)], &[]);
    test.look();
    assert_eq!(test.noted(&one), None);
}

#[test]
fn of_several_deleted_files_with_one_name_the_right_one_comes_back() {
    let test = Test::new("several");
    let path = test.known("a.txt");
    let second = test.file("b.txt");
    std::thread::sleep(Duration::from_millis(5));
    // The first one is deleted for good, the second one is older than that.
    test.delete(&path);
    test.happens(&[], &[], &[&path]);
    fs::rename(&second, &path).unwrap();
    test.happens(&[], &[(&second, &path)], &[]);
    test.note(&path, "b.txt");
    test.settle();
    let bin = test.at("bin");
    fs::rename(&path, &bin).unwrap();
    test.happens(&[], &[], &[&path]);
    fs::rename(&bin, &path).unwrap();
    test.restores(&[(&path, &path)], &[]);
    test.look();
    assert_eq!(test.noted(&path).as_deref(), Some("b.txt"));
    let removed = "SELECT count(*) FROM items WHERE removed_ms NOTNULL";
    assert_eq!(test.number(removed), 1);
}

#[test]
fn a_look_that_cannot_be_stored_is_repeated() {
    let test = Test::new("repeated");
    let path = test.known("1.txt");
    let away = test.at("2.txt");
    fs::rename(&path, &away).unwrap();
    test.library.wake(test.runtime.context(), true);
    std::thread::sleep(Duration::from_millis(150));
    // When the time comes to confirm the move, another process writes for so long that
    // waiting for it is not enough.
    let other = test.busy();
    std::thread::sleep(Duration::from_millis(2800));
    drop(other);
    test.settle();
    assert_eq!(test.noted(&away).as_deref(), Some("1.txt"));
}

#[test]
fn a_write_fails_when_what_has_happened_before_cannot_be_stored() {
    let test = Test::new("write-fails");
    let (one, two) = (test.known("1.txt"), test.at("2.txt"));
    test.set(
        "CREATE TRIGGER full BEFORE UPDATE OF key ON items
         BEGIN SELECT raise(ABORT, 'no space'); END",
    );
    fs::rename(&one, &two).unwrap();
    test.happens(&[], &[(&one, &two)], &[]);
    let (path, note) = (two.clone(), "new".into());
    assert!(test.ask::<SetItemNote>(SetNote { path, note }).is_err());
    // Reading goes on, without what has happened.
    assert_eq!(test.noted(&one).as_deref(), Some("1.txt"));
    test.settle();
    let data = Connection::open(test.database()).unwrap();
    data.execute_batch("DROP TRIGGER full").unwrap();
    test.note(&two, "new");
    assert_eq!(test.noted(&two).as_deref(), Some("new"));
    assert_eq!(test.noted(&one), None);
}

#[test]
fn only_the_number_tells_whether_an_older_note_is_for_the_same_file() {
    let test = Test::new("older");
    test.define(&["a", "b"]);
    let (one, two) = (test.known("1.txt"), test.at("2.txt"));
    test.assign(&one, "a");
    fs::rename(&one, &two).unwrap();
    test.assign(&two, "b");
    test.settle();
    test.look();
    let record = test.record(&two).unwrap();
    assert_eq!(record.tags, ["a", "b"]);
    assert_eq!(record.note.as_deref(), Some("1.txt"));

    // Nobody has looked at these while they were there. One was written before another file
    // replaced it, and one for the file that has moved there.
    let unknown = |note: &str, seconds: i64| {
        test.set(&format!(
            "UPDATE items SET unseen = 1, volume = NULL, file = NULL, created_ns = NULL,
                 changed_ms = changed_ms + {seconds} * 1000 WHERE note = '{note}'"
        ));
    };
    let (three, four) = (test.known("3.txt"), test.at("4.txt"));
    unknown("3.txt", -60);
    fs::rename(&two, &three).unwrap();
    test.look();
    assert_eq!(test.noted(&three).as_deref(), Some("1.txt"));
    let removed = "SELECT count(*) FROM items WHERE removed_ms NOTNULL";
    assert_eq!(test.number(removed), 1);

    fs::rename(&three, &four).unwrap();
    test.note(&four, "new");
    test.settle();
    unknown("new", 60);
    test.look();
    let record = test.record(&four).unwrap();
    assert_eq!(record.tags, ["a", "b"]);
    assert_eq!(record.note.as_deref(), Some("new"));
}

/// Random operations, compared with a map that does the same.
#[test]
fn many_operations_leave_every_note_with_its_file() {
    let test = Test::new("random");
    let mut state = 7_u32;
    let mut random = |below: usize| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) as usize % below
    };
    let folders = ["a", "b", r"a\c", r"b\d"];
    let mut notes = std::collections::BTreeMap::new();
    for i in 0..40 {
        let path = format!(r"D:\{}\{i}", folders[random(4)]);
        test.note(&path, &i.to_string());
        notes.insert(path, i.to_string());
    }
    test.set("UPDATE items SET volume = 1, file = CAST(note AS BLOB)");
    test.set("UPDATE items SET unseen = 0, changed_ms = 0");
    for _ in 0..300 {
        let all: Vec<String> = notes.keys().cloned().collect();
        let mut from: Vec<String> = (0..=random(4))
            .map(|_| all[random(all.len())].clone())
            .collect();
        from.sort();
        from.dedup();
        // To places of each other, to other files, or to new names.
        let to: Vec<String> = match random(3) {
            0 => from
                .iter()
                .cycle()
                .skip(1)
                .take(from.len())
                .cloned()
                .collect(),
            1 => {
                let first = random(all.len());
                let others = all.iter().cycle().skip(first).take(from.len());
                others.cloned().collect()
            }
            _ => {
                let folder = folders[random(4)];
                let new = random(1000);
                let names = 0..from.len();
                names
                    .map(|i| format!(r"D:\{folder}\new{new}-{i}"))
                    .collect()
            }
        };
        let moves: Vec<(&str, &str)> = from
            .iter()
            .map(String::as_str)
            .zip(to.iter().map(String::as_str))
            .collect();
        test.happens(&[], &moves, &[]);
        let moved: Vec<(String, String)> = from
            .iter()
            .zip(&to)
            .filter_map(|(from, to)| Some((to.clone(), notes.remove(from)?)))
            .collect();
        for to in &to {
            notes.remove(to);
        }
        notes.extend(moved);
        if notes.len() < 5 {
            break;
        }
    }
    for (path, note) in &notes {
        assert_eq!(test.noted(path).as_ref(), Some(note), "{path}");
    }
    let rows = "SELECT count(*) FROM items WHERE removed_ms ISNULL";
    assert_eq!(test.number(rows), notes.len() as i64);
}
