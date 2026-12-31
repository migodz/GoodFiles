//! These tests recycle and purge only what they created. They need the shell of Windows.

use super::*;
use crate::disk::windows::WindowsDisk;
use crate::recycle::Recycled;
use crate::recycle::records::{Check, listed, read_listed};
use std::process::Command;
use std::sync::Mutex;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("gf-ops-recycle-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        // Left behind by a run that was stopped.
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(std::fs::canonicalize(folder).unwrap())
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, name).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn list(root: PathBuf, check: Check<'_>) -> Result<Vec<Recycled>> {
    read_listed(&listed(&[root])?, check)
}

#[test]
fn an_item_goes_to_the_bin_and_comes_back() {
    let folder = Folder::new("back");
    let file = folder.file("报告 (1).txt");
    let locked = folder.file("只读.txt");
    let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&locked, permissions).unwrap();
    let inner = folder.0.join("相册");
    std::fs::create_dir(&inner).unwrap();
    std::fs::write(inner.join("a.jpg"), "123").unwrap();

    for path in [&file, &locked, &inner] {
        let place = recycle(path).unwrap();
        assert!(!exists(path) && exists(&place), "{place:?}");
        // The identifier survives the way to the interface and back.
        assert_eq!(super::place(&shown(&place)).unwrap(), place);

        let listed = list(root_of(path).unwrap(), &|| Ok(())).unwrap();
        let item = listed.iter().find(|item| item.place == place).unwrap();
        assert_eq!(item.original, *path);
        assert_eq!(item.folder, path == &inner);
        assert!(item.deleted > 0);

        // The name is taken: nothing is replaced and the item stays in the bin.
        std::fs::write(path, "new").unwrap();
        let taken = unrecycle(&place, path).unwrap_err();
        assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(path).unwrap(), b"new");
        std::fs::remove_file(path).unwrap();

        unrecycle(&place, path).unwrap();
        assert!(exists(path) && !exists(&place));
        assert!(!exists(&record_of(&place).unwrap()));
    }
    assert_eq!(std::fs::read(inner.join("a.jpg")).unwrap(), b"123");
    let stopped = list(
        root_of(&file).unwrap(),
        &|| Err(ErrorCode::Cancelled.into()),
    );
    assert_eq!(stopped.unwrap_err().code, ErrorCode::Cancelled);
    let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
    assert!(permissions.readonly());
    #[expect(clippy::permissions_set_readonly_false, reason = "Windows only")]
    permissions.set_readonly(false);
    std::fs::set_permissions(&locked, permissions).unwrap();
}

#[test]
fn a_link_is_recycled_without_what_it_leads_to() {
    let folder = Folder::new("junction");
    let kept = folder.0.join("kept");
    std::fs::create_dir(&kept).unwrap();
    std::fs::write(kept.join("file"), "1").unwrap();
    let linked = Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J", "link", "kept"])
        .current_dir(&*shown(&folder.0))
        .output()
        .unwrap();
    assert!(linked.status.success(), "{linked:?}");
    let link = folder.0.join("link");
    match recycle(&link) {
        Ok(place) => {
            assert!(!exists(&link));
            assert!(std::fs::symlink_metadata(&place).unwrap().is_symlink());
            unrecycle(&place, &link).unwrap();
        }
        Err(error) => assert_eq!(error.code, ErrorCode::NoRecycleBin, "{error:?}"),
    }
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(std::fs::read(kept.join("file")).unwrap(), b"1");
    assert_eq!(std::fs::read(link.join("file")).unwrap(), b"1");
    std::fs::remove_dir(link).unwrap();
}

