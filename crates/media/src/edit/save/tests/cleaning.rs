//! Which originals are removed, and above all which are not.

use super::*;
use gf_contracts::ops::ItemsChanged;
use gf_contracts::{TaskId, path_text};

impl Scratch {
    /// The tags of the photos that are kept.
    fn kept(&self) -> Vec<String> {
        let folder = std::fs::read_dir(self.folder.join("originals")).unwrap();
        let tag = |entry: io::Result<std::fs::DirEntry>| {
            let contents = std::fs::read(entry.unwrap().path()).ok()?;
            let tag = contents.strip_prefix(&photo("")[..])?;
            Some(String::from_utf8(tag.to_owned()).unwrap())
        };
        let mut tags: Vec<_> = folder.filter_map(tag).collect();
        tags.sort();
        tags
    }

    /// With this in the recycle bin.
    fn clean(&self, recycled: &[&Path]) {
        let places = recycled.iter().map(|path| place_of(path)).collect();
        self.saver.originals.clean(|| Some(places));
    }

    /// Number and bytes.
    fn usage(&self) -> (u64, usize) {
        let usage = self.saver.originals.usage().unwrap();
        (usage.count, usage.bytes.try_into().unwrap())
    }

    fn sql(&self, change: &str) {
        let database = self.folder.join("originals").join("originals.db");
        let database = rusqlite::Connection::open(database).unwrap();
        database.execute_batch(change).unwrap();
    }

    fn delete(&self, path: &Path) -> Vec<i64> {
        std::fs::remove_file(path).unwrap();
        self.saver.originals.follow(&ItemsChanged {
            task: TaskId(1),
            started_ms: 0,
            destination: None,
            created: vec![],
            moved: vec![],
            restored: vec![],
            removed: vec![path_text(path)],
        })
    }

    fn delete_for_good(&self, path: &Path) {
        let ended = self.delete(path);
        let originals = &self.saver.originals;
        originals.purge(&[path_text(path)], &ended);
    }

    /// As if everything until now had happened two days ago.
    fn wait(self) -> Self {
        let scratch = self.again();
        scratch.sql("UPDATE files SET ended = ended - 172800000");
        scratch
    }
}

#[test]
fn an_original_goes_when_the_picture_is_restored_and_nothing_can_be_undone() {
    let scratch = Scratch::new("restored");
    let (path, other) = (scratch.path("a.jpg"), scratch.path("b.jpg"));
    for (path, tag) in [(&path, "one"), (&other, "two")] {
        std::fs::write(path, photo(tag)).unwrap();
        scratch.turn(path).unwrap();
    }
    assert_eq!(scratch.usage(), (2, 2 * photo("one").len()));
    let restored = scratch.restore(&path).unwrap();
    // The edit can still be done again, which needs the original for the edit after it.
    scratch.clean(&[]);
    assert_eq!(scratch.kept(), ["one", "two"]);
    scratch.undo(&restored).unwrap();
    assert_eq!(scratch.edit_of(&path), Some(turned(1)));
    scratch.restore(&path).unwrap();

    let scratch = scratch.again();
    scratch.clean(&[]);
    assert_eq!(scratch.kept(), ["two"]);
    assert_eq!(scratch.usage(), (1, photo("two").len()));
    // Everything goes on as before.
    assert!(scratch.edited(&path).is_none());
    scratch.turn(&path).unwrap();
    for (path, tag) in [(&path, "one"), (&other, "two")] {
        scratch.restore(path).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), photo(tag));
    }
}

