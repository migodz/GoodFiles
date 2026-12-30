//! These tests recycle and purge only what they created. They need the shell of Windows.

use super::*;
use std::process::Command;
use std::time::Duration;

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

        let listed = list(&|| Ok(())).unwrap();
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
    let stopped = list(&|| Err(ErrorCode::Cancelled.into()));
    assert_eq!(stopped.unwrap_err().code, ErrorCode::Cancelled);
    let mut permissions = std::fs::metadata(&locked).unwrap().permissions();
    assert!(permissions.readonly());
    #[expect(clippy::permissions_set_readonly_false, reason = "Windows only")]
    permissions.set_readonly(false);
    std::fs::set_permissions(&locked, permissions).unwrap();
}

/// Puts an item with its record where the bin of a drive would have it.
fn put(folder: &Folder, ending: &str, original: &Path, deleted: i64) -> PathBuf {
    let bin = folder.0.join("$Recycle.Bin").join(user().unwrap());
    std::fs::create_dir_all(&bin).unwrap();
    let name: Vec<u16> = shown(original).encode_utf16().chain([0]).collect();
    let mut bytes = 2u64.to_le_bytes().to_vec();
    bytes.extend(7u64.to_le_bytes());
    bytes.extend(deleted.to_le_bytes());
    bytes.extend((name.len() as u32).to_le_bytes());
    bytes.extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
    let record = bin.join(format!("$I{ending}"));
    std::fs::write(&record, bytes).unwrap();
    let time = UNIX_EPOCH + Duration::from_nanos((deleted - since_1601(0)) as u64 * 100);
    let file = std::fs::File::options().write(true).open(record).unwrap();
    file.set_modified(time).unwrap();
    let place = bin.join(format!("$R{ending}"));
    std::fs::write(&place, "").unwrap();
    place
}

#[test]
fn the_records_tell_what_was_deleted_and_when() {
    const SECOND: i64 = 10_000_000;
    let folder = Folder::new("records");
    let original = folder.0.join("a.txt");
    let start = since_1601(1_800_000_000_000);
    let old = put(&folder, "AAAAAA.txt", &original, start);
    let new = put(&folder, "BBBBBB.txt", &original, start + 60 * SECOND);
    for number in 0..200 {
        let other = folder.0.join(format!("{number}.txt"));
        put(
            &folder,
            &format!("{number}.txt"),
            &other,
            start + 90 * SECOND,
        );
    }
    // Without its item, without its record, and damaged.
    let alone = put(&folder, "CCCCCC.txt", &original, start + 70 * SECOND);
    std::fs::remove_file(&alone).unwrap();
    std::fs::write(alone.with_file_name("$RDDDDDD.txt"), "").unwrap();
    std::fs::write(alone.with_file_name("$REEEEEE.txt"), "").unwrap();
    std::fs::write(alone.with_file_name("$IEEEEEE.txt"), "?").unwrap();

    let latest = |since| latest_in(&folder.0, &original, since).unwrap();
    assert_eq!(latest(0).as_ref(), Some(&new));
    assert_eq!(latest(start + 60 * SECOND).as_ref(), Some(&new));
    // The only one of that name is older than the deletion in question.
    assert_eq!(latest(start + 61 * SECOND), None);
    assert_eq!(latest(start + 1000 * SECOND), None);
    std::fs::remove_file(&new).unwrap();
    assert_eq!(latest(0).as_ref(), Some(&old));
    assert_eq!(latest(start + SECOND), None);

    let found = records(&folder.0, &|| Ok(())).unwrap();
    let mut items = read_all(&found, &|| Ok(())).unwrap();
    items.sort_by_key(|item| item.deleted);
    assert_eq!(items.len(), 201);
    let wanted = Recycled {
        place: old,
        original,
        folder: false,
        size: 7,
        deleted: start,
    };
    assert_eq!(items[0], wanted);

    let checks = AtomicUsize::new(0);
    let stopped = read_all(&found, &|| match checks.fetch_add(1, Relaxed) {
        0..50 => Ok(()),
        _ => Err(ErrorCode::Cancelled.into()),
    });
    assert_eq!(stopped.unwrap_err().code, ErrorCode::Cancelled);
    assert!(checks.into_inner() < 70);
}