#[test]
fn purging_deletes_one_item_and_nothing_a_link_leads_to() {
    let folder = Folder::new("purge");
    let kept = folder.0.join("kept");
    std::fs::create_dir(&kept).unwrap();
    std::fs::write(kept.join("file"), "").unwrap();
    let doomed = folder.0.join("doomed");
    std::fs::create_dir(&doomed).unwrap();
    let linked = Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J", "link", "..\\kept"])
        .current_dir(&*shown(&doomed))
        .output()
        .unwrap();
    assert!(linked.status.success(), "{linked:?}");
    let place = recycle(&doomed).unwrap();

    let mut stop = || Err(ErrorCode::Cancelled.into());
    assert!(delete(&WindowsDisk, &place, &mut stop).is_err());
    assert!(exists(&place));
    delete(&WindowsDisk, &place, &mut || Ok(())).unwrap();
    assert!(!exists(&place) && !exists(&record_of(&place).unwrap()));
    assert!(exists(&kept.join("file")));
    // Paths outside of the bin are never purged.
    let error = super::place(&shown(&kept)).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
}

#[test]
fn an_item_that_the_shell_would_confuse_stays() {
    let folder = Folder::new("exact");
    let plain = folder.file("a");
    for name in ["a ", "a.", "NUL"] {
        let odd = folder.file(name);
        let error = recycle(&odd).unwrap_err();
        assert_eq!(error.code, ErrorCode::NoRecycleBin, "{name:?}");
        assert!(exists(&odd) && exists(&plain), "{name:?}");
        std::fs::remove_file(odd).unwrap();
    }
    let gone = recycle(&folder.0.join("gone")).unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    let drive = recycle(&root_of(&folder.0).unwrap()).unwrap_err();
    assert_eq!(drive.code, ErrorCode::InvalidRequest);
}

#[test]
fn a_long_path_is_recycled_or_refused_but_never_lost() {
    let folder = Folder::new("long");
    let deep = folder.0.join("长".repeat(120)).join("径".repeat(120));
    std::fs::create_dir_all(&deep).unwrap();
    let file = deep.join("a.txt");
    std::fs::write(&file, "1").unwrap();
    match recycle(&file) {
        Ok(place) => {
            assert!(!exists(&file));
            unrecycle(&place, &file).unwrap();
        }
        Err(error) => assert_eq!(error.code, ErrorCode::NoRecycleBin, "{error:?}"),
    }
    assert_eq!(std::fs::read(file).unwrap(), b"1");
}

#[test]
fn a_file_in_use_stays() {
    use std::os::windows::fs::OpenOptionsExt;
    let folder = Folder::new("use");
    let file = folder.file("a.txt");
    let open = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&file)
        .unwrap();
    let error = recycle(&file).unwrap_err();
    drop(open);
    assert_eq!(error.code, ErrorCode::InUse, "{error:?}");
    assert!(exists(&file));
}

/// Runs in a process of its own, because the shell reads the settings of the bin once.
#[test]
fn child() {
    if let Some(path) = std::env::var_os("GF_OPS_CHILD").filter(|path| !path.is_empty()) {
        let path = PathBuf::from(path);
        let result = recycle(&path).map_err(|e| (e.code, e.os_code));
        std::fs::write(path.with_extension("result"), format!("{result:x?}")).unwrap();
    }
}