#[test]
fn an_original_stays_as_long_as_a_file_may_need_it() {
    let scratch = Scratch::new("needed");
    let turn = |name: &str| {
        let path = scratch.write(name, &photo(name));
        scratch.turn(&path).unwrap();
        path
    };
    let edited = turn("edited");
    // Changed twice by another program, with an edit in between.
    let changed = turn("changed");
    std::fs::write(&changed, photo("changed 2")).unwrap();
    scratch.turn(&changed).unwrap();
    std::fs::write(&changed, photo("changed 3")).unwrap();
    // Moved by another program, so nobody knows where it is.
    let moved = turn("moved");
    let elsewhere = scratch.path("elsewhere");
    std::fs::rename(&moved, &elsewhere).unwrap();
    // Restored, but a copy that was shown is still edited.
    let restored = turn("restored");
    let copy = scratch.path("copy");
    std::fs::copy(&restored, &copy).unwrap();
    assert!(scratch.edited(&copy).is_some());
    scratch.restore(&restored).unwrap();

    let all = ["changed", "changed 2", "edited", "moved", "restored"];
    let scratch = scratch.wait();
    scratch.clean(&[]);
    assert_eq!(scratch.kept(), all);
    let scratch = scratch.wait();
    for path in [&edited, &changed, &elsewhere, &copy] {
        assert!(scratch.edited(path).is_some(), "{path:?}");
        let copies = scratch.save(
            path,
            &Work::Restore {
                as_copy: true,
                version: None,
            },
        );
        let count = if path == &changed { 2 } else { 1 };
        assert_eq!(copies.unwrap().paths.len(), count);
    }
}

#[test]
fn an_original_goes_after_its_file_was_deleted_for_good() {
    let scratch = Scratch::new("deleted");
    let names = ["back", "bin", "gone", "in folder"];
    let paths = names.map(|name| scratch.path(name));
    for (path, name) in paths.iter().zip(names) {
        std::fs::write(path, photo(name)).unwrap();
        scratch.turn(path).unwrap();
    }
    let before = std::fs::read(&paths[0]).unwrap();
    let scratch = scratch.again();
    for path in &paths {
        scratch.delete(path);
    }
    // The recycle bin may not list them yet.
    scratch.clean(&[]);
    assert_eq!(scratch.kept(), names);
    let scratch = scratch.wait();
    // Without knowing what is in the recycle bin, nothing is removed.
    scratch.saver.originals.clean(|| None);
    assert_eq!(scratch.kept(), names);
    // Another program has put this one back.
    std::fs::write(&paths[0], &before).unwrap();
    scratch.clean(&[&paths[1], &paths[3]]);
    assert_eq!(scratch.kept(), ["back", "bin", "in folder"]);
    // The folder is in the recycle bin.
    scratch.clean(&[&scratch.folder.join("photos")]);
    assert_eq!(scratch.kept(), ["back", "bin", "in folder"]);
    scratch.clean(&[]);
    assert_eq!(scratch.kept(), ["back"]);
    assert_eq!(scratch.edit_of(&paths[0]), Some(turned(1)));
}

#[test]
fn nothing_is_removed_while_anything_is_unclear() {
    let scratch = Scratch::new("unclear");
    let path = scratch.write("a.jpg", &photo("one"));
    scratch.turn(&path).unwrap();
    scratch.restore(&path).unwrap();
    let mut scratch = scratch.again();
    // New files that nobody has looked at yet.
    scratch.sql("INSERT INTO created VALUES ('/somewhere')");
    scratch.clean(&[]);
    assert_eq!(scratch.kept(), ["one"]);
    scratch.sql("DELETE FROM created");
    // An exchange whose drive is not connected.
    scratch.sql(
        "INSERT INTO pending (path, temporary, backup, file)
         SELECT '/drive/a.jpg', '', '', max(id) FROM files",
    );
    scratch.clean(&[]);
    assert_eq!(scratch.kept(), ["one"]);
    scratch.sql("DELETE FROM pending");
    // The database comes from a backup, which may not know every file.
    scratch = scratch.again();
    let database = scratch.folder.join("originals").join("originals.db");
    std::fs::write(&database, vec![7; 40_000]).unwrap();
    scratch.clean(&[]);
    assert_eq!(scratch.kept(), ["one"]);
    // Another run of the application goes on at the same time.
    let scratch = scratch.again();
    scratch.sql("UPDATE originals SET pinned = 0");
    let second = Scratch::at(scratch.folder.clone());
    assert!(scratch.edited(&path).is_none());
    second.clean(&[]);
    assert_eq!(scratch.kept(), ["one"]);
    // It ends without tidying up, so that this one does.
    let mut second = second;
    second.stays = true;
    drop(second);
    // A file that is not known is not removed either.
    let foreign = scratch.folder.join("originals").join("foreign.jpg");
    std::fs::write(foreign, photo("foreign")).unwrap();
    scratch.clean(&[]);
    assert_eq!(scratch.kept(), ["foreign"]);
}