#[test]
fn folders_in_folders_are_deleted_at_any_depth() {
    let folder = Folder::new("deep");
    let top = folder.0.join("top");
    let mut deep = top.clone();
    for _ in 0..1800 {
        deep.push("d");
    }
    // Each level one by one: the usual function for all calls itself.
    let levels: Vec<&Path> = deep.ancestors().take(1801).collect();
    for level in levels.iter().rev() {
        std::fs::create_dir(level).unwrap();
    }
    std::fs::write(deep.join("file"), "1").unwrap();
    let doomed = top.clone();
    let work = move || {
        let mut steps = 0;
        let count = &mut || {
            steps += 1;
            Ok(())
        };
        remove(&doomed, count).map(|()| steps)
    };
    // So little that a function that calls itself would not get far.
    let thread = std::thread::Builder::new().stack_size(128 << 10);
    let steps = thread.spawn(work).unwrap().join().unwrap();
    assert_eq!(steps.unwrap(), 1802);
    assert!(!exists(&top));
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
    assert!(purge(&place, &mut stop).is_err());
    assert!(exists(&place));
    purge(&place, &mut || Ok(())).unwrap();
    assert!(!exists(&place) && !exists(&record_of(&place).unwrap()));
    assert!(exists(&kept.join("file")));
    // Paths outside of the bin are never purged.
    let error = purge(&kept, &mut || Ok(())).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(exists(&kept.join("file")));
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

/// Changes settings and drives of the computer, so it runs in CI only: there on a drive that
/// it creates, and on a network path to this computer.
#[test]
fn what_does_not_fit_or_has_no_bin_is_never_deleted() {
    if std::env::var_os("CI").is_none() {
        return;
    }
    let folder = Folder::new("limits");
    let disk = shown(&folder.0.join("disk.vhdx"));
    let letter = ('H'..='Y')
        .find(|letter| !Path::new(&format!("{letter}:\\")).exists())
        .unwrap();
    let script = |text: &str| {
        let file = shown(&folder.0.join("diskpart.txt"));
        std::fs::write(&file, text).unwrap();
        run("diskpart", &["/s", &file]);
    };
    script(&format!(
        "create vdisk file=\"{disk}\" maximum=300 type=expandable\nselect vdisk file=\"{disk}\"\n\
         attach vdisk\ncreate partition primary\nformat fs=ntfs quick\nassign letter={letter}\n"
    ));
    let root = exact(Path::new(&format!("{letter}:\\"))).unwrap();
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
    set("MaxCapacity", "10");
    set("NukeOnDelete", "0");
    let (small, big) = (make("small", 1), make("big", 20));
    // Too big only with everything inside.
    let full = root.join("full");
    std::fs::create_dir(&full).unwrap();
    let inside = ["1", "2", "3"].map(|name| make(&format!("full\\{name}"), 6));
    let small_result = recycle_in_child(&small);
    let big_result = recycle_in_child(&big);
    let full_result = recycle_in_child(&full);
    set("NukeOnDelete", "1");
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
    script(&format!("select vdisk file=\"{disk}\"\ndetach vdisk\n"));

    let results = [
        small_result,
        big_result,
        off_result,
        network_result,
        full_result,
        folder_off_result,
    ];
    assert_eq!(left, [false, true, true, true], "{results:?}");
    assert!(all_inside, "{results:?}");
    assert!(results[0].starts_with("Ok("), "{results:?}");
    for refused in &results[1..] {
        assert!(refused.contains("NoRecycleBin"), "{results:?}");
    }
}