/// Two operations of the application in a folder with `old`, `new` and `more`, of which only one
/// fits into the bin of the drive.
#[test]
fn child_with_little_room() {
    use crate::control::Control;
    use crate::disk::Disk;
    use crate::journal::{End, Step};
    use crate::room::{Contents, Room, aside};
    use gf_contracts::ops::{OperationKind, OperationSummary, Origin};
    use std::sync::Arc;

    let Some(folder) = std::env::var_os("GF_OPS_ROOM").filter(|path| !path.is_empty()) else {
        return;
    };
    let folder = PathBuf::from(folder);
    let [old, new, more] = ["old", "new", "more"].map(|name| folder.join(name));
    let own = crate::testing::Place::new();
    let journal = own.journal(Arc::new(WindowsDisk));
    let summary = OperationSummary {
        kind: OperationKind::Copy,
        origin: Origin::User,
        source: None,
        target: None,
        chosen_items: 1,
        sample: None,
        sample_kind: None,
    };
    let control = Control::new(Arc::default());
    let bytes = |path: &Path| std::fs::metadata(path).unwrap().len();
    let size = bytes(&old);

    let running = journal.begin(&summary, Step::Do).unwrap();
    let contents = Contents::default();
    let room = Room::new(&WindowsDisk, &running, &control, &contents);
    let place = room.recycle(&old).unwrap();
    room.close();
    running.finish(End::Done, 1).unwrap();
    let (original, deleted) = super::original(&place).unwrap();
    assert_eq!(original, old);

    let running = journal.begin(&summary, Step::Do).unwrap();
    let contents = Contents::default();
    let room = Room::new(&WindowsDisk, &running, &control, &contents);
    room.hold(std::slice::from_ref(&place));
    let left = room.bin_limit(&new);
    let kept = room.recycle(&new).unwrap();
    // It made way, and is found all the same.
    assert!(!exists(&place) && exists(&aside(&place)) && exists(&kept));
    assert_eq!(room.facts(&place).unwrap().size, size);
    assert_eq!(room.bin_limit(&more), left.map(|left| left - bytes(&kept)));
    let refused = room.recycle(&more).unwrap_err();
    assert_eq!(refused.code, ErrorCode::NoRecycleBin);
    assert!(exists(&more));
    room.unrecycle(&place, &old).unwrap();
    assert!(exists(&old) && !exists(&place) && !exists(&record_of(&place).unwrap()));
    room.close();
    running.finish(End::Done, 1).unwrap();

    // An item that was not needed is in the bin again, as it was.
    let running = journal.begin(&summary, Step::Do).unwrap();
    let contents = Contents::default();
    let room = Room::new(&WindowsDisk, &running, &control, &contents);
    room.hold(std::slice::from_ref(&kept));
    room.recycle(&old).unwrap();
    assert!(exists(&aside(&kept)));
    room.close();
    running.finish(End::Done, 1).unwrap();
    assert_eq!(super::original(&kept).unwrap().0, new);
    assert!(deleted > 0);
    let root = root_of(&folder).unwrap();
    let listed = list(root, &|| Ok(())).unwrap();
    // The shell writes the name of the bin in capital letters.
    let mut names = listed.iter().map(|item| item.place.file_name());
    assert!(names.any(|name| name == kept.file_name()), "{listed:?}");
    std::fs::write(folder.join("done"), "").unwrap();
}

fn recycle_in_child(path: &Path) -> String {
    let done = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "recycle::windows_only::tests::child"])
        .env("GF_OPS_CHILD", path)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    std::fs::read_to_string(path.with_extension("result")).unwrap()
}

fn run(program: &str, arguments: &[&str]) {
    let done = Command::new(program).args(arguments).output().unwrap();
    assert!(done.status.success(), "{program} {arguments:?}: {done:?}");
}

/// A new drive in a file, gone when this is dropped. In CI only.
struct Drive {
    disk: String,
    script: String,
    letter: char,
}

impl Drive {
    fn new(folder: &Folder, format: &str) -> Self {
        /// Two tests would take the same letter.
        static ONE: Mutex<()> = Mutex::new(());
        let _alone = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let free = |letter: &char| !Path::new(&format!("{letter}:\\")).exists();
        let drive = Self {
            disk: shown(&folder.0.join(format!("{format}.vhdx"))),
            script: shown(&folder.0.join(format!("{format}.txt"))),
            letter: ('H'..='Y').find(free).unwrap(),
        };
        let (disk, letter) = (&drive.disk, drive.letter);
        drive.run(&format!(
            "create vdisk file=\"{disk}\" maximum=300 type=expandable\n\
             select vdisk file=\"{disk}\"\nattach vdisk\ncreate partition primary\n\
             format fs={format} quick\nassign letter={letter}\n"
        ));
        drive
    }

    fn run(&self, script: &str) {
        std::fs::write(&self.script, script).unwrap();
        run("diskpart", &["/s", &self.script]);
    }

    fn root(&self) -> PathBuf {
        exact(Path::new(&format!("{}:\\", self.letter))).unwrap()
    }
}

impl Drop for Drive {
    fn drop(&mut self) {
        let script = format!("select vdisk file=\"{}\"\ndetach vdisk\n", self.disk);
        let _ = std::fs::write(&self.script, script);
        let _ = Command::new("diskpart").args(["/s", &self.script]).output();
    }
}

