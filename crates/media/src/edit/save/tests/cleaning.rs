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

    fn sql(&self, change: &str) {
        let database = self.folder.join("originals").join("originals.db");
        let database = rusqlite::Connection::open(database).unwrap();
        database.execute_batch(change).unwrap();
    }

    fn delete(&self, path: &Path) {
        std::fs::remove_file(path).unwrap();
        self.saver.originals.follow(&ItemsChanged {
            task: TaskId(1),
            started_ms: 0,
            destination: None,
            created: vec![],
            moved: vec![],
            restored: vec![],
            removed: vec![path_text(path)],
        });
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
    let size = scratch.saver.originals.size();
    let both = photo("one").len() + photo("two").len();
    assert!(size > u64::try_from(both).unwrap());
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
    assert!(scratch.saver.originals.size() < size);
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
        let copies = scratch.save(path, &Work::Restore { as_copy: true });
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