#[test]
fn an_original_goes_at_once_with_a_file_that_is_deleted_for_good() {
    let scratch = Scratch::new("purged");
    let turn = |name: &str| {
        let path = scratch.write(name, &photo(name));
        scratch.turn(&path).unwrap();
        path
    };
    let (gone, bin) = (turn("gone"), turn("bin"));
    let copied = turn("copied");
    let copy = scratch.path("copy");
    std::fs::copy(&copied, &copy).unwrap();
    assert!(scratch.edited(&copy).is_some());
    // Changed by another program, with an edit after it.
    let twice = turn("twice");
    std::fs::write(&twice, photo("twice 2")).unwrap();
    scratch.turn(&twice).unwrap();
    // Nothing belongs to its original any more, but the edit could be done again.
    let restored = turn("restored");
    scratch.restore(&restored).unwrap();

    scratch.delete(&bin);
    let all = ["bin", "copied", "gone", "restored", "twice", "twice 2"];
    assert_eq!(scratch.kept(), all);
    scratch.delete_for_good(&gone);
    let left = ["bin", "copied", "restored", "twice", "twice 2"];
    assert_eq!(scratch.kept(), left);
    scratch.delete_for_good(&twice);
    assert_eq!(scratch.kept(), ["bin", "copied", "restored"]);
    scratch.delete_for_good(&restored);
    scratch.delete_for_good(&copied);
    // The copy still needs it.
    assert_eq!(scratch.kept(), ["bin", "copied"]);
    assert_eq!(scratch.edit_of(&copy), Some(turned(1)));
    scratch.delete_for_good(&copy);
    assert_eq!(scratch.kept(), ["bin"]);
}

#[test]
fn deleting_for_good_removes_nothing_that_somebody_may_need() {
    let scratch = Scratch::new("not-purged");
    // Two files with the same contents share the original. The edit of one was undone and
    // could be done again.
    let (one, other) = (scratch.path("a"), scratch.path("b"));
    for path in [&one, &other] {
        std::fs::write(path, photo("shared")).unwrap();
    }
    scratch.turn(&one).unwrap();
    let edited = scratch.turn(&other).unwrap();
    assert_eq!(scratch.kept(), ["shared"]);
    let undone = scratch.undo(&edited).unwrap();
    scratch.delete_for_good(&one);
    assert_eq!(scratch.kept(), ["shared"]);
    scratch.undo(&undone).unwrap();
    assert_eq!(scratch.edit_of(&other), Some(turned(1)));

    // Deleted to the recycle bin before another file at the same path was deleted for good.
    let path = scratch.path("c");
    std::fs::write(&path, photo("first")).unwrap();
    scratch.turn(&path).unwrap();
    scratch.delete(&path);
    std::fs::write(&path, photo("second")).unwrap();
    scratch.turn(&path).unwrap();
    scratch.delete_for_good(&path);
    assert_eq!(scratch.kept(), ["first", "shared"]);

    // A file is there again.
    std::fs::write(&path, photo("third")).unwrap();
    scratch.turn(&path).unwrap();
    let contents = std::fs::read(&path).unwrap();
    let ended = scratch.delete(&path);
    std::fs::write(&path, contents).unwrap();
    let purge = |scratch: &Scratch| {
        let originals = &scratch.saver.originals;
        originals.purge(&[path_text(&path)], &ended);
    };
    purge(&scratch);
    assert_eq!(scratch.kept(), ["first", "shared", "third"]);
    std::fs::remove_file(&path).unwrap();

    // Nobody has looked yet whether a new file is a copy. Afterwards it goes.
    scratch.sql("INSERT INTO created VALUES ('/somewhere')");
    purge(&scratch);
    assert_eq!(scratch.kept(), ["first", "shared", "third"]);
    scratch.sql("DELETE FROM created");
    let scratch = scratch.again();
    scratch.saver.originals.remove_purged();
    assert_eq!(scratch.kept(), ["first", "shared"]);
}

