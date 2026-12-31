mod hostile;
mod passwords;
mod waiting;

use super::pack::Packed;
use super::unpack::Unpacked;
use super::unpack::{LIMITS, Limits, unpack_within};
use super::*;
use crate::control::Speed;
use flate2::write::GzEncoder;
use gf_contracts::ops::CompressionLevel::{self, Best, Fast, Normal, Store};
use std::collections::BTreeMap;
use std::fs;
use std::io::BufWriter;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

const TARS: [Format; 5] = [
    Format::Tar(None),
    Format::Tar(Some(Filter::Gzip)),
    Format::Tar(Some(Filter::Bzip2)),
    Format::Tar(Some(Filter::Xz)),
    Format::Tar(Some(Filter::Zstd)),
];

fn all_formats() -> impl Iterator<Item = Format> {
    [Format::Zip, Format::SevenZip].into_iter().chain(TARS)
}

/// A folder that is removed at the end. `in` is packed, `out` is unpacked into.
struct Place(PathBuf);

impl Place {
    fn new() -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("gf-archive-{}-{number}", std::process::id());
        let place = crate::paths::exact(&std::env::temp_dir().join(name)).unwrap();
        for folder in ["in", "out"] {
            fs::create_dir_all(place.join(folder)).unwrap();
        }
        Self(place)
    }

    fn path(&self, name: &str) -> PathBuf {
        // Exact paths of Windows only know its own separator.
        name.split('/')
            .fold(self.0.clone(), |path, part| path.join(part))
    }

    fn write(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn out(&self) -> BTreeMap<String, Option<Vec<u8>>> {
        tree(&self.path("out"))
    }

    fn unpack(&self, archive: &Path) -> Result<Unpacked> {
        self.unpack_with(archive, &[], None)
    }

    fn empty_out(&self) -> PathBuf {
        let out = self.path("out");
        remove(&out);
        fs::create_dir(&out).unwrap();
        out
    }

    /// Always starts with an empty folder.
    fn unpack_with(&self, archive: &Path, entries: &[&str], key: Option<&str>) -> Result<Unpacked> {
        let out = self.empty_out();
        let entries: Vec<String> = entries.iter().map(|entry| (*entry).to_owned()).collect();
        unpack(archive, &out, &entries, secret(key).as_ref(), &control())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        remove(&self.0);
    }
}

/// Some tests unpack read-only files.
fn remove(folder: &Path) {
    const NORMAL: u32 = 0x80;
    for name in tree(folder).keys() {
        let path = name
            .split('/')
            .fold(folder.to_owned(), |path, part| path.join(part));
        system::set_attributes(&path, NORMAL);
    }
    let _ = fs::remove_dir_all(folder);
}

fn control() -> Control {
    Control::new(Arc::default())
}

fn secret(password: Option<&str>) -> Option<Secret> {
    password.map(|password| Secret(password.to_owned()))
}

/// Contents by relative path, `None` for folders.
fn tree(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut waiting = vec![(root.to_owned(), String::new())];
    while let Some((folder, prefix)) = waiting.pop() {
        for child in fs::read_dir(folder).unwrap() {
            let child = child.unwrap();
            let name = format!("{prefix}{}", child.file_name().into_string().unwrap());
            if child.file_type().unwrap().is_dir() {
                waiting.push((child.path(), format!("{name}/")));
                found.insert(name, None);
            } else {
                found.insert(name, Some(fs::read(child.path()).unwrap()));
            }
        }
    }
    found
}

/// The last name of the path and the code of each error.
fn codes(errors: &[ErrorInfo]) -> Vec<(&str, ErrorCode)> {
    errors
        .iter()
        .map(|error| {
            let path = error.path.as_deref().unwrap_or_default();
            (
                path.rsplit(['/', '\\']).next().unwrap_or_default(),
                error.code,
            )
        })
        .collect()
}

/// Data that looks random and is the same every time.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state.to_le_bytes()[3]
    };
    std::iter::repeat_with(next).take(length).collect()
}

fn pack_all(place: &Place, archive: &Path, format: Format) -> Packed {
    let items = [place.path("in")];
    pack(&items, archive, format, Normal, None, &control(), None).unwrap()
}

