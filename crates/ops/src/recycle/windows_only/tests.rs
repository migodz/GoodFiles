//! These tests recycle and purge only what they created. They need the shell of Windows.

use super::*;
use crate::disk::windows::WindowsDisk;
use crate::recycle::Recycled;
use crate::recycle::records::{Check, listed, read_listed};
use std::process::Command;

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
    script(&format!("select vdisk file=\"{disk}\"\ndetach vdisk\n"));

    let results = [
        small_result,
        big_result,
        off_result,
        network_result,
        full_result,
        folder_off_result,
    ];
    assert!(found, "{roots:?}");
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

#[test]
fn experiment_child() {
    let Some(script) = std::env::var_os("GF_OPS_SCRIPT").filter(|s| !s.is_empty()) else { return };
    let root = PathBuf::from(std::env::var_os("GF_OPS_ROOT").unwrap());
    let mut places: std::collections::BTreeMap<String, PathBuf> = Default::default();
    let state = |places: &std::collections::BTreeMap<String, PathBuf>| {
        places.iter().map(|(n, p)| {
            let i = record_of(p).is_some_and(|r| exists(&r));
            format!("{n}{}{}", if exists(p) { "" } else { "(R gone)" }, if i { "" } else { "(I gone)" })
        }).collect::<Vec<_>>().join(" ")
    };
    for step in script.to_str().unwrap().split_whitespace() {
        let (what, name) = step.split_once(':').unwrap();
        let start = std::time::Instant::now();
        let note = match what {
            "del" => match recycle(&root.join(name)) {
                Ok(p) => { places.insert(name.into(), p); "ok".into() }
                Err(e) => format!("{:?} {:x?}", e.code, e.os_code),
            },
            "out" => format!("{:?}", std::fs::rename(&places[name], root.join(format!("kept-{name}")))),
            "back" => format!("{:?}", std::fs::rename(root.join(format!("kept-{name}")), &places[name])),
            "sleep" => { std::thread::sleep(std::time::Duration::from_secs(3)); String::new() }
            "old" => {
                // Makes the item look as if it was modified long ago.
                let f = std::fs::OpenOptions::new().write(true).open(root.join(name)).unwrap();
                format!("{:?}", f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000)))
            }
            _ => unreachable!(),
        };
        println!("  {step:<10} {note:<30} {:>4} ms | {}", start.elapsed().as_millis(), state(&places));
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