/// These drives neither number their files nor store alternate data, and their folders keep
/// their dates when something is put into them.
#[test]
fn drives_with_fat_are_used_safely() {
    use crate::disk::Disk;
    use gf_contracts::ops::{RecycleScope, RecycledQuery, RecycledSortKey};

    struct Only(PathBuf);
    impl bins::Drives for Only {
        fn roots(&self) -> Vec<PathBuf> {
            vec![self.0.clone()]
        }
        fn settings(&self, root: &Path) -> Settings {
            drives::settings(root)
        }
    }
    if std::env::var_os("CI").is_none() {
        return;
    }
    let folder = Folder::new("fat");
    assert!(drives::keeps_dates(&root_of(&folder.0).unwrap()));
    for format in ["exfat", "fat32"] {
        let drive = Drive::new(&folder, format);
        let root = drive.root();
        assert!(!drives::keeps_dates(&root), "{format}");

        // What the drive cannot store is told before the original is deleted.
        let original = folder.file(&format!("{format}-original"));
        let copy = root.join("copy");
        WindowsDisk.copy(&original, &copy, &mut |_| Ok(())).unwrap();
        assert!(WindowsDisk.keeps_all(&original, &copy).unwrap(), "{format}");
        let mut note = original.clone().into_os_string();
        note.push(":note");
        std::fs::write(note, "keep").unwrap();
        assert!(
            !WindowsDisk.keeps_all(&original, &copy).unwrap(),
            "{format}"
        );
        let facts = WindowsDisk.facts(&copy).unwrap();
        assert_eq!(facts.id, None, "{format}");
        assert!(WindowsDisk.volume(&copy).is_some(), "{format}");

        // A stopped copy leaves nothing, also without a number to know it by.
        let large = folder.0.join(format!("{format}-large"));
        std::fs::write(&large, vec![1; 8 << 20]).unwrap();
        let mut seen = 0;
        let stopped = WindowsDisk.copy(&large, &root.join("large"), &mut |step| {
            seen += step;
            match seen {
                0..0x20_0000 => Ok(()),
                _ => Err(ErrorCode::Cancelled.into()),
            }
        });
        assert_eq!(stopped.unwrap_err().code, ErrorCode::Cancelled);
        assert!(!exists(&root.join("large")), "{format}");

        // A read-only file is deleted, but not when it is another one than expected.
        let mut other = facts;
        other.size += 1;
        let refused = WindowsDisk.remove_file(&copy, &other).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Changed);
        WindowsDisk
            .set_attributes(&copy, facts.attributes | 1)
            .unwrap();
        let facts = WindowsDisk.facts(&copy).unwrap();
        WindowsDisk.remove_file(&copy, &facts).unwrap();
        assert!(!exists(&copy), "{format}");

        // The bin is read again after each change.
        let bins = Bins::new(Box::new(Only(root.clone())));
        let names = || {
            let query = RecycledQuery {
                scope: RecycleScope::All {},
                sort: RecycledSortKey::Name,
                descending: false,
                collation: gf_contracts::browse::ChineseCollation::Pinyin,
                filter: String::new(),
                kinds: vec![],
                deleted_after_ms: None,
                deleted_before_ms: None,
                limit: 200,
                after: None,
            };
            let page = bins.page(&query, &|| Ok(()), |_| {}).unwrap();
            let names = page.items.into_iter().map(|item| item.name);
            names.collect::<Vec<_>>()
        };
        assert!(names().is_empty(), "{format}");
        let mut expected = vec![];
        for name in ["a", "b", "c"] {
            let file = root.join(name);
            std::fs::write(&file, "1").unwrap();
            let result = recycle_in_child(&file);
            assert!(result.starts_with("Ok("), "{format}: {result}");
            expected.push(name.to_owned());
            assert_eq!(names(), expected, "{format}");
        }
        bins.stop();
    }
}