fn zipped(place: &Place, files: &[(&str, &str)]) -> PathBuf {
    let path = place.path("test.zip");
    let mut archive = ::zip::ZipWriter::new(File::create(&path).unwrap());
    for (name, content) in files {
        let options = ::zip::write::SimpleFileOptions::default()
            .compression_method(::zip::CompressionMethod::Stored);
        archive.start_file(*name, options).unwrap();
        archive.write_all(content.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
    path
}

/// Names are written as they are, without the checks of the library.
fn tarred(place: &Place, files: &[(&[u8], ::tar::EntryType, &str)]) -> PathBuf {
    let path = place.path("test.tar");
    let mut archive = ::tar::Builder::new(File::create(&path).unwrap());
    for (name, kind, content) in files {
        let mut header = ::tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name);
        header.set_entry_type(*kind);
        header.set_size(content.len() as u64);
        header.set_cksum();
        archive.append(&header, content.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
    path
}

fn data(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/archive/testdata");
    folder.join(name)
}

/// Works for folders and files.
fn set_modified(path: &Path, modified: SystemTime) {
    system::set_modified(path, modified);
    assert_eq!(fs::metadata(path).unwrap().modified().unwrap(), modified);
}

fn round_trip(format: Format, level: CompressionLevel, password: Option<&str>) {
    let case = format!("{format:?} {level:?} {password:?}");
    let place = Place::new();
    let long = "很长的名字".repeat(16);
    let mut mixed = noise(700_000);
    mixed.extend(b"GoodFiles ".repeat(100_000));
    place.write("in/报告 📁/a.bin", &mixed);
    place.write(&format!("in/报告 📁/{long}/{long}.txt"), "long");
    place.write("in/empty.txt", "");
    place.write("in/z.txt", "last");
    fs::create_dir(place.path("in/empty folder")).unwrap();
    // Odd seconds and a date with daylight saving time in many zones.
    let modified = SystemTime::UNIX_EPOCH + Duration::from_millis(1_152_000_001_500);
    for name in ["in/z.txt", "in/empty folder"] {
        set_modified(&place.path(name), modified);
    }

    let archive = place.path("new.tmp");
    let key = secret(password);
    let items = [place.path("in")];
    let steering = control();
    let packed = pack(
        &items,
        &archive,
        format,
        level,
        key.as_ref(),
        &steering,
        None,
    )
    .unwrap();
    assert_eq!((packed.files, packed.failed), (4, vec![]), "{case}");
    assert_eq!(steering.items(), 4, "{case}");
    assert_eq!(steering.bytes(), mixed.len() as u64 + 8, "{case}");

    let listing = list(&archive, key.as_ref(), &control()).unwrap();
    let paths: Vec<_> = listing.entries.iter().map(|entry| &entry.path).collect();
    assert_eq!(paths.len(), 8, "{case}: {paths:?}");
    assert!(listing.entries.iter().any(|entry| {
        entry.path == "in/报告 📁/a.bin" && entry.size == Some(mixed.len() as u64)
    }));

    let unpacked = place.unpack_with(&archive, &[], password).unwrap();
    assert_eq!(unpacked.files, 4, "{case}");
    assert!(
        unpacked.failed.is_empty() && unpacked.renamed.is_empty(),
        "{case}"
    );
    assert_eq!(
        tree(&place.path("out/in")),
        tree(&place.path("in")),
        "{case}"
    );
    for name in ["out/in/z.txt", "out/in/empty folder"] {
        let found = fs::metadata(place.path(name)).unwrap().modified().unwrap();
        assert_eq!(found, modified, "{case} {name}");
    }
}

#[test]
fn everything_comes_back_from_every_format() {
    thread::scope(|scope| {
        for format in all_formats() {
            for level in [Store, Fast, Normal, Best] {
                scope.spawn(move || round_trip(format, level, None));
            }
        }
        for format in [Format::Zip, Format::SevenZip] {
            for level in [Store, Normal] {
                scope.spawn(move || round_trip(format, level, Some("geheim 密码")));
            }
        }
    });
}

#[test]
fn formats_belong_to_extensions() {
    for (name, format) in [
        ("a.zip", Some(Format::Zip)),
        ("a.b.7Z", Some(Format::SevenZip)),
        ("a.TAR.GZ", Some(TARS[1])),
        ("a.tgz", Some(TARS[1])),
        ("a.tar.zst", Some(TARS[4])),
        ("a.txt.xz", Some(Format::Single(Filter::Xz))),
        ("zip", None),
        ("a.exe", None),
    ] {
        assert_eq!(Format::of(OsStr::new(name)), format, "{name}");
    }
}

#[test]
fn the_archive_leaves_itself_and_impossible_formats_out() {
    let place = Place::new();
    let item = [place.write("in/a.txt", "a").parent().unwrap().to_owned()];
    let output = place.path("in/new.tmp");
    let packed = pack(&item, &output, Format::Zip, Normal, None, &control(), None).unwrap();
    assert_eq!((packed.files, packed.failed.len()), (1, 0));

    // An existing file is not touched.
    let error = pack(&item, &output, Format::Zip, Normal, None, &control(), None).unwrap_err();
    assert_eq!(error.code, ErrorCode::AlreadyExists);
    assert_eq!(place.unpack(&output).unwrap().files, 1);

    let key = secret(Some("x"));
    for (format, key) in [(Format::Tar(None), key.as_ref()), (Format::Rar, None)] {
        let output = place.path("other.tmp");
        let error = pack(&item, &output, format, Normal, key, &control(), None).unwrap_err();
        assert_eq!(error.code, ErrorCode::Unsupported);
        assert!(!output.exists());
    }
}

#[test]
fn items_with_the_same_name_are_numbered() {
    let place = Place::new();
    let items = [
        place.write("in/1/a.txt", "1"),
        place.write("in/2/A.txt", "2"),
        place.path("in/missing"),
    ];
    let archive = place.path("new.tmp");
    let packed = pack(
        &items,
        &archive,
        Format::Zip,
        Normal,
        None,
        &control(),
        None,
    )
    .unwrap();
    assert_eq!(codes(&packed.failed), [("missing", ErrorCode::NotFound)]);
    place.unpack(&archive).unwrap();
    let names: Vec<_> = place.out().into_keys().collect();
    assert_eq!(names, ["A (2).txt", "a.txt"]);
}

/// Packs slowly, and calls `act` while the large file is being read.
fn pack_slowly(
    place: &Place,
    format: Format,
    act: impl FnOnce(&Control),
) -> (PathBuf, Result<Packed>) {
    let archive = place.path("new.tmp");
    let _ = fs::remove_file(&archive);
    let speed = Arc::new(Speed::default());
    speed.set_limit(Some(2e6));
    let control = Control::new(speed.clone());
    let items = [place.path("in")];
    let result = thread::scope(|scope| {
        let packing = scope.spawn(|| pack(&items, &archive, format, Fast, None, &control, None));
        while control.bytes() < 100_000 {
            assert!(!packing.is_finished());
            thread::sleep(Duration::from_millis(1));
        }
        act(&control);
        speed.set_limit(None);
        packing.join().unwrap()
    });
    (archive, result)
}

#[test]
fn a_file_that_changes_is_left_out_and_the_others_are_complete() {
    for format in all_formats() {
        let place = Place::new();
        place.write("in/a.txt", "first");
        let changing = place.write("in/b.bin", noise(2_000_000));
        place.write("in/c.txt", "last");
        let mut open = File::options().append(true).open(changing).unwrap();
        let (archive, packed) = pack_slowly(&place, format, |_| {
            open.write_all(b"more").unwrap();
            open.sync_all().unwrap();
        });
        let packed = packed.unwrap();
        assert_eq!(
            codes(&packed.failed),
            [("b.bin", ErrorCode::Changed)],
            "{format:?}"
        );
        assert_eq!(packed.files, 2, "{format:?}");
        // Nothing of the file is left behind either.
        assert!(fs::metadata(&archive).unwrap().len() < 20_000, "{format:?}");
        let unpacked = place.unpack(&archive).unwrap();
        assert_eq!(
            (unpacked.files, unpacked.failed.len()),
            (2, 0),
            "{format:?}"
        );
        assert_eq!(place.out()["in/c.txt"].as_deref(), Some(&b"last"[..]));
    }
}

#[cfg(windows)]
#[test]
fn a_locked_file_is_left_out() {
    use std::os::windows::fs::OpenOptionsExt;
    for format in all_formats() {
        let place = Place::new();
        place.write("in/a.txt", "first");
        let locked = place.write("in/b.txt", "locked");
        place.write("in/c.txt", "last");
        let _open = File::options().read(true).share_mode(0).open(locked);
        let archive = place.path("new.tmp");
        let packed = pack_all(&place, &archive, format);
        assert_eq!(
            codes(&packed.failed),
            [("b.txt", ErrorCode::InUse)],
            "{format:?}"
        );
        assert_eq!(place.unpack(&archive).unwrap().files, 2, "{format:?}");
    }
}

#[test]
fn packing_can_be_cancelled() {
    for format in all_formats() {
        let place = Place::new();
        place.write("in/b.bin", noise(2_000_000));
        let (archive, result) = pack_slowly(&place, format, Control::cancel);
        assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled, "{format:?}");
        assert!(!archive.exists(), "{format:?}");
    }
}

#[test]
fn reading_can_be_cancelled() {
    let place = Place::new();
    place.write("in/b.bin", noise(200_000));
    for format in all_formats() {
        let archive = place.path(&format!("{format:?}.tmp"));
        pack_all(&place, &archive, format);
        let control = control();
        control.cancel();
        let error = list(&archive, None, &control).unwrap_err();
        assert_eq!(error.code, ErrorCode::Cancelled, "{format:?}");
        let error = unpack(&archive, &place.path("out"), &[], None, &control).unwrap_err();
        assert_eq!(error.code, ErrorCode::Cancelled, "{format:?}");
        assert!(place.out().is_empty());
    }
}

#[test]
fn a_wrong_password_is_not_damage() {
    let place = Place::new();
    place.write("in/a.txt", "some text ".repeat(100));
    place.write("in/b.bin", noise(5000));
    let items = [place.path("in")];
    let archive = place.path("new.tmp");
    for level in [Store, Normal] {
        for format in [Format::Zip, Format::SevenZip] {
            let _ = fs::remove_file(&archive);
            let key = secret(Some("geheim"));
            pack(
                &items,
                &archive,
                format,
                level,
                key.as_ref(),
                &control(),
                None,
            )
            .unwrap();
            for key in [None, Some(""), Some("falsch")] {
                let text = match place.unpack_with(&archive, &[], key) {
                    // The names are encrypted too.
                    Err(error) if format == Format::SevenZip => {
                        assert_eq!(error.code, ErrorCode::PasswordRequired, "{key:?}");
                        let error = list(&archive, secret(key).as_ref(), &control());
                        assert_eq!(error.unwrap_err().code, ErrorCode::PasswordRequired);
                        String::new()
                    }
                    result => {
                        let error = result.unwrap_err();
                        assert_eq!(error.code, ErrorCode::PasswordRequired, "{key:?}");
                        assert_eq!(error.path, Some(shown(&archive)));
                        format!("{error:?}")
                    }
                };
                assert!(!text.contains("falsch"));
                let files = place.out().into_values().flatten().count();
                assert_eq!(files, 0, "{format:?} {key:?}");
            }
            // The right password on a damaged archive.
            let mut bytes = fs::read(&archive).unwrap();
            let at = bytes.len() / 2;
            bytes[at] ^= 1;
            let damaged = place.write("damaged.tmp", bytes);
            let result = place.unpack_with(&damaged, &[], Some("geheim")).unwrap();
            let codes = codes(&result.failed);
            assert!(
                codes.iter().any(|(_, code)| *code == ErrorCode::Corrupt),
                "{codes:?}"
            );
            assert!(
                codes.iter().all(|(_, code)| *code == ErrorCode::Corrupt),
                "{codes:?}"
            );
        }
    }
}

#[test]
fn the_older_zip_encryption_can_be_read() {
    let place = Place::new();
    let archive = data("zipcrypto.zip");
    let result = place.unpack_with(&archive, &[], Some("geheim")).unwrap();
    assert_eq!((result.files, result.failed.len()), (2, 0));
    assert!(
        place.out()["a.txt"]
            .as_ref()
            .unwrap()
            .starts_with(b"secret")
    );
    // One of 256 wrong passwords passes the first check and fails at the checksum.
    for number in 0..600 {
        let result = place.unpack_with(&archive, &["a.txt"], Some(&number.to_string()));
        assert_eq!(result.unwrap_err().code, ErrorCode::PasswordRequired);
        assert!(place.out().is_empty());
    }
}

#[test]
fn damage_in_one_file_spares_the_others() {
    let place = Place::new();
    let archive = zipped(
        &place,
        &[("a", "first file"), ("b", "second"), ("c", "third")],
    );
    let mut bytes = fs::read(&archive).unwrap();
    let at = bytes.windows(6).position(|part| part == b"second").unwrap();
    bytes[at] = b'S';
    fs::write(&archive, bytes).unwrap();
    let result = place.unpack(&archive).unwrap();
    assert_eq!(codes(&result.failed), [("b", ErrorCode::Corrupt)]);
    let names: Vec<_> = place.out().into_keys().collect();
    assert_eq!(names, ["a", "c"]);
}

#[test]
fn a_truncated_archive_keeps_what_was_read() {
    let place = Place::new();
    place.write("in/a.txt", "first");
    place.write("in/b.bin", noise(500_000));
    for format in all_formats() {
        let archive = place.path(&format!("{format:?}.tmp"));
        pack_all(&place, &archive, format);
        let bytes = fs::read(&archive).unwrap();
        let archive = place.write("cut.tmp", &bytes[..bytes.len() / 2]);
        let result = place.unpack(&archive);
        if let Format::Tar(_) = format {
            let result = result.unwrap();
            assert!(
                result.damaged.is_some() || !result.failed.is_empty(),
                "{format:?}"
            );
            // One block of bzip2 contains both files.
            if format != TARS[2] && format != TARS[3] {
                assert_eq!(place.out()["in/a.txt"].as_deref(), Some(&b"first"[..]));
            }
            assert!(!place.out().contains_key("in/b.bin"), "{format:?}");
        } else {
            assert_eq!(result.unwrap_err().code, ErrorCode::Corrupt, "{format:?}");
        }
    }
}

const HOSTILE: [(&str, ErrorCode); 8] = [
    ("../evil", ErrorCode::InvalidName),
    ("a/../../evil", ErrorCode::InvalidName),
    ("..\\evil", ErrorCode::InvalidName),
    ("/evil", ErrorCode::InvalidName),
    ("\\\\server\\share\\evil", ErrorCode::InvalidName),
    ("C:\\evil", ErrorCode::InvalidName),
    ("c:evil", ErrorCode::InvalidName),
    ("\\\\?\\C:\\evil", ErrorCode::InvalidName),
];

#[test]
fn nothing_is_written_outside_the_folder() {
    let place = Place::new();
    let mut files: Vec<_> = HOSTILE.iter().map(|(name, _)| (*name, "x")).collect();
    files.push(("good", "x"));
    let file = ::tar::EntryType::Regular;
    let bytes: Vec<_> = files
        .iter()
        .map(|(n, c)| (n.as_bytes(), file, *c))
        .collect();
    for archive in [zipped(&place, &files), tarred(&place, &bytes)] {
        let result = place.unpack(&archive).unwrap();
        let found: Vec<_> = result.failed.iter().map(|error| error.code).collect();
        assert_eq!(found, HOSTILE.map(|(_, code)| code));
        assert_eq!(place.out().into_keys().collect::<Vec<_>>(), ["good"]);
    }
    let mut outside: Vec<_> = tree(&place.0).into_keys().collect();
    outside.retain(|name| name.contains("evil"));
    assert!(outside.is_empty());
}

#[test]
fn names_that_windows_does_not_accept_are_replaced() {
    let place = Place::new();
    let files = [
        ("12:30?.txt", "12_30_.txt"),
        ("a.txt:stream", "a.txt_stream"),
        ("aux/NUL.txt", "_aux/_NUL.txt"),
        ("con", "_con"),
        ("dot.", "dot_"),
        ("space ", "space_"),
        ("x/.. /y", "x/.._/y"),
        ("tab\t", "tab_"),
        ("./b//c", "b/c"),
        ("d\\e", "d/e"),
    ];
    let archive = zipped(&place, &files.map(|(from, _)| (from, from)));
    let result = place.unpack(&archive).unwrap();
    assert_eq!(result.failed, []);
    for (from, to) in files {
        assert_eq!(place.out()[to].as_deref(), Some(from.as_bytes()), "{to}");
    }
    let renamed: Vec<_> = result
        .renamed
        .iter()
        .map(|item| item.from.as_str())
        .collect();
    assert_eq!(
        renamed,
        [
            "12:30?.txt",
            "a.txt:stream",
            "aux",
            "aux/NUL.txt",
            "con",
            "dot.",
            "space ",
            "x/.. ",
            "tab\t"
        ]
    );
    assert_eq!(result.renamed[2].to, Path::new("_aux"));
}

#[test]
fn names_that_are_too_long_or_deep_are_refused() {
    let place = Place::new();
    let (long, deep) = ("n".repeat(256), "d/".repeat(300) + "f");
    let archive = zipped(&place, &[(&long, ""), (&deep, ""), ("good", "")]);
    let result = place.unpack(&archive).unwrap();
    let codes: Vec<_> = result.failed.iter().map(|error| error.code).collect();
    assert_eq!(codes, [ErrorCode::PathTooLong; 2]);
    assert_eq!(place.out().len(), 1);
}

#[test]
fn entries_with_the_same_name_do_not_replace_each_other() {
    let place = Place::new();
    let (file, folder) = (::tar::EntryType::Regular, ::tar::EntryType::Directory);
    let archive = tarred(
        &place,
        &[
            (b"a.txt", file, "1"),
            (b"A.TXT", file, "2"),
            (b"a.txt", file, "3"),
            (b"Dir", folder, ""),
            (b"dir/b", file, "4"),
            (b"dir", file, "5"),
            (b"a.txt/c", file, "6"),
            (b"a.txt", folder, ""),
        ],
    );
    let result = place.unpack(&archive).unwrap();
    let expected = [
        ("A (2).TXT", "2"),
        ("Dir/b", "4"),
        ("a (3).txt", "3"),
        ("a.txt", "1"),
        ("dir (2)", "5"),
    ];
    let mut found = place.out();
    found.retain(|_, content| content.is_some());
    let expected = expected.map(|(name, text)| (name.to_owned(), Some(text.as_bytes().to_vec())));
    assert_eq!(found, BTreeMap::from(expected));
    let taken = ErrorCode::AlreadyExists;
    assert_eq!(codes(&result.failed), [("c", taken), ("a.txt", taken)]);
    assert_eq!(result.renamed.len(), 3);
}

#[test]
fn repeated_names_in_a_zip_are_reported() {
    let place = Place::new();
    let archive = zipped(&place, &[("aaaa", "1"), ("bbbb", "2"), ("c", "3")]);
    let mut bytes = fs::read(&archive).unwrap();
    for at in 0..bytes.len() - 4 {
        if &bytes[at..at + 4] == b"bbbb" {
            bytes[at..at + 4].copy_from_slice(b"aaaa");
        }
    }
    fs::write(&archive, bytes).unwrap();
    let result = place.unpack(&archive).unwrap();
    assert_eq!(codes(&result.failed), [("aaaa", ErrorCode::AlreadyExists)]);
    assert_eq!(result.files, 2);
}

#[test]
fn links_and_devices_are_not_created() {
    let place = Place::new();
    let mut archive = ::zip::ZipWriter::new(File::create(place.path("links.zip")).unwrap());
    let options = ::zip::write::SimpleFileOptions::default();
    archive
        .add_symlink("link", "../../secret", options)
        .unwrap();
    archive.start_file("link/file", options).unwrap();
    archive.finish().unwrap();
    let result = place.unpack(&place.path("links.zip")).unwrap();
    assert_eq!(codes(&result.failed), [("link", ErrorCode::Unsupported)]);
    // What would have been written through the link is in a real folder.
    assert_eq!(
        place.out().into_keys().collect::<Vec<_>>(),
        ["link", "link/file"]
    );

    use ::tar::EntryType as Type;
    let kinds = [
        Type::Symlink,
        Type::Link,
        Type::Fifo,
        Type::Char,
        Type::Block,
    ];
    let files = kinds.map(|kind| (&b"x"[..], kind, ""));
    let result = place.unpack(&tarred(&place, &files)).unwrap();
    assert_eq!(codes(&result.failed), [("x", ErrorCode::Unsupported); 5]);
    assert!(place.out().is_empty());
}

#[test]
fn archives_that_expand_too_much_are_stopped() {
    let place = Place::new();
    place.write("in/a.bin", vec![0; 3 << 20]);
    fn little(_: &Path) -> Option<system::Space> {
        let total = 100 << 30;
        Some(system::Space {
            free: 60 << 20,
            total,
        })
    }
    let small = Limits {
        allowed: 1 << 20,
        ratio: 10,
        // Half of a real drive would be enough for these files.
        space: |_| None,
        ..LIMITS
    };
    let full = Limits {
        space: little,
        ..LIMITS
    };
    let few = Limits {
        entries: 1,
        ..LIMITS
    };
    let cases = [
        (small, ErrorCode::TooLarge),
        (full, ErrorCode::Cancelled),
        (few, ErrorCode::TooLarge),
    ];
    for format in all_formats() {
        let archive = place.path(&format!("{format:?}.tmp"));
        pack_all(&place, &archive, format);
        for (limits, code) in cases {
            let control = control();
            let out = place.empty_out();
            let unpack = || unpack_within(&archive, &out, &[], None, &control, limits, None);
            // Waits for more space on a full drive.
            let result = while_waiting(&control, Control::cancel, unpack);
            // An uncompressed archive does not expand.
            if limits.ratio == 10 && format == Format::Tar(None) {
                assert_eq!(result.unwrap().files, 1);
                continue;
            }
            assert_eq!(result.unwrap_err().code, code, "{format:?}");
            assert!(!place.out().contains_key("in/a.bin"), "{format:?}");
            assert_eq!(control.bytes(), 0, "{format:?}");
        }
    }
}

/// Does `end` as soon as the work pauses.
fn while_waiting<T: Send>(
    control: &Control,
    end: impl Fn(&Control) + Sync,
    work: impl FnOnce() -> T + Send,
) -> T {
    thread::scope(|scope| {
        let work = scope.spawn(work);
        while !work.is_finished() {
            if control.is_paused() {
                end(control);
            }
            thread::sleep(Duration::from_millis(1));
        }
        work.join().unwrap()
    })
}

#[test]
fn unpacking_goes_on_when_a_full_drive_has_space_again() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static FREE: AtomicU64 = AtomicU64::new(0);
    fn space(_: &Path) -> Option<system::Space> {
        Some(system::Space {
            free: FREE.load(Ordering::Relaxed),
            total: 1 << 40,
        })
    }
    let place = Place::new();
    place.write("in/a.bin", noise(300_000));
    let limits = Limits { space, ..LIMITS };
    for format in all_formats() {
        let archive = place.path(&format!("{format:?}.tmp"));
        pack_all(&place, &archive, format);
        FREE.store(0, Ordering::Relaxed);
        let control = control();
        let out = place.empty_out();
        let unpack = || unpack_within(&archive, &out, &[], None, &control, limits, None);
        let pauses = std::sync::atomic::AtomicUsize::new(0);
        let result = while_waiting(
            &control,
            |control| {
                // The first time the user makes too little room.
                let free = [1 << 20, 1 << 30][pauses.fetch_add(1, Ordering::Relaxed)];
                FREE.store(free, Ordering::Relaxed);
                control.resume();
            },
            unpack,
        );
        assert_eq!(result.unwrap().files, 1, "{format:?}");
        assert_eq!(pauses.load(Ordering::Relaxed), 2, "{format:?}");
        assert_eq!(place.out()["in/a.bin"].as_deref(), Some(&*noise(300_000)));
    }
}

#[test]
fn chinese_names_without_an_encoding_are_recognized() {
    let place = Place::new();
    let names = [
        "新建文件夹/季度报告.docx",
        "新建文件夹/会议纪要（最终版）.txt",
        "说明.txt",
    ];
    let encoded = names.map(|name| encoding_rs::GBK.encode(name).0.into_owned());
    let mut archive = ::zip::ZipWriter::new(File::create(place.path("gbk.zip")).unwrap());
    for name in &encoded {
        let options = ::zip::write::SimpleFileOptions::default().name(name);
        archive.start_file_with_options(options).unwrap();
    }
    archive.finish().unwrap();
    let files: Vec<_> = encoded
        .iter()
        .map(|name| (name.as_slice(), ::tar::EntryType::Regular, ""))
        .collect();
    for archive in [place.path("gbk.zip"), tarred(&place, &files)] {
        let listing = list(&archive, None, &control()).unwrap();
        let found: Vec<_> = listing
            .entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        assert_eq!(found, names);
        assert_eq!(
            place
                .unpack_with(&archive, &["说明.txt"], None)
                .unwrap()
                .files,
            1
        );
        assert_eq!(place.out().into_keys().collect::<Vec<_>>(), ["说明.txt"]);
    }
}

#[test]
fn chosen_entries_are_unpacked() {
    let place = Place::new();
    for name in ["in/a/1", "in/a/b/2", "in/ab", "in/c/3"] {
        place.write(name, name);
    }
    for format in all_formats() {
        let archive = place.path(&format!("{format:?}.tmp"));
        pack_all(&place, &archive, format);
        let result = place.unpack_with(&archive, &["in/a", "in/c/3", "in/none"], None);
        let result = result.unwrap();
        assert_eq!(
            codes(&result.failed),
            [("none", ErrorCode::NotFound)],
            "{format:?}"
        );
        let mut found = place.out();
        found.retain(|_, content| content.is_some());
        let found: Vec<_> = found.into_keys().collect();
        assert_eq!(found, ["in/a/1", "in/a/b/2", "in/c/3"], "{format:?}");
    }
}

#[test]
fn a_single_compressed_file_is_unpacked() {
    let place = Place::new();
    // Two parts after each other, as `cat` makes them.
    let mut bytes = Vec::new();
    for part in ["first ", "second"] {
        let mut encoder = GzEncoder::new(&mut bytes, flate2::Compression::default());
        encoder.write_all(part.as_bytes()).unwrap();
        encoder.finish().unwrap();
    }
    let archive = place.write("notes.txt.gz", &bytes);
    place.unpack(&archive).unwrap();
    assert_eq!(
        place.out()["notes.txt"].as_deref(),
        Some(&b"first second"[..])
    );

    let archive = place.write("notes.txt.gz", &bytes[..bytes.len() - 3]);
    let result = place.unpack(&archive).unwrap();
    assert_eq!(codes(&result.failed), [("notes.txt", ErrorCode::Corrupt)]);
}

#[test]
fn other_files_are_not_archives() {
    let place = Place::new();
    for (name, content, code) in [
        ("a.txt", &b"text"[..], ErrorCode::Unsupported),
        ("a.zip", b"text", ErrorCode::Corrupt),
        ("a.7z", b"", ErrorCode::Corrupt),
        ("a.rar", b"Rar!\x1a\x07\x05", ErrorCode::Corrupt),
        ("b.zip", b"PK\x03\x04", ErrorCode::Corrupt),
        ("b.7z", b"7z\xBC\xAF\x27\x1C", ErrorCode::Corrupt),
    ] {
        let archive = place.write(name, content);
        let error = place.unpack(&archive).unwrap_err();
        assert_eq!(error.code, code, "{name}");
        assert!(error.path.unwrap().ends_with(name));
    }
    let error = place.unpack(&place.path("missing.zip")).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[test]
fn more_files_than_the_original_zip_format_allows() {
    let place = Place::new();
    let path = place.path("many.zip");
    let mut archive = ::zip::ZipWriter::new(BufWriter::new(File::create(&path).unwrap()));
    for number in 0..70_000 {
        let options = ::zip::write::SimpleFileOptions::default();
        archive.start_file(number.to_string(), options).unwrap();
    }
    archive.finish().unwrap();
    assert_eq!(list(&path, None, &control()).unwrap().entries.len(), 70_000);
    assert_eq!(place.unpack_with(&path, &["69999"], None).unwrap().files, 1);
}

#[test]
fn rar_archives_are_read() {
    let place = Place::new();
    let result = place.unpack(&data("rar.rar")).unwrap();
    // It contains a link.
    assert_eq!(
        codes(&result.failed),
        [("testlink", ErrorCode::Unsupported)]
    );
    assert_eq!(
        place.out()["test.txt"].as_deref(),
        Some(&b"test text document\r\n"[..])
    );

    let result = place
        .unpack(&data("rar5_multiple_files_solid.rar"))
        .unwrap();
    assert_eq!((result.files, result.failed.len()), (4, 0));
    // Finds the other parts next to the first one.
    let result = place
        .unpack(&data("rar_multivolume_single_file.part1.rar"))
        .unwrap();
    assert_eq!((result.files, result.failed.len()), (1, 0));
    for name in ["rar5_win32.rar", "rar_unicode.rar"] {
        let listing = list(&data(name), None, &control()).unwrap();
        assert!(
            listing.entries.iter().any(|entry| entry.modified.is_some()),
            "{name}"
        );
        assert!(place.unpack(&data(name)).unwrap().files > 0, "{name}");
    }
}

#[test]
fn encrypted_rar_archives_are_not_supported() {
    let place = Place::new();
    let listing = list(&data("rar5_encrypted.rar"), None, &control()).unwrap();
    assert!(listing.entries.iter().any(|entry| entry.encrypted));
    let result = place.unpack(&data("rar5_encrypted.rar")).unwrap();
    assert!(
        result
            .failed
            .iter()
            .any(|error| error.code == ErrorCode::Unsupported)
    );
    let error = place
        .unpack(&data("rar5_encrypted_filenames.rar"))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
}

#[cfg(windows)]
#[test]
fn attributes_and_the_mark_of_the_internet_are_kept() {
    use std::os::windows::fs::MetadataExt;
    let place = Place::new();
    let hidden = place.write("in/hidden.txt", "x");
    system::set_attributes(&hidden, 0x3);
    for format in [Format::Zip, Format::SevenZip] {
        let archive = place.path(&format!("{format:?}.tmp"));
        pack_all(&place, &archive, format);
        system::set_mark(&archive, b"[ZoneTransfer]\r\nZoneId=3\r\n");
        let mark = system::mark(&archive);
        place.unpack(&archive).unwrap();
        let file = place.path("out/in/hidden.txt");
        let attributes = fs::metadata(&file).unwrap().file_attributes();
        // Read-only comes back. Hidden files would arrive without anyone noticing.
        assert_eq!(attributes & 0x3, 0x1, "{format:?}");
        // Wine has no alternate data streams, so there is no mark on either side.
        assert_eq!(system::mark(&file), mark, "{format:?}");
    }
}

#[test]
fn local_dates_are_converted() {
    let date = system::Date {
        year: 2006,
        month: 7,
        day: 24,
        hour: 13,
        minute: 5,
        second: 58,
    };
    let time = system::from_local(date).unwrap();
    assert_eq!(system::to_local(time), Some(date));
    let utc = system::from_utc(date).unwrap();
    let since = utc
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    assert_eq!(since, 1_153_746_358);
    let ticks = system::to_ticks(utc).unwrap();
    assert_eq!(system::from_ticks(ticks), Some(utc));
}