#[test]
fn experiment() {
    if std::env::var_os("CI").is_none() { return; }
    let folder = Folder::new("purge-limits");
    let disk = shown(&folder.0.join("disk.vhdx"));
    let letter = ('H'..='Y').find(|l| !Path::new(&format!("{l}:\\")).exists()).unwrap();
    let script = |text: &str| {
        let file = shown(&folder.0.join("diskpart.txt"));
        std::fs::write(&file, text).unwrap();
        run("diskpart", &["/s", &file]);
    };
    script(&format!(
        "create vdisk file=\"{disk}\" maximum=2000 type=expandable\nselect vdisk file=\"{disk}\"\n\
         attach vdisk\ncreate partition primary\nformat fs=ntfs quick\nassign letter={letter}\n"
    ));
    let root = PathBuf::from(format!("\\\\?\\{letter}:\\"));
    let mut volume = [0; 64];
    let name = com::wide(&format!("{letter}:\\"));
    unsafe { windows::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW(PCWSTR(name.as_ptr()), &mut volume).unwrap(); }
    let volume = String::from_utf16_lossy(&volume);
    let guid = &volume[volume.find('{').unwrap()..=volume.find('}').unwrap()];
    let key = format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}");
    let set = |n: &str, v: &str| run("reg", &["add", &key, "/v", n, "/t", "REG_DWORD", "/d", v, "/f"]);
    println!("usual capacity here {:?}", drives::usual_capacity(&root));
    // What Windows itself writes for a bin nobody has set up.
    std::fs::write(root.join("first"), "1").unwrap();
    let go = |title: &str, text: &str| {
        println!("== {title}");
        let done = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "recycle::windows_only::tests::experiment_child", "--nocapture"])
            .env("GF_OPS_SCRIPT", text).env("GF_OPS_ROOT", &root).output().unwrap();
        for line in String::from_utf8_lossy(&done.stdout).lines().filter(|l| l.starts_with("  ") || l.contains("panicked")) { println!("{line}"); }
        if !done.status.success() { println!("{}", String::from_utf8_lossy(&done.stderr)); }
    };
    go("no settings yet", "del:first");
    println!("{}", String::from_utf8_lossy(&Command::new("reg").args(["query", &key]).output().unwrap().stdout));
    set("MaxCapacity", "20");
    set("NukeOnDelete", "0");
    let make = |names: &[(&str, usize)]| for (n, kb) in names {
        let path = root.join(n);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![1; kb << 10]).unwrap();
    };
    let empty = || { let _ = std::fs::remove_dir_all(root.join("$RECYCLE.BIN")); };
    let m = 1024;
    let ps = |text: &str| {
        let done = Command::new("powershell").args(["-NoProfile", "-Command", text]).output().unwrap();
        println!("  ps {:.100}: {} {}", text, String::from_utf8_lossy(&done.stdout).trim(), String::from_utf8_lossy(&done.stderr).trim());
    };
    let bin = std::fs::read_dir(root.join("$RECYCLE.BIN")).unwrap().flatten().map(|e| e.path()).find(|p| p.is_dir());
    println!("bin folder {bin:?}");
    let user = bin.unwrap().file_name().unwrap().to_owned();
    let show = |title: &str| {
        let mut found: Vec<String> = list(root_of(&root.join("x")).unwrap(), &|| Ok(())).unwrap().into_iter()
            .map(|i| format!("{}={}", i.original.file_name().unwrap().to_string_lossy(), i.size >> 10)).collect();
        found.reverse();
        let names: Vec<String> = std::fs::read_dir(root.join("$RECYCLE.BIN").join(&user)).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        let need = Command::new("reg").args(["query", &key, "/v", "NeedToPurge"]).output().unwrap();
        let need = String::from_utf8_lossy(&need.stdout).trim().rsplit(' ').next().unwrap_or("").to_owned();
        println!("  [{title}] bin, oldest first: {} | need {need} | {}", found.join(" "), names.join(" "));
    };
    let fill = || {
        make(&[("a", 5*m), ("b", 3*m), ("c", 5*m), ("d", 5*m), ("e", 5*m), ("f", 4*m)]);
        go("fill 5 3 5 5 5 4 of 20", "del:a del:b del:c del:d del:e del:f");
        show("after");
    };
    let explorer = || ps("(Get-Process explorer -ErrorAction SilentlyContinue | Measure-Object).Count");
    explorer();
    let vb = |name: &str| ps(&format!("Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{letter}:\\{name}','OnlyErrorDialogs','SendToRecycleBin')"));
    // Keeps one of the items aside under another name in the same folder.
    let aside = |out: bool| {
        let folder = root.join("$RECYCLE.BIN").join(&user);
        for e in std::fs::read_dir(&folder).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if out && n.starts_with("$R") && e.metadata().unwrap().len() == (3 * m as u64) << 10 { println!("  aside {n} {:?}", std::fs::rename(e.path(), folder.join(format!("~gf-kept-{n}")))); }
            if !out && let Some(old) = n.strip_prefix("~gf-kept-") { println!("  back {:?}", std::fs::rename(e.path(), folder.join(old))); }
        }
    };
    fill();
    aside(true);
    show("one aside");
    make(&[("g", 1)]);
    vb("g");
    show("SHFileOperation of another file");
    std::thread::sleep(std::time::Duration::from_secs(5));
    show("5 s later");
    ps(&format!("(New-Object -ComObject Shell.Application).NameSpace(10).Items().Count"));
    std::thread::sleep(std::time::Duration::from_secs(5));
    show("after listing the bin");
    ps("Start-Process explorer.exe");
    for _ in 0..4 { std::thread::sleep(std::time::Duration::from_secs(15)); show("explorer runs"); }
    explorer();
    make(&[("h", 1)]);
    go("another", "del:h");
    for _ in 0..4 { std::thread::sleep(std::time::Duration::from_secs(10)); show("explorer runs"); }
    ps("Start-Process explorer.exe shell:RecycleBinFolder");
    for _ in 0..2 { std::thread::sleep(std::time::Duration::from_secs(10)); show("bin is open"); }
    aside(false);
    show("back");
    aside(true);
    ps(&format!("Clear-RecycleBin -DriveLetter {letter} -Force"));
    show("emptied");
    aside(false);
    show("back after that");
    println!("== what Windows removes of its own accord");
    empty();
    fill();
    for _ in 0..4 { std::thread::sleep(std::time::Duration::from_secs(10)); show("explorer runs"); }
    make(&[("i", 1)]);
    vb("i");
    std::thread::sleep(std::time::Duration::from_secs(5));
    show("one more by SHFileOperation");
    let _ = Command::new("reg").args(["delete", &key, "/f"]).output();
    script(&format!("select vdisk file=\"{disk}\"\ndetach vdisk\n"));
}