/// Changes settings and drives of the computer, so it runs in CI only: there on a drive that
/// it creates, and on a network path to this computer.
#[test]
fn what_does_not_fit_or_has_no_bin_is_never_deleted() {
    if std::env::var_os("CI").is_none() {
        return;
    }
    let folder = Folder::new("limits");
    let drive = Drive::new(&folder, "ntfs");
    let (root, letter) = (drive.root(), drive.letter);
    let mut volume = [0; 64];
    let name = com::wide(&format!("{letter}:\\"));
    // SAFETY: The name ends with a zero; the buffer is passed with its length.
    unsafe {
        windows::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW(
            PCWSTR(name.as_ptr()),
            &mut volume,
        )
        .unwrap();
    }
    let volume = String::from_utf16_lossy(&volume);
    let guid = &volume[volume.find('{').unwrap()..=volume.find('}').unwrap()];
    let key =
        format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}");
    let set = |name: &str, value: &str| {
        run(
            "reg",
            &[
                "add",
                &key,
                "/v",
                name,
                "/t",
                "REG_DWORD",
                "/d",
                value,
                "/f",
            ],
        );
    };
    let make = |name: &str, megabytes: usize| {
        let path = root.join(name);
        std::fs::write(&path, vec![1; megabytes << 20]).unwrap();
        path
    };
    let capacity = || drives::settings(&root).capacity;
    let usual = capacity();
    // Windows writes the usual capacity into its settings when it uses the bin first.
    let first_result = recycle_in_child(&make("first", 1));
    let written = capacity();
    set("MaxCapacity", "10");
    set("NukeOnDelete", "0");
    let roots = bins::Drives::roots(&System);
    let found = roots.iter().any(|found| shown(found) == shown(&root));
    let limited = drives::settings(&root);
    let (small, big) = (make("small", 1), make("big", 20));
    // Too big only with everything inside.
    let full = root.join("full");
    std::fs::create_dir(&full).unwrap();
    let inside = ["1", "2", "3"].map(|name| make(&format!("full\\{name}"), 6));
    let small_result = recycle_in_child(&small);
    let big_result = recycle_in_child(&big);
    let full_result = recycle_in_child(&full);
    // Each fits alone, and no two together.
    let few = root.join("few");
    std::fs::create_dir(&few).unwrap();
    for name in ["old", "new", "more"] {
        make(&format!("few\\{name}"), 6);
    }
    let together = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "recycle::windows_only::tests::child_with_little_room",
        ])
        .env("GF_OPS_ROOM", &few)
        .output();
    let together_done = exists(&few.join("done"));
    set("NukeOnDelete", "1");
    let switched_off = drives::settings(&root);
    let off = make("off", 1);
    let off_result = recycle_in_child(&off);
    let folder_off = root.join("folder-off");
    std::fs::create_dir(&folder_off).unwrap();
    let inside_off = make("folder-off\\1", 1);
    let folder_off_result = recycle_in_child(&folder_off);
    // The same drive would have a bin when reached by its letter.
    let shared = folder.file("shared");
    let network = shown(&shared).replacen(':', "$", 1);
    let network = PathBuf::from(format!(r"\\?\UNC\localhost\{network}"));
    let network_result = recycle_in_child(&network);
    let left = [&small, &big, &off, &shared].map(|path| exists(path));
    let all_inside = inside.iter().chain([&inside_off]).all(|path| exists(path));

    let _ = Command::new("reg").args(["delete", &key, "/f"]).output();
    drop(drive);

    let results = [
        small_result,
        big_result,
        off_result,
        network_result,
        full_result,
        folder_off_result,
    ];
    assert!(found, "{roots:?}");
    assert!(first_result.starts_with("Ok("), "{first_result}");
    let megabytes = usual.map(|usual| usual >> 20);
    assert!(
        megabytes.is_some_and(|m| (25..=30).contains(&m)),
        "{usual:?}"
    );
    assert_eq!(usual, written);
    assert!(together_done, "{together:?}");
    let settings = |enabled| Settings {
        enabled,
        capacity: Some(10 << 20),
    };
    assert_eq!([limited, switched_off], [true, false].map(settings));
    assert_eq!(left, [false, true, true, true], "{results:?}");
    assert!(all_inside, "{results:?}");
    assert!(results[0].starts_with("Ok("), "{results:?}");
    for refused in &results[1..] {
        assert!(refused.contains("NoRecycleBin"), "{results:?}");
    }
}
