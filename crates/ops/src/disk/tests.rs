//! What [`Disk`] promises, with the real disk of this system, and what [`Faulty`] pretends.

use super::faulty::{Fault, Faulty};
use super::*;
use crate::paths::exact;
use gf_contracts::{ErrorCode, ErrorInfo};
use std::fs;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

const READ_ONLY: u32 = 1;

struct Place {
    root: PathBuf,
    disk: std::sync::Arc<dyn Disk>,
}

impl Place {
    fn new() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        // The time as well, because process numbers come back.
        let now = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let name = format!("gf-disk-promise-{}-{number}-{now}", std::process::id());
        let root = exact(&std::env::temp_dir().join(name)).unwrap();
        fs::create_dir(&root).unwrap();
        Self {
            root,
            disk: system(),
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn put(&self, name: &str, text: &str) -> PathBuf {
        let path = self.at(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.at(name);
        self.disk.create_folder(&path, None).unwrap();
        path
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.at(name)).unwrap()
    }

    fn names(&self) -> Vec<String> {
        let items = self.disk.list(&self.root).unwrap().into_iter();
        let mut names: Vec<String> = items.map(|(n, _)| n.into_string().unwrap()).collect();
        names.sort();
        names
    }

    /// Links to a file and a folder, and a link that leads nowhere. `None` where this user may
    /// not create any, which is never so in CI.
    fn links(&self) -> Option<[PathBuf; 3]> {
        #[cfg(not(windows))]
        use std::os::unix::fs::{symlink as symlink_dir, symlink as symlink_file};
        #[cfg(windows)]
        use std::os::windows::fs::{symlink_dir, symlink_file};
        let [file, folder, nowhere] = ["to file", "to folder", "to nothing"].map(|n| self.at(n));
        let made = symlink_file("file", &file)
            .and_then(|()| symlink_dir("folder", &folder))
            .and_then(|()| symlink_file("nothing", &nowhere));
        if let Err(error) = made {
            assert!(std::env::var_os("CI").is_none(), "{error}");
            return None;
        }
        // Wine creates something else in its place.
        let link = |path: &PathBuf| fs::symlink_metadata(path).is_ok_and(|d| d.is_symlink());
        let made = [file, folder, nowhere];
        made.iter().all(link).then_some(made)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn go(_: u64) -> Result<()> {
    Ok(())
}

fn age(path: &Path, time: SystemTime) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

#[test]
fn a_taken_name_is_never_overwritten() {
    let place = Place::new();
    let (a, b) = (place.put("a", "a"), place.put("b", "b"));
    let folder = place.folder("folder");
    for taken in [&b, &folder] {
        let error = place.disk.copy(&a, taken, &mut go).unwrap_err();
        assert_eq!(error.code, ErrorCode::AlreadyExists);
        assert_eq!(error.path, Some(crate::paths::shown(taken)));
        let error = place.disk.rename(&a, taken).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        let error = place.disk.create_folder(taken, None).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    }
    assert_eq!((place.text("a"), place.text("b")), ("a".into(), "b".into()));
    place.disk.replace(&a, &b).unwrap();
    assert_eq!(place.names(), ["b", "folder"]);
    assert_eq!(place.text("b"), "a");
}

#[test]
fn a_copy_that_fails_leaves_nothing_and_names_the_right_side() {
    let place = Place::new();
    let a = place.put("a", &"x".repeat(3 << 20));
    let cancelled = || Err(ErrorInfo::new(ErrorCode::Cancelled));
    // At the first step, and after everything was written.
    for end in [0, 3 << 20] {
        let mut done = 0;
        let mut step = |bytes| {
            done += bytes;
            if done >= end { cancelled() } else { Ok(()) }
        };
        let error = place.disk.copy(&a, &place.at("b"), &mut step).unwrap_err();
        assert_eq!(error.code, ErrorCode::Cancelled);
        assert_eq!(place.names(), ["a"], "{end}");
    }
    let small = place.put("small", "1");
    let result = place
        .disk
        .copy(&small, &place.at("b"), &mut |_| cancelled());
    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
    assert_eq!(place.names(), ["a", "small"]);

    let wrong = |from: &Path, to: &Path| {
        let error = place.disk.copy(from, to, &mut go).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        error.path.unwrap()
    };
    let nowhere = place.at("none").join("b");
    assert_eq!(wrong(&a, &nowhere), crate::paths::shown(&nowhere));
    let missing = place.at("missing");
    assert_eq!(
        wrong(&missing, &place.at("b")),
        crate::paths::shown(&missing)
    );
}

#[test]
fn a_folder_has_changed_when_another_one_has_its_name() {
    let folder = |number: Option<u128>, created| Facts {
        kind: ItemKind::Folder,
        size: 0,
        modified: 1,
        created,
        attributes: 0,
        id: number.map(|file| FileId { volume: 1, file }),
    };
    let before = folder(Some(1), 5);
    let filled = Facts {
        modified: 9,
        ..before
    };
    assert!(filled.is_still(&before));
    assert!(!folder(Some(2), 5).is_still(&before));
    // Where items have no numbers.
    let before = folder(None, 5);
    assert!(folder(None, 5).is_still(&before));
    assert!(!folder(None, 6).is_still(&before));
    let file = Facts {
        kind: ItemKind::File,
        ..before
    };
    assert!(!file.is_still(&before) && !before.is_still(&file));
}

#[test]
fn a_copy_has_the_contents_the_date_and_the_attributes() {
    let place = Place::new();
    let a = place.put("a", "text");
    age(&a, SystemTime::now() - Duration::from_secs(5000));
    place.disk.set_attributes(&a, READ_ONLY).unwrap();
    let facts = place.disk.facts(&a).unwrap();
    assert_eq!(facts.attributes & READ_ONLY, READ_ONLY);
    let b = place.at("b");
    let mut bytes = 0;
    let mut step = |more| {
        bytes += more;
        Ok(())
    };
    place.disk.copy(&a, &b, &mut step).unwrap();
    assert_eq!(bytes, 4);
    let copy = place.disk.facts(&b).unwrap();
    assert!(copy.same_state(&facts) && !copy.is_still(&facts));
    assert_eq!(copy.attributes & READ_ONLY, READ_ONLY);
    assert!(place.disk.same_contents(&a, &b, &mut go).unwrap());
    for path in [&a, &b] {
        place.disk.set_attributes(path, 0).unwrap();
        let now = place.disk.facts(path).unwrap();
        assert_eq!(now.attributes & READ_ONLY, 0);
        assert!(now.is_still(if path == &a { &facts } else { &copy }));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&a).unwrap().permissions().mode();
        assert_eq!(mode & 0o022, 0, "only the owner may write again");
    }

    let folder = place.folder("folder");
    let like = Facts {
        attributes: READ_ONLY,
        ..facts
    };
    place.disk.finish_folder(&folder, &like).unwrap();
    let done = place.disk.facts(&folder).unwrap();
    assert_eq!(done.modified, facts.modified);
    assert_eq!(done.attributes & READ_ONLY, READ_ONLY);
    place.disk.set_attributes(&folder, 0).unwrap();
}

#[test]
fn files_and_empty_folders_can_be_flushed_together() {
    let place = Place::new();
    let mut paths: Vec<_> = (0..300)
        .map(|i| place.put(&format!("{i}"), "text"))
        .collect();
    paths.push(place.folder("empty"));
    let read_only = place.put("read-only", "text");
    place.disk.set_attributes(&read_only, READ_ONLY).unwrap();
    paths.push(read_only.clone());
    let all: Vec<&Path> = paths.iter().map(|path| &**path).collect();
    place.disk.flush(&all).unwrap();
    // Still protected.
    let facts = place.disk.facts(&read_only).unwrap();
    assert_eq!(facts.attributes & READ_ONLY, READ_ONLY);
    place.disk.flush(&[&place.at("missing")]).unwrap_err();
}

#[test]
fn a_drive_that_stores_everything_keeps_everything() {
    let place = Place::new();
    let (original, copy) = (place.put("a", "text"), place.at("b"));
    #[cfg(windows)]
    {
        // Not with `join`, which would take the letter for a drive.
        let mut note = original.clone().into_os_string();
        note.push(":note");
        fs::write(note, "a note").unwrap();
    }
    place.disk.copy(&original, &copy, &mut go).unwrap();
    assert!(place.disk.keeps_all(&original, &copy).unwrap());
}

#[test]
fn only_the_file_that_was_seen_is_deleted() {
    let place = Place::new();
    let a = place.put("a", "one");
    let now = SystemTime::now();
    age(&a, now);
    let facts = place.disk.facts(&a).unwrap();
    let refused = |what: &str| {
        let error = place.disk.remove_file(&a, &facts).unwrap_err();
        assert_eq!(error.code, ErrorCode::Changed, "{what}");
        assert!(a.exists(), "{what}");
    };
    fs::write(&a, "one more").unwrap();
    age(&a, now);
    refused("size");
    fs::write(&a, "two").unwrap();
    age(&a, now + Duration::from_secs(5));
    refused("date");
    age(&a, now);

    // Another file of the same size and date has taken the name.
    let b = place.put("b", "new");
    age(&b, now);
    place.disk.rename(&a, &place.at("elsewhere")).unwrap();
    place.disk.rename(&b, &a).unwrap();
    refused("another file");
    fs::remove_file(&a).unwrap();
    place.disk.rename(&place.at("elsewhere"), &a).unwrap();
    place.disk.remove_file(&a, &facts).unwrap();
    assert!(place.names().is_empty());

    let folder = place.folder("folder");
    let facts = place.disk.facts(&folder).unwrap();
    assert!(place.disk.remove_file(&folder, &facts).is_err());
    let inside = folder.join("x");
    fs::write(&inside, "").unwrap();
    assert!(place.disk.remove_folder(&folder).is_err());
    fs::remove_file(inside).unwrap();
    place.disk.remove_folder(&folder).unwrap();
}

#[test]
fn links_are_not_followed() {
    let place = Place::new();
    let file = place.put("file", "text");
    let folder = place.folder("folder");
    fs::write(folder.join("inside"), "").unwrap();
    let Some(links) = place.links() else { return };
    let before = [&file, &folder].map(|path| place.disk.facts(path).unwrap());
    // Somewhere else, so that the copies lead to other places.
    let other = place.folder("other");
    fs::write(other.join("file"), "TEXT").unwrap();
    for (number, link) in links.iter().enumerate() {
        let facts = place.disk.facts(link).unwrap();
        let folder = number == 1;
        assert_eq!(facts.kind, ItemKind::Link { folder }, "{link:?}");
        let copy = other.join(link.file_name().unwrap());
        place.disk.copy(link, &copy, &mut go).unwrap();
        assert_eq!(fs::read_link(&copy).unwrap(), fs::read_link(link).unwrap());
        assert!(place.disk.same_contents(link, &copy, &mut go).unwrap());
        assert!(!place.disk.same_contents(link, &file, &mut go).unwrap());
        let next = &links[(number + 1) % 3];
        assert!(!place.disk.same_contents(link, next, &mut go).unwrap());
        place.disk.flush(&[&copy]).unwrap();
        let set = place.disk.set_attributes(link, READ_ONLY);
        assert_eq!(set.is_ok(), cfg!(windows), "{set:?}");
        let facts = place.disk.facts(&copy).unwrap();
        assert!(place.disk.remove_folder(&copy).is_err());
        place.disk.remove_file(&copy, &facts).unwrap();
        assert!(fs::symlink_metadata(&copy).is_err());
    }
    let after = [&file, &folder].map(|path| place.disk.facts(path).unwrap());
    assert_eq!(after, before);
    assert!(folder.join("inside").exists());
}

/// A disk whose step number `at` fails.
#[cfg(windows)]
fn faulty(at: usize, fault: Fault) -> Faulty<windows::WindowsDisk> {
    Faulty::new(windows::WindowsDisk, at, fault)
}

#[cfg(not(windows))]
fn faulty(at: usize, fault: Fault) -> Faulty<portable::Portable> {
    Faulty::new(portable::Portable::new(None), at, fault)
}

#[test]
fn contents_that_were_not_flushed_are_lost_wherever_they_went() {
    type Change = fn(&Place, &dyn Disk) -> PathBuf;
    let changes: [(&str, Change); 4] = [
        ("copy", |place, _| place.at("new")),
        ("rename", |place, disk| {
            disk.rename(&place.at("new"), &place.at("named")).unwrap();
            place.at("named")
        }),
        ("replace", |place, disk| {
            disk.replace(&place.at("new"), &place.at("old")).unwrap();
            place.at("old")
        }),
        ("folder", |place, disk| {
            disk.rename(&place.at("new"), &place.at("folder").join("x"))
                .unwrap();
            disk.rename(&place.at("folder"), &place.at("moved"))
                .unwrap();
            place.at("moved").join("x")
        }),
    ];
    for (name, change) in changes {
        for flushed in [false, true] {
            let place = Place::new();
            let source = place.put("source", "0123456789");
            place.put("old", "old");
            place.folder("folder");
            let disk = faulty(6, Fault::Crash);
            disk.copy(&source, &place.at("new"), &mut go).unwrap();
            let last = change(&place, &disk);
            if flushed {
                disk.flush(&[&last]).unwrap();
            }
            while !disk.crashed() {
                let _ = disk.facts(&source);
            }
            let text = fs::read_to_string(&last).unwrap();
            let wanted = if flushed { "0123456789" } else { "01234" };
            assert_eq!(text, wanted, "{name}, {flushed}");
            assert!(disk.rename(&source, &place.at("later")).is_err());
        }
    }
}

#[test]
fn a_crash_while_copying_touches_only_the_copy() {
    let place = Place::new();
    let file = place.put("file", "0123456789");
    let taken = place.put("taken", "taken");
    let crash = |from: &Path, to: &Path| {
        let result = faulty(1, Fault::Crash).copy(from, to, &mut go);
        assert!(result.is_err());
    };
    crash(&file, &place.at("copy"));
    assert_eq!(place.text("copy"), "half");
    crash(&file, &taken);
    assert_eq!(place.text("taken"), "taken");
    place.folder("folder");
    if let Some([link, ..]) = place.links() {
        crash(&link, &place.at("link copy"));
        assert!(fs::symlink_metadata(place.at("link copy")).is_err());
        let disk = faulty(2, Fault::Crash);
        disk.copy(&link, &place.at("link copy"), &mut go).unwrap();
        assert!(disk.facts(&file).is_err() && disk.crashed());
    }
    assert_eq!(place.text("file"), "0123456789");
}

#[test]
fn an_error_while_copying_comes_after_the_beginning() {
    let place = Place::new();
    for text in ["", "0123456789"] {
        let file = place.put("file", text);
        let disk = faulty(1, Fault::Error(ErrorKind::StorageFull));
        let error = disk.copy(&file, &place.at("copy"), &mut go).unwrap_err();
        assert_eq!(error.code, ErrorCode::DiskFull);
        assert_eq!(place.names(), ["file"]);
        disk.copy(&file, &place.at("copy"), &mut go).unwrap();
        fs::remove_file(place.at("copy")).unwrap();
    }
}

#[test]
fn a_list_has_every_item_as_its_facts_tell_it() {
    let place = Place::new();
    let folder = place.folder("folder");
    // More than the system hands over at once.
    for number in 0..700 {
        let name = format!("{number} {}", "名".repeat(number % 80));
        fs::write(folder.join(name), "x".repeat(number % 7)).unwrap();
    }
    place.folder("folder/inner");
    place.put("folder/read only", "x");
    let locked = place.at("folder/read only");
    place.disk.set_attributes(&locked, READ_ONLY).unwrap();
    let judged = place.disk.facts(&folder).unwrap();
    let plain = place.disk.list(&folder).unwrap();
    let numbered = place.disk.list_judged(&folder, &judged).unwrap();
    assert_eq!((plain.len(), numbered.len()), (702, 702));
    for ((name, plain), (other, numbered)) in plain.iter().zip(&numbered) {
        let facts = place.disk.facts(&folder.join(name)).unwrap();
        assert_eq!((name, facts), (other, *numbered));
        assert_eq!(Facts { id: None, ..facts }, *plain);
    }
    assert_eq!(place.disk.list(&place.folder("empty")).unwrap(), []);
    let missing = place.disk.list(&place.at("gone")).unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    assert!(place.disk.list(&locked).is_err());
    place.disk.set_attributes(&locked, 0).unwrap();
}

#[test]
fn a_folder_is_only_listed_through_a_link_when_that_is_wanted() {
    let place = Place::new();
    place.folder("folder");
    place.put("folder/a", "a");
    place.put("file", "");
    let Some([_, link, _]) = place.links() else {
        return;
    };
    let error = place.disk.list(&link).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotADirectory);
    let found = place.disk.list_followed(&link).unwrap();
    assert_eq!(found, place.disk.list(&place.at("folder")).unwrap());
    let judged = place.disk.facts(&place.at("folder")).unwrap();
    let error = place.disk.list_judged(&link, &judged).unwrap_err();
    assert_eq!(error.code, ErrorCode::Changed);
}

#[test]
fn what_took_the_name_of_a_judged_item_stays_as_it_is() {
    let place = Place::new();
    for name in ["a", "b"] {
        place.folder(name);
    }
    let judged = place.disk.facts(&place.at("a")).unwrap();
    // The contents may change.
    place.put("a/x", "x");
    assert_eq!(
        place
            .disk
            .list_judged(&place.at("a"), &judged)
            .unwrap()
            .len(),
        1
    );
    fs::remove_file(place.at("a/x")).unwrap();
    fs::rename(place.at("a"), place.at("c")).unwrap();
    fs::rename(place.at("b"), place.at("a")).unwrap();
    let a = place.at("a");
    let code = |error: ErrorInfo| error.code;
    let disk = &place.disk;
    let changed = ErrorCode::Changed;
    assert_eq!(disk.list_judged(&a, &judged).map_err(code), Err(changed));
    let set = disk.set_attributes_judged(&a, &judged, READ_ONLY);
    assert_eq!(set.map_err(code), Err(changed));
    let removed = disk.remove_folder_judged(&a, &judged);
    assert_eq!(removed.map_err(code), Err(changed));
    assert_eq!(place.names(), ["a", "c"]);
    // By its new name it is the same.
    let c = place.at("c");
    disk.set_attributes_judged(&c, &judged, 0).unwrap();
    disk.remove_folder_judged(&c, &judged).unwrap();
    assert_eq!(place.names(), ["a"]);
}