#[test]
fn clearing_removes_every_original_and_leaves_the_pictures_alone() {
    let scratch = Scratch::new("cleared");
    let usage = || scratch.usage();
    assert_eq!(usage(), (0, 0));
    assert_eq!(scratch.saver.originals.clear().unwrap().count, 0);
    assert!(!scratch.folder.join("originals").exists());

    let path = scratch.write("a.jpg", &photo("one"));
    scratch.turn(&path).unwrap();
    std::fs::write(&path, photo("two")).unwrap();
    scratch.turn(&path).unwrap();
    let contents = std::fs::read(&path).unwrap();
    // One that a damaged database has forgotten.
    let forgotten = scratch.folder.join("originals").join("forgotten.jpg");
    std::fs::write(forgotten, photo("forgotten")).unwrap();
    let both = (2, 2 * photo("one").len());
    assert_eq!(usage(), both);
    let cleared = scratch.saver.originals.clear().unwrap();
    assert_eq!((cleared.count, cleared.bytes), (2, both.1 as u64));
    assert_eq!(usage(), (0, 0));
    assert!(scratch.kept().is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), contents);
    assert!(scratch.edited(&path).is_none());
    // Neither the database nor its backup says which files there were.
    for file in std::fs::read_dir(scratch.folder.join("originals")).unwrap() {
        let contents = std::fs::read(file.unwrap().path()).unwrap_or_default();
        assert!(!contents.windows(5).any(|part| part == b"a.jpg"));
    }

    // The picture as it is now is the original of the next edit.
    scratch.turn(&path).unwrap();
    assert_eq!(scratch.edit_of(&path), Some(turned(1)));
    scratch.restore(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), contents);
}

#[test]
fn an_edit_that_was_begun_from_a_cleared_original_is_not_saved() {
    let scratch = Scratch::new("seen");
    let path = scratch.write("a.jpg", &photo("one"));
    let stamp = || location::look(&path, &|| {}).unwrap().stamp();
    let seen = || {
        let kept = scratch.saver.originals.of_file(&path, &CancelToken::new());
        Seen::write(&stamp(), kept.unwrap().and_then(|kept| kept.start()))
    };
    let save = |work: Work, seen: &str| {
        let version = Some(seen.to_owned());
        let work = match work {
            Work::Apply { change, mode, .. } => Work::Apply {
                change,
                mode,
                version,
            },
            _ => Work::Restore {
                as_copy: false,
                version,
            },
        };
        scratch.save(&path, &work)
    };
    let restoring = || Work::Restore {
        as_copy: false,
        version: None,
    };
    let first = seen();
    assert_eq!(first, stamp());
    save(replacing(turned(1)), &first).unwrap();
    assert_eq!(code(save(restoring(), &first)), ErrorCode::Changed);
    let edited = seen();
    assert_ne!(edited, stamp());
    let contents = std::fs::read(&path).unwrap();

    scratch.saver.originals.clear().unwrap();
    let adjusting = Work::Apply {
        change: EditChange::Adjust {
            adjust: brighter().adjust,
        },
        mode: SaveMode::Replace,
        version: None,
    };
    let copying = copying(turned(2), None);
    for work in [replacing(turned(2)), copying, adjusting, restoring()] {
        assert_eq!(code(save(work, &edited)), ErrorCode::Changed);
    }
    assert_eq!(scratch.names(), ["a.jpg"]);
    assert_eq!(std::fs::read(&path).unwrap(), contents);
    // Loaded again, everything goes on.
    save(replacing(turned(2)), &seen()).unwrap();
    save(restoring(), &seen()).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), contents);

    // Turning means the picture as it is, whatever it came from.
    save(turning(), &seen()).unwrap();
    let edited = seen();
    scratch.saver.originals.clear().unwrap();
    save(turning(), &edited).unwrap();
}
