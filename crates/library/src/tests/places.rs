//! Files that the user reached through a link, a short name or a letter for a folder, which are
//! found where Windows says that they are.

use super::*;

/// Lets the folder `link` lead to `target`.
#[cfg(not(windows))]
fn lead(link: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[cfg(windows)]
fn lead(link: &Path, target: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;

    // A `REPARSE_DATA_BUFFER` with the tag `IO_REPARSE_TAG_MOUNT_POINT`. Lengths are in bytes
    // and leave out the zero behind each name.
    let shown: Vec<u16> = target.as_os_str().encode_wide().collect();
    let actual: Vec<u16> = r"\??\".encode_utf16().chain(shown.clone()).collect();
    let bytes = |units: usize| u16::try_from(units * 2).unwrap();
    let names = [&actual[..], &[0], &shown[..], &[0]].concat();
    let places = [
        0,
        bytes(actual.len()),
        bytes(actual.len() + 1),
        bytes(shown.len()),
    ];
    let head = [0x0003, 0xA000, bytes(places.len() + names.len()), 0];
    let data = [&head[..], &places, &names].concat();

    fs::create_dir(link).unwrap();
    let link = fs::OpenOptions::new()
        .write(true)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(link)
        .unwrap();
    // SAFETY: the data has the size that is given; it and the handle outlive the call, which
    // is synchronous.
    unsafe {
        DeviceIoControl(
            HANDLE(link.as_raw_handle()),
            FSCTL_SET_REPARSE_POINT,
            Some(data.as_ptr().cast()),
            size_of_val(&data[..]) as u32,
            None,
            0,
            Some(&mut 0),
            None,
        )
    }
    .unwrap();
}

/// Only Windows itself can create the links and names of these tests.
fn is_possible() -> bool {
    !cfg!(windows) || pretend::is_windows()
}

/// What other applications do in `real` is seen in `way`, which leads there. A file that leaves
/// it for the folder of the test is seen in `outside`.
fn follows_in(test: &Test, real: &Path, way: &Path, outside: &Path) {
    let (real, way) = (
        |name: &str| real.join(name),
        |name: &str| text(&way.join(name)),
    );
    for name in ["a.txt", "one/r.txt", "two/r.txt", "F/in/x.txt", "out.txt"] {
        fs::create_dir_all(real(name).parent().unwrap()).unwrap();
        fs::write(real(name), name).unwrap();
        test.note(&way(name), name);
    }
    test.note(&way("F"), "F");
    test.set_favorites(&[&way("F")]);
    test.settle();
    fs::rename(real("a.txt"), real("b.txt")).unwrap();
    fs::rename(real("one/r.txt"), real("two/r.txt")).unwrap();
    fs::rename(real("F"), real("G")).unwrap();
    fs::rename(real("out.txt"), test.folder.join("out.txt")).unwrap();
    test.look();
    for (now, before) in [
        ("b.txt", "a.txt"),
        ("two/r.txt", "one/r.txt"),
        ("G", "F"),
        ("G/in/x.txt", "F/in/x.txt"),
    ] {
        assert_eq!(test.noted(&way(now)).as_deref(), Some(before), "{now}");
    }
    for before in ["a.txt", "one/r.txt", "F", "F/in/x.txt", "out.txt"] {
        assert_eq!(test.noted(&way(before)), None, "{before}");
    }
    assert_eq!(test.favorites(), [way("G")]);
    let out = text(&outside.join("out.txt"));
    assert_eq!(test.noted(&out).as_deref(), Some("out.txt"));
}

#[test]
fn files_that_were_reached_through_a_link_stay_there() {
    if !is_possible() {
        return;
    }
    let test = Test::new("link");
    let (real, link) = (test.folder.join("real"), test.folder.join("link"));
    fs::create_dir(&real).unwrap();
    lead(&link, &real);
    follows_in(&test, &real, &link, &test.folder);
    // The link itself counts as what it leads to.
    test.note(&text(&link), "link");
    test.settle();
    assert_eq!(test.record(&text(&link)).unwrap().folder, Some(true));
}

/// Of several folders that lead to a file, the nearest one tells how the user got there.
#[test]
fn files_that_were_reached_through_two_links_stay_there() {
    if !is_possible() {
        return;
    }
    let test = Test::new("links");
    let (inner, outer) = (test.folder.join("inner"), test.folder.join("outer"));
    fs::create_dir_all(inner.join("real")).unwrap();
    fs::create_dir(&outer).unwrap();
    lead(&outer.join("second"), &inner);
    lead(&test.folder.join("first"), &outer);
    let way = test.folder.join("first").join("second").join("real");
    follows_in(&test, &inner.join("real"), &way, &test.folder);
}

#[cfg(windows)]
#[test]
fn files_that_were_reached_by_a_short_name_stay_there() {
    use windows::Win32::Storage::FileSystem::GetShortPathNameW;
    use windows::core::HSTRING;

    let test = Test::new("short");
    let real = test.folder.join("a folder with a long name");
    fs::create_dir(&real).unwrap();
    let mut name = [0; 1024];
    // SAFETY: the path outlives the call, which writes at most the length of `name`.
    let length = unsafe { GetShortPathNameW(&HSTRING::from(real.as_path()), Some(&mut name)) };
    let short = PathBuf::from(String::from_utf16_lossy(&name[..length as usize]));
    if short.file_name() == real.file_name() {
        // Drives can be set up without short names, but not where all changes are tested.
        assert!(!is_possible() || std::env::var_os("CI").is_none());
        return;
    }
    // The folder around it has a short name too.
    follows_in(&test, &real, &short, short.parent().unwrap());
}

#[cfg(windows)]
#[test]
fn files_on_a_drive_that_stands_for_a_folder_stay_there() {
    use windows::Win32::Storage::FileSystem::{
        DDD_REMOVE_DEFINITION, DEFINE_DOS_DEVICE_FLAGS, DefineDosDeviceW, GetLogicalDrives,
    };
    use windows::core::HSTRING;

    struct Drive(HSTRING);
    impl Drop for Drive {
        fn drop(&mut self) {
            // SAFETY: the name outlives the call.
            let _ = unsafe { DefineDosDeviceW(DDD_REMOVE_DEFINITION, &self.0, None) };
        }
    }

    if !is_possible() {
        return;
    }
    let test = Test::new("drive");
    let real = test.folder.join("real");
    fs::create_dir(&real).unwrap();
    // SAFETY: only reads.
    let used = unsafe { GetLogicalDrives() };
    let letter = ('G'..='Z')
        .find(|&letter| used & (1 << (letter as u32 - 'A' as u32)) == 0)
        .unwrap();
    let drive = Drive(HSTRING::from(format!("{letter}:")));
    let target = HSTRING::from(real.as_path());
    // SAFETY: both texts outlive the call.
    unsafe { DefineDosDeviceW(DEFINE_DOS_DEVICE_FLAGS(0), &drive.0, &target) }.unwrap();
    let way = PathBuf::from(format!(r"{letter}:\"));
    pretend::far(&way, false);
    follows_in(&test, &real, &way, &test.folder);
}
