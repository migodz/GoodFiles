//! Whether something is stored for a file or for a folder.

use super::*;

impl Test {
    fn is_folder(&self, path: &str) -> Option<bool> {
        self.record(path).unwrap().folder
    }

    fn favorite_folders(&self) -> Vec<Option<bool>> {
        let found = self.ask::<GetFavorites>(Empty {}).unwrap();
        found.items.into_iter().map(|item| item.folder).collect()
    }
}

#[test]
fn it_is_known_what_is_a_folder_or_was_one() {
    let test = Test::new("kinds");
    let (file, folder) = (test.file("F.x/1.txt"), test.at("F.x"));
    let unknown = r"D:\gone";
    for path in [&file[..], &folder, unknown] {
        test.note(path, "x");
    }
    test.set_favorites(&[&file, &folder, unknown]);
    test.settle();
    let is_right = |test: &Test, file: &str, folder: &str| {
        assert_eq!(test.is_folder(file), Some(false));
        assert_eq!(test.is_folder(folder), Some(true));
        assert_eq!(test.is_folder(unknown), None);
        assert_eq!(test.favorite_folders(), [Some(false), Some(true), None]);
    };
    is_right(&test, &file, &folder);

    // Renamed by another application, moved to a drive that is not there, and deleted.
    let renamed = test.at("G");
    fs::rename(&folder, &renamed).unwrap();
    test.look();
    is_right(&test, &test.at("G/1.txt"), &renamed);
    test.happens(&[], &[(&renamed, r"E:\G")], &[]);
    test.look();
    let moved = format!(r"E:\G{}", &test.at("G/1.txt")[renamed.len()..]);
    is_right(&test, &moved, r"E:\G");
    test.happens(&[], &[(r"E:\G", &renamed)], &[]);
    fs::remove_dir_all(&renamed).unwrap();
    test.look();
    assert!(test.number(MISSING) >= 2);
    is_right(&test, &test.at("G/1.txt"), &renamed);
    test.runtime.stop();
    is_right(&test.again(), &test.at("G/1.txt"), &renamed);
}

#[test]
fn whoever_shows_an_item_is_told_that_it_is_a_folder() {
    let test = Test::new("kinds-told");
    let folder = text(&test.folder);
    test.note(&folder, "x");
    test.set_favorites(&[&folder]);
    test.settle();
    // As if nobody had looked yet.
    for table in ["items", "favorites"] {
        test.set(&format!("UPDATE {table} SET folder = NULL, unseen = 1"));
    }
    test.events();
    test.look();
    let events = test.events();
    assert!(events.iter().any(|event| event.paths == [folder.clone()]));
    assert!(events.iter().any(|event| event.favorites));
    test.look();
    assert!(test.events().is_empty());
}

#[test]
fn a_folder_in_place_of_a_file_is_one() {
    let test = Test::new("kinds-replaced");
    let path = test.known("a");
    test.set_favorites(&[&path]);
    test.settle();
    assert_eq!(test.is_folder(&path), Some(false));
    test.delete(&path);
    fs::create_dir(&path).unwrap();
    test.look();
    assert_eq!(test.is_folder(&path), Some(true));
    assert_eq!(test.favorite_folders(), [Some(true)]);
}

#[test]
fn nothing_is_looked_at_to_answer_whether_it_is_a_folder() {
    let test = Test::new("kinds-far");
    let far = test.folder.join("far");
    fs::create_dir(&far).unwrap();
    pretend::far(&far, true);
    let path = text(&far);
    test.note(&path, "x");
    test.set_favorites(&[&path]);
    test.settle();
    assert_eq!(test.is_folder(&path), None);
    assert_eq!(test.favorite_folders(), [None]);
    assert_eq!(pretend::looks(&far), 0);
}

/// Of two rows for one file, one can know more.
#[test]
fn what_was_known_stays_when_two_notes_come_together() {
    let test = Test::new("kinds-united");
    for path in [r"D:\F", r"D:\G"] {
        test.note(path, path);
        test.set_favorites(&[r"D:\F", r"D:\G"]);
    }
    test.settle();
    test.happens(&[], &[], &[r"D:\F"]);
    test.note(r"D:\F", "new");
    test.set_favorites(&[r"D:\G", r"D:\F"]);
    test.settle();
    for table in ["items", "favorites"] {
        let new = "path = 'D:\\F' AND removed_ms IS NULL";
        test.set(&format!("UPDATE {table} SET folder = 1 WHERE {new}"));
    }
    test.restores(&[(r"D:\F", r"D:\F")], &[]);
    assert_eq!(test.is_folder(r"D:\F"), Some(true));
    let known = test.favorite_folders();
    assert_eq!(
        known.iter().filter(|known| **known == Some(true)).count(),
        1
    );
}
