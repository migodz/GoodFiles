//! Archives that are damaged, made by unusual programs, or made to do harm.

use super::*;
use crate::archive::text::Names;
use crate::archive::unpack::Renamed;
use ::tar::{EntryType, Header};
use flate2::Crc;

/// Writes the entries one after the other, so that extensions can be put before them.
fn raw_tar(place: &Place, name: &str, entries: &[(&[u8], EntryType, &[u8])]) -> PathBuf {
    let mut bytes = Vec::new();
    for (name, kind, content) in entries {
        bytes.extend(header(name, *kind, content.len() as u64).as_bytes());
        bytes.extend(*content);
        bytes.resize(bytes.len().next_multiple_of(512), 0);
    }
    bytes.resize(bytes.len() + 1024, 0);
    place.write(name, bytes)
}

fn header(name: &[u8], kind: EntryType, size: u64) -> Header {
    let mut header = Header::new_gnu();
    header.as_old_mut().name[..name.len()].copy_from_slice(name);
    header.set_entry_type(kind);
    header.set_size(size);
    header.set_cksum();
    header
}

fn field(key: &str, value: &str) -> String {
    let rest = key.len() + value.len() + 3;
    let length = (rest..).find(|length| length - length.to_string().len() == rest);
    format!("{} {key}={value}\n", length.unwrap())
}

fn fields(fields: &[(&str, &str)]) -> Vec<u8> {
    let text = fields.iter().map(|(key, value)| field(key, value));
    text.collect::<String>().into_bytes()
}

#[test]
fn enormous_names_end_the_reading_of_a_tar() {
    let place = Place::new();
    let long = vec![b'n'; 6 << 20];
    for kind in [
        EntryType::GNULongName,
        EntryType::GNULongLink,
        EntryType::XHeader,
    ] {
        let entries = [
            (&b"a"[..], EntryType::Regular, &b"1"[..]),
            (b"b", kind, &long),
            (b"b", EntryType::Regular, b"2"),
        ];
        let archive = raw_tar(&place, "test.tar", &entries);
        let listing = list(&archive, None, &control()).unwrap();
        assert_eq!(listing.entries.len(), 1, "{kind:?}");
        assert_eq!(listing.damaged.unwrap().code, ErrorCode::Corrupt);
        let result = place.unpack(&archive).unwrap();
        assert_eq!(result.files, 1);
        assert_eq!(result.damaged.unwrap().code, ErrorCode::Corrupt);
    }
}

/// The library passes over the content of a global header by the size in the header, and reads the
/// records of a file only up to the first one that makes no sense.
#[test]
fn sizes_that_the_library_ignores_let_nothing_pass() {
    let place = Place::new();
    let long = vec![b'n'; 6 << 20];
    let size = field("size", &u64::MAX.to_string());
    let wrong = [("bad\n", &*size), ("", "10 size=x\n"), ("", &*size)];
    let wrong = wrong.map(|(before, after)| [before, after].concat() + &size);
    for (kind, records) in [
        (EntryType::XGlobalHeader, &*size),
        (EntryType::XHeader, &*wrong[0]),
        (EntryType::XHeader, &*wrong[1]),
    ] {
        let entries = [
            (&b"g"[..], kind, records.as_bytes()),
            (b"a", EntryType::Regular, b""),
            (b"b", EntryType::GNULongName, &long),
            (b"b", EntryType::Regular, b"2"),
        ];
        let archive = raw_tar(&place, "test.tar", &entries);
        let listing = list(&archive, None, &control()).unwrap();
        assert_eq!(listing.entries.len(), 1, "{records:?}");
        assert_eq!(listing.damaged.unwrap().code, ErrorCode::Corrupt);
    }
    // Without the last record, everything is ignored in the same way and nothing is damaged.
    let entries = [
        (&b"g"[..], EntryType::XHeader, wrong[0].as_bytes()),
        (b"a", EntryType::Regular, b"1"),
        (b"b", EntryType::Regular, b"2"),
    ];
    let archive = raw_tar(&place, "test.tar", &entries);
    assert_eq!(place.unpack(&archive).unwrap().files, 2);
}

/// The older kind of sparse files has two sizes in its header: with and without the zeros. Only the
/// one without them says where the next entry begins, unless a record that the library reads does.
#[test]
fn sizes_of_sparse_files_let_nothing_pass() {
    const LARGE: u64 = 1 << 60;
    let sparse = |size: u64| {
        let mut header = header(b"a", EntryType::GNUSparse, 0);
        let number = |value: u64, field: &mut [u8; 12]| {
            *field = [0; 12];
            field[0] = 0x80;
            field[4..].copy_from_slice(&value.to_be_bytes());
        };
        let gnu = header.as_gnu_mut().unwrap();
        number(size, &mut gnu.realsize);
        // One part without content at the end.
        number(size, &mut gnu.sparse[0].offset);
        number(0, &mut gnu.sparse[0].numbytes);
        header.set_cksum();
        header.as_bytes().to_vec()
    };
    let place = Place::new();
    let size = field("size", &LARGE.to_string());
    for (records, large) in [
        ("comment", LARGE),
        (&*["bad\n", &*size].concat(), 0),
        (&*["10 size=x\n", &*size].concat(), 0),
        (&*[&*field("size", "0"), &*size].concat(), LARGE),
    ] {
        let long = vec![b'n'; 6 << 20];
        let before = raw_tar(
            &place,
            "a.tar",
            &[(b"g", EntryType::XHeader, records.as_bytes())],
        );
        let after = raw_tar(
            &place,
            "b.tar",
            &[
                (b"b", EntryType::GNULongName, &long),
                (b"b", EntryType::Regular, b"2"),
            ],
        );
        let mut bytes = fs::read(before).unwrap();
        bytes.truncate(1024);
        bytes.extend(sparse(large));
        bytes.extend(fs::read(after).unwrap());
        let archive = place.write("test.tar", bytes);
        let listing = list(&archive, None, &control()).unwrap();
        let found: Vec<_> = listing.entries.iter().map(|e| (&*e.path, e.size)).collect();
        assert_eq!(found, [("a", Some(large))], "{records:?}");
        assert_eq!(listing.damaged.unwrap().code, ErrorCode::Corrupt);
    }
}

/// A folder is named with the whole path to it, so many levels take up far more than the names.
#[test]
fn what_is_remembered_about_new_names_has_a_limit() {
    let place = Place::new();
    let deep = "a?/".repeat(100);
    let paths: Vec<String> = (0..10).map(|number| format!("{number}/{deep}f")).collect();
    let paths: Vec<_> = paths.iter().map(|path| (&**path, "")).collect();
    let archive = zipped(&place, &paths);
    let unpack = |names| {
        let limits = Limits { names, ..LIMITS };
        let out = place.empty_out();
        unpack_within(&archive, &out, &[], None, &control(), limits, None)
    };
    let kept = unpack(usize::MAX).unwrap().renamed;
    let size = |item: &Renamed| item.from.len() + item.to.as_os_str().len();
    let kept: usize = kept.iter().map(size).sum();
    assert!(kept > 200_000, "{kept}");
    let error = unpack(kept / 2).err().map(|error| error.code);
    assert_eq!(error, Some(ErrorCode::TooLarge));
}

/// Every whole number of blocks is a valid end for the library.
#[test]
fn a_tar_without_its_end_is_reported() {
    let place = Place::new();
    let file = |name: &'static [u8]| (name, EntryType::Regular, &b"content"[..]);
    let archive = raw_tar(&place, "test.tar", &[file(b"a"), file(b"b"), file(b"c")]);
    let bytes = fs::read(&archive).unwrap();
    for (length, files) in [(1024, 1), (2048, 2), (3072, 3)] {
        let archive = place.write("short.tar", &bytes[..length]);
        let result = place.unpack(&archive).unwrap();
        assert_eq!((result.files, result.failed.len()), (files, 0));
        assert_eq!(result.damaged.unwrap().code, ErrorCode::Corrupt, "{length}");
        let listing = list(&archive, None, &control()).unwrap();
        assert!(listing.damaged.is_some(), "{length}");
    }
    // One empty block is enough.
    let archive = place.write("short.tar", &bytes[..3584]);
    assert_eq!(place.unpack(&archive).unwrap().damaged, None);
}

/// The library stops after what the gate lets through, whatever the archive says.
#[test]
fn only_little_is_read_between_the_entries_of_a_tar() {
    struct Endless(Vec<u8>, usize, Rc<Cell<u64>>);
    use std::cell::Cell;
    use std::rc::Rc;
    impl Read for Endless {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            for byte in buffer.iter_mut() {
                *byte = self.0.get(self.1).copied().unwrap_or(b'n');
                self.1 += 1;
            }
            self.2.set(self.2.get() + buffer.len() as u64);
            Ok(buffer.len())
        }
    }
    let read = Rc::new(Cell::new(0));
    let start = header(b"x", EntryType::GNULongName, 1 << 40);
    let endless = Endless(start.as_bytes().to_vec(), 0, read.clone());
    let control = control();
    let mut archive = ::tar::Archive::new(tar::Stream::new(Box::new(endless), &control).0);
    assert!(archive.entries().unwrap().next().unwrap().is_err());
    assert!(read.get() <= 5 << 20, "{}", read.get());
}

#[test]
fn paths_that_are_too_long_for_windows_are_refused() {
    let place = Place::new();
    let long = "名字/".repeat(12_000);
    let longest = "n".repeat(3 << 20);
    let archive = raw_tar(
        &place,
        "test.tar",
        &[
            (b"x", EntryType::GNULongName, long.as_bytes()),
            (b"x", EntryType::Regular, b"1"),
            (b"x", EntryType::GNULongName, longest.as_bytes()),
            (b"x", EntryType::Regular, b"2"),
            (b"good", EntryType::Regular, b"3"),
        ],
    );
    let listing = list(&archive, None, &control()).unwrap();
    for entry in &listing.entries[..2] {
        assert_eq!(entry.path.encode_utf16().count(), 32_768);
    }
    let result = place.unpack(&archive).unwrap();
    let codes: Vec<_> = result.failed.iter().map(|error| error.code).collect();
    assert_eq!(codes, [ErrorCode::PathTooLong; 2]);
    assert_eq!(place.out().len(), 1);

    // Half a character does not count.
    let path = format!("{}📁", "a".repeat(32_766));
    assert_eq!(safe::plain(&path), path);
    assert_eq!(safe::parts(&path).unwrap_err().code, ErrorCode::PathTooLong);
}

#[test]
fn all_names_together_have_a_limit() {
    let mut tally = Tally::default();
    let name = MOST_NAMES / 4;
    for _ in 0..4 {
        tally.add(name, (10, MOST_NAMES)).unwrap();
    }
    let error = tally.add(1, (10, MOST_NAMES)).unwrap_err();
    assert_eq!(error.code, ErrorCode::TooLarge);
    let mut tally = Tally::default();
    tally.add(1, (1, 2)).unwrap();
    assert_eq!(tally.add(1, (1, 2)).unwrap_err().code, ErrorCode::TooLarge);
}

#[test]
fn the_name_of_a_folder_does_not_decide_about_the_format() {
    let place = Place::new();
    for name in ["BZhang", "PK\u{3}\u{4}", "\u{1f}x"] {
        let archive = raw_tar(
            &place,
            "test.tar",
            &[
                (name.as_bytes(), EntryType::Directory, b""),
                (b"a", EntryType::Regular, b"x"),
            ],
        );
        assert_eq!(Format::detect(&archive).unwrap(), Format::Tar(None));
        assert_eq!(place.unpack(&archive).unwrap().files, 1, "{name:?}");
    }
}

#[test]
fn a_damaged_file_in_a_7z_block_spares_the_others() {
    let place = Place::new();
    // Data that cannot be compressed is stored as it is on every level.
    let content = noise(9000);
    for (name, part) in ["a", "b", "c"].iter().zip(content.chunks(3000)) {
        place.write(&format!("in/{name}"), part);
    }
    let items = [place.path("in")];
    let archive = place.path("new.7z");
    let format = Format::SevenZip;
    for (level, key) in [
        (Store, None),
        (Store, Some("geheim")),
        (Normal, None),
        (Normal, Some("geheim")),
    ] {
        let case = format!("{level:?} {key:?}");
        let _ = fs::remove_file(&archive);
        let secret = secret(key);
        pack(
            &items,
            &archive,
            format,
            level,
            secret.as_ref(),
            &control(),
            None,
        )
        .unwrap();
        let mut bytes = fs::read(&archive).unwrap();
        // The files begin after 32 bytes. Damage to encrypted data spreads to the next 16 bytes.
        bytes[32 + 4500] ^= 1;
        fs::write(&archive, bytes).unwrap();
        let result = place.unpack_with(&archive, &[], key).unwrap();
        assert_eq!(codes(&result.failed), [("b", ErrorCode::Corrupt)], "{case}");
        assert_eq!(result.files, 2, "{case}");
        let out = place.out();
        assert_eq!(out["in/c"].as_deref(), Some(&content[6000..]), "{case}");
        assert!(!out.contains_key("in/b"), "{case}");
        // Skipping the damaged file changes nothing.
        let result = place.unpack_with(&archive, &["in/c"], key).unwrap();
        assert_eq!((result.files, result.failed.len()), (1, 0), "{case}");
    }
}

/// Compressed data that cannot be decoded ends the block.
#[test]
fn the_rest_of_a_7z_block_is_lost_when_it_cannot_be_decoded() {
    let place = Place::new();
    for name in ["a", "b", "c"] {
        place.write(&format!("in/{name}"), name.repeat(200_000));
    }
    let archive = place.path("new.7z");
    pack_all(&place, &archive, Format::SevenZip);
    let mut bytes = fs::read(&archive).unwrap();
    // The first byte of a part tells its kind, and 3 is none.
    bytes[32] = 3;
    fs::write(&archive, bytes).unwrap();
    let result = place.unpack(&archive).unwrap();
    let wrong = ErrorCode::Corrupt;
    let expected = [("a", wrong), ("b", wrong), ("c", wrong)];
    assert_eq!(codes(&result.failed), expected);
    assert_eq!(result.files, 0);
}

#[test]
fn sparse_files_in_a_tar_come_back_with_their_zeros() {
    let place = Place::new();
    // Ten zeros, `abc`, zeros up to 2000, `end`, zeros up to 3000.
    let mut content = b"2\n10\n3\n2000\n3\n".to_vec();
    content.resize(512, 0);
    content.extend(b"abcend");
    let known = fields(&[
        ("GNU.sparse.major", "1"),
        ("GNU.sparse.minor", "0"),
        ("GNU.sparse.name", "folder/数据.img"),
        ("GNU.sparse.realsize", "3000"),
    ]);
    let old = fields(&[
        ("GNU.sparse.size", "3000"),
        ("GNU.sparse.numblocks", "2"),
        ("GNU.sparse.map", "10,3,2000,3"),
    ]);
    let kind = EntryType::XHeader;
    let entry = (&b"GNUSparseFile.0/x"[..], EntryType::Regular, &content[..]);
    let archive = raw_tar(
        &place,
        "test.tar",
        &[
            (b"x", kind, &known),
            entry,
            (b"x", kind, &old),
            (b"old.img", EntryType::Regular, b"abcend"),
            (b"last", EntryType::Regular, b"last"),
        ],
    );
    let listing = list(&archive, None, &control()).unwrap();
    let found: Vec<_> = listing.entries.iter().map(|e| (&*e.path, e.size)).collect();
    let expected = [
        ("folder/数据.img", Some(3000)),
        ("old.img", Some(3000)),
        ("last", Some(4)),
    ];
    assert_eq!(found, expected);
    let result = place.unpack(&archive).unwrap();
    assert_eq!(codes(&result.failed), [("old.img", ErrorCode::Unsupported)]);
    let mut expected = vec![0; 3000];
    expected[10..13].copy_from_slice(b"abc");
    expected[2000..2003].copy_from_slice(b"end");
    let out = place.out();
    assert_eq!(out["folder/数据.img"].as_ref(), Some(&expected));
    assert_eq!(out["last"].as_deref(), Some(&b"last"[..]));

    // Places that make no sense.
    for map in [
        "1\n10\n3000\n",
        "2\n10\n3\n5\n3\n",
        "x\n",
        "9999999\n",
        "1\n0\n9\n",
    ] {
        let mut content = map.as_bytes().to_vec();
        content.resize(512, 0);
        content.extend(b"abcend");
        let entries = [(&b"x"[..], kind, &known[..]), (entry.0, entry.1, &content)];
        let archive = raw_tar(&place, "test.tar", &entries);
        let result = place.unpack(&archive).unwrap();
        let expected = [("数据.img", ErrorCode::Corrupt)];
        assert_eq!(codes(&result.failed), expected, "{map:?}");
    }
}

#[test]
fn skipped_files_of_a_solid_archive_are_counted_and_can_be_stopped() {
    /// Cancels at the first entry and counts what is skipped.
    struct Watch<'a> {
        control: &'a Control,
        cancel: bool,
        skipped: u64,
        read: usize,
    }
    impl Visit for Watch<'_> {
        fn wants(&self, entry: &Entry) -> bool {
            entry.path.ends_with("test4.bin")
        }
        fn entry(&mut self, entry: &Entry, data: &mut Data<'_>) -> Result<()> {
            if self.wants(entry) {
                receive(data, &mut |data| {
                    self.read += data.len();
                    Ok(())
                })?;
            }
            Ok(())
        }
        fn skip(&mut self, bytes: u64) -> Result<()> {
            if self.cancel {
                self.control.cancel();
            }
            self.skipped += bytes;
            Ok(())
        }
    }
    let place = Place::new();
    let archive = data("rar5_multiple_files_solid.rar");
    let listing = list(&archive, None, &control()).unwrap();
    let last = &listing.entries[3];
    assert!(last.path.ends_with("test4.bin"), "{}", last.path);
    let before: u64 = listing.entries[..3].iter().filter_map(|e| e.size).sum();
    for cancel in [false, true] {
        let control = control();
        let mut watch = Watch {
            control: &control,
            cancel,
            skipped: 0,
            read: 0,
        };
        let result = read(&archive, Format::Rar, None, (&control, true), &mut watch);
        if cancel {
            assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
            assert!(watch.skipped < before && watch.read == 0);
        } else {
            result.unwrap();
            assert_eq!(watch.skipped, before);
            assert_eq!(Some(watch.read as u64), last.size);
        }
    }

    // The same limit for all formats.
    place.write("in/a", noise(100_000));
    place.write("in/b", "b");
    let sevenz = place.path("new.7z");
    pack_all(&place, &sevenz, Format::SevenZip);
    let gzip = place.path("new.tgz");
    pack_all(&place, &gzip, TARS[1]);
    let cases = [
        (archive, &*last.path, before),
        (sevenz, "in/b", 100_000),
        (gzip, "in/b", 100_000),
    ];
    for (archive, chosen, size) in cases {
        let little = Limits {
            skipped: size - 1,
            ..LIMITS
        };
        for (limits, stopped) in [(LIMITS, false), (little, true)] {
            let (out, chosen) = (place.empty_out(), [chosen.to_owned()]);
            let result = unpack_within(&archive, &out, &chosen, None, &control(), limits, None);
            let code = result.map(|result| result.files).map_err(|e| e.code);
            let expected = if stopped {
                Err(ErrorCode::TooLarge)
            } else {
                Ok(1)
            };
            assert_eq!(code, expected, "{archive:?}");
        }
    }
}

#[test]
fn a_damaged_file_in_a_solid_rar_spares_the_others() {
    let place = Place::new();
    let mut bytes = fs::read(data("rar5_multiple_files_solid.rar")).unwrap();
    change_checksum(&mut bytes, b"test2.bin");
    let archive = place.write("damaged.rar", bytes);
    let result = place.unpack(&archive).unwrap();
    assert_eq!(codes(&result.failed), [("test2.bin", ErrorCode::Corrupt)]);
    assert_eq!(result.files, 3);
}

/// Changes the checksum of a file in a RAR 5 archive, and that of the header around it.
fn change_checksum(bytes: &mut [u8], name: &[u8]) {
    let at = bytes.windows(name.len()).position(|part| part == name);
    let at = at.unwrap();
    // Before the name: its length, the system, the method in two bytes, the checksum.
    let sum = at - 1 - 1 - 2 - 4;
    // The header starts with its checksum and its length in one byte.
    let start = (at - 60..at).find(|start| {
        let length = usize::from(bytes[start + 4]);
        let mut crc = Crc::new();
        crc.update(bytes.get(start + 4..start + 5 + length).unwrap_or_default());
        crc.sum().to_le_bytes() == bytes[*start..start + 4]
    });
    let start = start.unwrap();
    bytes[sum] ^= 1;
    let mut crc = Crc::new();
    crc.update(&bytes[start + 4..start + 5 + usize::from(bytes[start + 4])]);
    bytes[start..start + 4].copy_from_slice(&crc.sum().to_le_bytes());
}

/// Files with one repeated byte become more than 2000 times smaller.
#[test]
fn what_was_packed_can_be_unpacked() {
    fn roomy(_: &Path) -> Option<system::Space> {
        let (free, total) = (20 << 20, 100 << 20);
        Some(system::Space { free, total })
    }
    fn tight(_: &Path) -> Option<system::Space> {
        let (free, total) = (12 << 20, 100 << 20);
        Some(system::Space { free, total })
    }
    let place = Place::new();
    place.write("in/zeros", vec![0; 8 << 20]);
    let limits = |space| Limits {
        allowed: 1 << 20,
        space,
        ..LIMITS
    };
    for format in [Format::SevenZip, TARS[2], TARS[3], TARS[4]] {
        let archive = place.path(&format!("{format:?}.tmp"));
        pack_all(&place, &archive, format);
        assert!(fs::metadata(&archive).unwrap().len() * 2000 < 8 << 20);
        let unpack = |space| {
            let out = place.empty_out();
            unpack_within(&archive, &out, &[], None, &control(), limits(space), None)
        };
        assert_eq!(unpack(roomy).unwrap().files, 1, "{format:?}");
        // More than half of the drive for an archive of a few hundred bytes.
        assert_eq!(unpack(tight).unwrap_err().code, ErrorCode::TooLarge);
        assert!(!place.out().contains_key("in/zeros"));
    }
}

#[test]
fn a_zip_cannot_ask_for_any_amount_of_memory() {
    let place = Place::new();
    let content = "GoodFiles ".repeat(1000);
    for (method, name) in [
        (::zip::CompressionMethod::Lzma, "lzma"),
        (::zip::CompressionMethod::Xz, "xz"),
    ] {
        for key in [None, Some("geheim")] {
            let path = place.path("test.zip");
            if method == ::zip::CompressionMethod::Lzma {
                // The library cannot write it.
                if key.is_some() {
                    continue;
                }
                fs::write(&path, zip_with_lzma(content.as_bytes(), 16 << 20)).unwrap();
            } else {
                let mut archive = ::zip::ZipWriter::new(File::create(&path).unwrap());
                let mut options =
                    ::zip::write::SimpleFileOptions::default().compression_method(method);
                if let Some(key) = key {
                    options = options.with_aes_encryption(::zip::AesMode::Aes256, key);
                }
                archive.start_file("a.txt", options).unwrap();
                archive.write_all(content.as_bytes()).unwrap();
                archive.finish().unwrap();
            }
            let result = place.unpack_with(&path, &[], key).unwrap();
            assert_eq!(result.failed, [], "{name} {key:?}");
            assert_eq!(place.out()["a.txt"].as_deref(), Some(content.as_bytes()));
        }
    }

    // A dictionary of 4 GB does no harm for a small file, because no more than the size of the file
    // is used, and fails for a large one.
    let mut bytes = zip_with_lzma(content.as_bytes(), u32::MAX - 15);
    let archive = place.write("large.zip", &bytes);
    assert_eq!(place.unpack(&archive).unwrap().files, 1);
    for signature in [&b"PK\x01\x02"[..], b"PK\x03\x04"] {
        let at = bytes.windows(4).position(|part| part == signature).unwrap();
        let at = at + if signature[2] == 1 { 24 } else { 22 };
        bytes[at..at + 4].copy_from_slice(&0xF000_0000_u32.to_le_bytes());
    }
    let archive = place.write("large.zip", &bytes);
    let result = place.unpack(&archive).unwrap();
    assert_eq!(codes(&result.failed), [("a.txt", ErrorCode::TooLarge)]);

    // The same in XZ.
    let xz = xz_with_4_gb(content.as_bytes());
    let archive = place.write("large.zip", zip_of(95, content.as_bytes(), &xz));
    let result = place.unpack(&archive).unwrap();
    assert_eq!(codes(&result.failed), [("a.txt", ErrorCode::TooLarge)]);

    // Damage is still noticed.
    let mut bytes = zip_with_lzma(content.as_bytes(), 16 << 20);
    let at = bytes.windows(4).position(|part| part == b"PK\x01\x02");
    bytes[at.unwrap() + 16] ^= 1;
    let archive = place.write("damaged.zip", &bytes);
    let result = place.unpack(&archive).unwrap();
    assert_eq!(codes(&result.failed), [("a.txt", ErrorCode::Corrupt)]);
}

fn xz(content: &[u8]) -> Vec<u8> {
    let options = lzma_rust2::XzOptions::with_preset(1);
    let mut writer = lzma_rust2::XzWriter::new(Vec::new(), options).unwrap();
    writer.write_all(content).unwrap();
    writer.finish().unwrap()
}

/// The property 40 stands for a dictionary of 4 GB.
fn xz_with_4_gb(content: &[u8]) -> Vec<u8> {
    let mut xz = xz(content);
    let at = xz.windows(2).position(|part| part == [0x21, 1]).unwrap();
    xz[at + 2] = 40;
    let mut crc = Crc::new();
    let end = 12 + (usize::from(xz[12]) + 1) * 4 - 4;
    crc.update(&xz[12..end]);
    xz[end..end + 4].copy_from_slice(&crc.sum().to_le_bytes());
    xz
}

fn zip_with_lzma(content: &[u8], dictionary: u32) -> Vec<u8> {
    let options = lzma_rust2::LzmaOptions::with_preset(1);
    let properties = options.get_props();
    let mut writer = lzma_rust2::LzmaWriter::new_no_header(Vec::new(), &options, false).unwrap();
    writer.write_all(content).unwrap();
    let packed = writer.finish().unwrap();
    let mut data = vec![9, 20, 5, 0, properties];
    data.extend(dictionary.to_le_bytes());
    data.extend(packed);
    zip_of(14, content, &data)
}

/// A ZIP archive with the file `a.txt`.
fn zip_of(method: u16, content: &[u8], packed: &[u8]) -> Vec<u8> {
    zip_with(&[("a.txt", method, false, content, packed)])
}

/// Files with their names, methods, whether they are encrypted, contents, and compressed data.
pub type Parts<'a> = (&'a str, u16, bool, &'a [u8], &'a [u8]);

pub fn zip_with(files: &[Parts<'_>]) -> Vec<u8> {
    let size = |length: usize| u32::try_from(length).unwrap().to_le_bytes();
    let mut bytes = Vec::new();
    let mut index = Vec::new();
    for (name, method, encrypted, content, packed) in files {
        let mut common = vec![63, 0, u8::from(*encrypted), 0];
        common.extend(method.to_le_bytes());
        common.extend([0, 0, 0x21, 0x28]);
        common.extend(checksum(content).to_le_bytes());
        common.extend(size(packed.len()));
        common.extend(size(content.len()));
        common.extend([u8::try_from(name.len()).unwrap(), 0, 0, 0]);
        index.extend(b"PK\x01\x02\x3f\0");
        index.extend(&common);
        // Comment, part, attributes, and the place of the file.
        index.extend([0; 10]);
        index.extend(size(bytes.len()));
        index.extend(name.as_bytes());
        bytes.extend(b"PK\x03\x04");
        bytes.extend(&common);
        bytes.extend(name.as_bytes());
        bytes.extend(*packed);
    }
    let start = bytes.len();
    bytes.extend(&index);
    let count = u8::try_from(files.len()).unwrap();
    bytes.extend(b"PK\x05\x06\0\0\0\0");
    bytes.extend([count, 0, count, 0]);
    bytes.extend(size(index.len()));
    bytes.extend(size(start));
    bytes.extend([0, 0]);
    bytes
}

fn checksum(content: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(content);
    crc.sum()
}

/// The older encryption of ZIP, which nothing writes any more. `content` is not compressed and
/// only needed for the byte that tells wrong passwords.
pub fn zip_crypto(password: &str, content: &[u8], packed: &[u8]) -> Vec<u8> {
    fn update(crc: u32, byte: u8) -> u32 {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 * (crc & 1))
        })
    }
    let mut keys = [0x1234_5678_u32, 0x2345_6789, 0x3456_7890];
    let mut feed = |byte: u8| {
        keys[0] = update(keys[0], byte);
        keys[1] = keys[1].wrapping_add(keys[0] & 0xFF);
        keys[1] = keys[1].wrapping_mul(0x0808_8405).wrapping_add(1);
        keys[2] = update(keys[2], keys[1].to_le_bytes()[3]);
        let next = (keys[2] & 0xFFFF) | 3;
        // For the byte after this one.
        (next.wrapping_mul(next ^ 1) >> 8).to_le_bytes()[0]
    };
    let mut mask = 0;
    for byte in password.bytes() {
        mask = feed(byte);
    }
    let mut head = [7; 12];
    head[11] = checksum(content).to_le_bytes()[3];
    let encrypt = |byte: &u8| {
        let result = byte ^ mask;
        mask = feed(*byte);
        result
    };
    head.iter().chain(packed).map(encrypt).collect()
}

/// Encrypts data that is compressed already, by changing what the archive says about it.
fn zip_with_aes(password: &str, method: u16, content: &[u8], packed: &[u8]) -> Vec<u8> {
    let mut archive = ::zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = ::zip::write::SimpleFileOptions::default()
        .compression_method(::zip::CompressionMethod::Stored)
        .with_aes_encryption(::zip::AesMode::Aes256, password);
    archive.start_file("a.txt", options).unwrap();
    archive.write_all(packed).unwrap();
    let mut bytes = archive.finish().unwrap().into_inner();
    let size = u32::try_from(content.len()).unwrap().to_le_bytes();
    let mut at = 0;
    for (signature, place) in [(b"PK\x03\x04", 22), (b"PK\x01\x02", 24)] {
        let is_there = |part: &[u8]| part == signature;
        at += bytes[at..].windows(4).position(is_there).unwrap();
        bytes[at + place..at + place + 4].copy_from_slice(&size);
        // Before both sizes.
        let sum = checksum(content).to_le_bytes();
        bytes[at + place - 8..at + place - 4].copy_from_slice(&sum);
        // Number, length, version, `AE`, strength, method.
        let field = [0x01, 0x99, 7, 0];
        let field = at + bytes[at..].windows(4).position(|p| p == field).unwrap();
        bytes[field + 9..field + 11].copy_from_slice(&method.to_le_bytes());
    }
    bytes
}

/// In an encrypted file, the dictionary is only known after some of it was decrypted.
#[test]
fn an_encrypted_zip_cannot_ask_for_any_amount_of_memory_either() {
    const KEY: &str = "geheim";
    let place = Place::new();
    let content = "GoodFiles ".repeat(1000).into_bytes();
    let with_lzma = |dictionary| zip_with_lzma(&content, dictionary)[35..].to_vec();
    // The end of the file is the index of the archive around it.
    let packed = |dictionary: u32| {
        let whole = with_lzma(dictionary);
        let end = whole.windows(4).position(|part| part == b"PK\x01\x02");
        whole[..end.unwrap()].to_vec()
    };
    let cases = [
        (14, packed(16 << 20), packed(u32::MAX - 15)),
        (95, xz(&content), xz_with_4_gb(&content)),
    ];
    for (method, good, huge) in cases {
        for aes in [false, true] {
            let build = |packed: &[u8]| {
                if aes {
                    return zip_with_aes(KEY, method, &content, packed);
                }
                let packed = zip_crypto(KEY, &content, packed);
                zip_with(&[("a.txt", method, true, &content, &packed)])
            };
            let archive = place.write("good.zip", build(&good));
            let result = place.unpack_with(&archive, &[], Some(KEY)).unwrap();
            assert_eq!(result.failed, [], "{method} {aes}");
            assert_eq!(place.out()["a.txt"].as_deref(), Some(&*content));
            let result = place.unpack_with(&archive, &[], Some("falsch"));
            assert!(result.is_err(), "{method} {aes}");

            // The size decides how much of a dictionary is used.
            let mut bytes = build(&huge);
            for (signature, place) in [(&b"PK\x01\x02"[..], 24), (b"PK\x03\x04", 22)] {
                let at = bytes.windows(4).position(|part| part == signature);
                let at = at.unwrap() + place;
                bytes[at..at + 4].copy_from_slice(&0xF000_0000_u32.to_le_bytes());
            }
            let archive = place.write("large.zip", bytes);
            let result = place.unpack_with(&archive, &[], Some(KEY)).unwrap();
            let codes = codes(&result.failed);
            assert_eq!(codes, [("a.txt", ErrorCode::TooLarge)], "{method} {aes}");

            // Damage is still noticed, also behind the end of the compressed data.
            let mut bytes = build(&good);
            let at = bytes.windows(4).position(|part| part == b"PK\x01\x02");
            bytes[at.unwrap() - 12] ^= 1;
            let archive = place.write("damaged.zip", bytes);
            let result = place.unpack_with(&archive, &[], Some(KEY));
            assert!(result.is_err_and(|_| !aes) || !place.out().contains_key("a.txt"));
        }
    }
}

#[test]
fn zeros_after_a_gzip_file_are_ignored() {
    let place = Place::new();
    let mut encoder = GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(b"text").unwrap();
    let part = encoder.finish().unwrap();
    let zeros = vec![0; 100_000];
    let archive = place.write("a.txt.gz", [&part[..], &part, &zeros].concat());
    assert_eq!(place.unpack(&archive).unwrap().failed, []);
    assert_eq!(place.out()["a.txt"].as_deref(), Some(&b"texttext"[..]));
    // Anything else is damage.
    for bytes in [[&part[..], b"\0\0x"].concat(), Vec::new()] {
        let archive = place.write("a.txt.gz", bytes);
        let result = place.unpack(&archive);
        let code = result.map_or_else(|e| e.code, |result| result.failed[0].code);
        assert_eq!(code, ErrorCode::Corrupt);
    }
}

#[test]
fn a_tar_keeps_exact_and_early_dates() {
    let place = Place::new();
    let now = SystemTime::UNIX_EPOCH;
    let dates = [
        ("exact", now + Duration::new(1_700_000_000, 123_456_700)),
        ("whole", now + Duration::from_secs(1_700_000_001)),
        ("early", now - Duration::from_secs(86_400)),
        ("earlier", now - Duration::new(86_400, 500_000_000)),
        ("start", now),
    ];
    for (name, date) in dates {
        let file = place.write(&format!("in/{name}"), name);
        File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(date)
            .unwrap();
    }
    let archive = place.path("new.tar");
    pack_all(&place, &archive, TARS[0]);
    place.unpack(&archive).unwrap();
    for (name, date) in dates {
        let found = fs::metadata(place.path(&format!("out/in/{name}"))).unwrap();
        assert_eq!(found.modified().unwrap(), date, "{name}");
    }

    // Other programs store them in the header, as a negative number.
    let mut header = header(b"a", EntryType::Regular, 0);
    header.as_old_mut().mtime = [0xFF; 12];
    header.set_cksum();
    let mut bytes = header.as_bytes().to_vec();
    bytes.resize(2048, 0);
    let listing = list(&place.write("a.tar", bytes), None, &control()).unwrap();
    let expected = Some(now - Duration::from_secs(1));
    assert_eq!(listing.entries[0].modified, expected);
    let bytes = fields(&[("mtime", "1700000000.5x")]);
    let entries = [
        (&b"x"[..], EntryType::XHeader, &bytes[..]),
        (b"a", EntryType::Regular, b""),
    ];
    let archive = raw_tar(&place, "a.tar", &entries);
    let listing = list(&archive, None, &control()).unwrap();
    assert_eq!(listing.entries[0].modified, Some(now));
}

/// The strength does not show in any behaviour, so it is read from the files.
#[test]
fn the_encryption_is_as_strong_as_that_of_other_programs() {
    let place = Place::new();
    place.write("in/a", "content");
    let items = [place.path("in")];
    let key = secret(Some("geheim"));
    let packed = |format| {
        let archive = place.path(&format!("{format:?}.tmp"));
        pack(
            &items,
            &archive,
            format,
            Normal,
            key.as_ref(),
            &control(),
            None,
        )
        .unwrap();
        fs::read(archive).unwrap()
    };
    let find = |bytes: &[u8], part: &[u8]| -> Vec<usize> {
        let found = bytes.windows(part.len()).enumerate();
        found
            .filter(|(_, p)| *p == part)
            .map(|(at, _)| at)
            .collect()
    };
    // The field of WinZip: number, length, version, `AE`, strength. 3 is AES-256.
    let zip = packed(Format::Zip);
    let found = find(&zip, &[0x01, 0x99, 7, 0]);
    assert!(!found.is_empty());
    for at in found {
        assert_eq!(&zip[at + 6..at + 9], b"AE\x03");
    }
    // The method AES-256 with SHA-256, the length of its properties, and the number of rounds as a
    // power of two in the lower six bits. It is readable for the index.
    let sevenz = packed(Format::SevenZip);
    let found = find(&sevenz, &[0x06, 0xF1, 0x07, 0x01]);
    assert!(!found.is_empty());
    for at in found {
        assert_eq!(sevenz[at + 5] & 0x3F, 19);
    }
    // The same for the blocks of the files, which only show with the password.
    let archive = place.path("SevenZip.tmp");
    let archive = sevenz_rust2::Archive::open_with_password(archive, &"geheim".into()).unwrap();
    for block in &archive.blocks {
        let aes = block.coders.iter().find(|coder| {
            coder.encoder_method_id() == sevenz_rust2::EncoderMethod::ID_AES256_SHA256
        });
        assert_eq!(aes.unwrap().properties()[0] & 0x3F, 19);
    }
}

/// The user types it into a dialog and it must not appear anywhere else.
#[test]
fn passwords_are_not_in_errors() {
    const KEY: &str = "Geheim-4711";
    let place = Place::new();
    place.write("in/a.txt", "some text ".repeat(100));
    place.write("in/b.bin", noise(5000));
    let items = [place.path("in")];
    let key = secret(Some(KEY));
    for format in [Format::Zip, Format::SevenZip] {
        let archive = place.path(&format!("{format:?}.tmp"));
        pack(
            &items,
            &archive,
            format,
            Normal,
            key.as_ref(),
            &control(),
            None,
        )
        .unwrap();
        let bytes = fs::read(&archive).unwrap();
        let mut errors = 0;
        for at in (0..bytes.len()).step_by(bytes.len() / 8) {
            let mut bytes = bytes.clone();
            bytes[at] ^= 0x55;
            let damaged = place.write("damaged.tmp", bytes);
            let listed = list(&damaged, key.as_ref(), &control());
            let unpacked = place.unpack_with(&damaged, &[], Some(KEY));
            errors += usize::from(unpacked.as_ref().map_or(true, |u| !u.failed.is_empty()));
            let text = format!("{listed:?} {unpacked:?}");
            assert!(!text.contains(KEY), "{format:?} {at}");
        }
        assert!(errors > 4, "{format:?}: {errors}");
        assert!(!bytes.windows(KEY.len()).any(|part| part == KEY.as_bytes()));
    }
    assert!(!format!("{key:?}").contains(KEY));
}

#[test]
fn short_chinese_names_are_recognized() {
    let gbk = |name: &str| encoding_rs::GBK.encode(name).0.into_owned();
    for name in [
        "报告.docx",
        "简历.doc",
        "发票.pdf",
        "数据.xlsx",
        "数据.csv",
        "一.txt",
        "合同（1）.pdf",
        "照片/海边.jpg",
        "说明.txt",
        "新建文件夹/a.txt",
    ] {
        for language in [None, Some(&b"cn"[..])] {
            // These two bytes are also a letter in UTF-8, and only the language of the user helps.
            if name == "一.txt" && language.is_none() {
                continue;
            }
            let names = Names::guess_with([gbk(name)].iter(), language);
            assert_eq!(names.decode(&gbk(name)).as_deref(), Some(name));
        }
        let names = Names::guess_with([name].iter(), Some(b"cn"));
        assert_eq!(names.decode(name.as_bytes()).as_deref(), Some(name));
    }
    let others: [(&str, &'static encoding_rs::Encoding, &'static [u8]); 4] = [
        ("報告書.docx", encoding_rs::SHIFT_JIS, b"jp"),
        ("テスト.txt", encoding_rs::SHIFT_JIS, b"jp"),
        ("보고서.docx", encoding_rs::EUC_KR, b"kr"),
        ("報告.docx", encoding_rs::BIG5, b"tw"),
    ];
    for (name, encoding, language) in others {
        let raw = encoding.encode(name).0.into_owned();
        let names = Names::guess_with([&raw].into_iter(), Some(language));
        assert_eq!(names.decode(&raw).as_deref(), Some(name));
    }
    // Names of Western Europe do not look Chinese.
    for name in ["Übersicht.txt", "Müller & Söhne.pdf", "café.doc", "Año.txt"] {
        let raw = encoding_rs::WINDOWS_1252.encode(name).0.into_owned();
        let names = Names::guess_with([&raw].into_iter(), None);
        assert_eq!(names.decode_western(&raw), name);
    }
}

/// Archives made on a Mac do not say that their names are in UTF-8. Two bytes of an accented letter
/// are also a Chinese character.
#[test]
fn accented_names_in_utf8_do_not_become_chinese() {
    let cn = Some(&b"cn"[..]);
    let together = [
        "résumé.txt",
        "Müller.txt",
        "café/",
        "readme.txt",
        "Übung.txt",
    ];
    let names = Names::guess_with(together.iter(), cn);
    for name in together {
        assert_eq!(names.decode(name.as_bytes()).as_deref(), Some(name));
        let alone = Names::guess_with([name].iter(), cn);
        assert_eq!(alone.decode(name.as_bytes()).as_deref(), Some(name));
    }
    // Another name in the archive shows that it is Chinese after all.
    let gbk = |name: &str| encoding_rs::GBK.encode(name).0.into_owned();
    let chinese = ["a茅b.txt", "报告.txt"].map(gbk);
    let names = Names::guess_with(chinese.iter(), cn);
    assert_eq!(names.decode(&chinese[0]).as_deref(), Some("a茅b.txt"));
    // Letters around it are missing here.
    let alone = gbk("茅.txt");
    let names = Names::guess_with([&alone].into_iter(), cn);
    assert_eq!(names.decode(&alone).as_deref(), Some("茅.txt"));
}

#[test]
fn the_language_of_the_user_is_known_without_a_code_page() {
    assert_eq!(system::of_code_page(65001), None);
    assert_eq!(system::of_code_page(936), Some(&b"cn"[..]));
    for (number, language) in [
        (0x0804, Some(&b"cn"[..])),
        (0x1004, Some(b"cn")),
        (0x0404, Some(b"tw")),
        (0x0C04, Some(b"tw")),
        (0x0411, Some(b"jp")),
        (0x0412, Some(b"kr")),
        (0x0409, None),
    ] {
        assert_eq!(system::of_language(number), language);
    }
}

/// The same names at many places, which are told apart by their folder.
#[test]
fn many_deep_folders_do_not_mix() {
    let place = Place::new();
    let names: Vec<String> = (0..300)
        .map(|n| format!("{}/{}/same/same.txt", n % 10, n % 7))
        .collect();
    let files: Vec<_> = names.iter().map(|name| (&**name, &**name)).collect();
    // A ZIP archive cannot repeat a name.
    let entries: Vec<_> = files
        .iter()
        .map(|(name, content)| (name.as_bytes(), EntryType::Regular, *content))
        .collect();
    let result = place.unpack(&tarred(&place, &entries)).unwrap();
    assert_eq!((result.files, result.failed.len()), (300, 0));
    for (path, content) in place.out() {
        let Some(content) = content else { continue };
        let content = String::from_utf8(content).unwrap();
        let folder = content.trim_end_matches("same.txt");
        assert!(path.starts_with(folder), "{path} {content}");
    }
}

/// A name that says that it is UTF-8 is not guessed.
#[test]
fn marked_names_in_a_zip_are_taken_as_they_are() {
    let place = Place::new();
    let archive = zipped(&place, &[("é.txt", "1"), ("a.txt", "2")]);
    let raw = "é.txt".as_bytes();
    let names = Names::guess_with([raw].iter(), Some(b"cn"));
    assert_ne!(names.decode(raw).as_deref(), Some("é.txt"));
    let control = control();
    let open = || Input::open(&archive, &control, false);
    let mut listing = Listing::default();
    zip::read_with(&open, None, Some(b"cn"), &control, &mut listing).unwrap();
    assert_eq!(listing.entries[0].path, "é.txt");
}

/// Method, properties, and the size that is said to come out.
type Coder<'a> = (&'a [u8], &'a [u8], u64);

/// A 7z archive with one block and one file, whose decoders follow each other. The data makes no
/// sense.
fn sevenz_with(coders: &[Coder<'_>]) -> Vec<u8> {
    fn number(value: u64) -> Vec<u8> {
        if value < 0x80 {
            return vec![u8::try_from(value).unwrap()];
        }
        [&[0xFF][..], &value.to_le_bytes()].concat()
    }
    let data = [0; 100];
    // Index, streams, packed data: place, count, sizes.
    let mut index = vec![1, 4, 6, 0, 1, 9];
    index.extend(number(data.len() as u64));
    // One block, described here.
    index.extend([0, 7, 11, 1, 0]);
    index.extend(number(coders.len() as u64));
    for (method, properties, _) in coders {
        index.push(0x20 | u8::try_from(method.len()).unwrap());
        index.extend(*method);
        index.extend(number(properties.len() as u64));
        index.extend(*properties);
    }
    for next in 1..coders.len() {
        index.extend([u8::try_from(next).unwrap(), u8::try_from(next - 1).unwrap()]);
    }
    index.push(12);
    index.extend(coders.iter().flat_map(|(_, _, size)| number(*size)));
    // The block is one part, for one file with a name.
    index.extend([0, 8, 0, 0, 5, 1, 17, 5, 0, b'a', 0, 0, 0, 0, 0]);
    let mut start = Vec::new();
    start.extend((data.len() as u64).to_le_bytes());
    start.extend((index.len() as u64).to_le_bytes());
    start.extend(checksum(&index).to_le_bytes());
    let mut bytes = b"7z\xBC\xAF\x27\x1C\0\x04".to_vec();
    bytes.extend(checksum(&start).to_le_bytes());
    bytes.extend(start);
    bytes.extend(data);
    bytes.extend(index);
    bytes
}

/// The decoders of a block work at the same time, so their dictionaries count together.
#[test]
fn a_7z_cannot_ask_for_any_amount_of_memory_with_several_decoders() {
    const GB: u64 = 1 << 30;
    const LZMA2: &[u8] = &[0x21];
    const PPMD: &[u8] = &[3, 4, 1];
    const ZSTD: &[u8] = &[4, 0xF7, 0x11, 1];
    let place = Place::new();
    // The properties stand for 1 GB, 512 MB and 4 GB.
    let [large, half, huge] = [36_u8, 34, 40].map(|size| [size]);
    let lzma = [&[0x5D][..], &(1_u32 << 30).to_le_bytes()].concat();
    let ppmd = [&[6][..], &(1_u32 << 30).to_le_bytes()].concat();
    let cases: [(&[Coder<'_>], bool); 9] = [
        (&[(LZMA2, &large, GB)], true),
        (&[(LZMA2, &half, GB), (LZMA2, &half, GB)], true),
        // More than the size is not used.
        (&[(LZMA2, &huge, 1000), (LZMA2, &huge, 1000)], true),
        (&[(ZSTD, &[], GB)], true),
        (&[(LZMA2, &huge, 4 * GB)], false),
        (&[(LZMA2, &large, GB), (LZMA2, &large, GB)], false),
        (&[(LZMA2, &large[..], GB); 4], false),
        (&[(&[3, 1, 1], &lzma, GB), (PPMD, &ppmd, GB)], false),
        (&[(ZSTD, &[], GB), (LZMA2, &large, GB)], false),
    ];
    for (coders, fits) in cases {
        let archive = place.write("test.7z", sevenz_with(coders));
        let result = place.unpack(&archive).unwrap();
        // The data is refused, but only after the decoders were made.
        let code = if fits {
            ErrorCode::Corrupt
        } else {
            ErrorCode::TooLarge
        };
        assert_eq!(codes(&result.failed), [("a", code)], "{coders:?}");
    }
}

/// The library goes by the name in an additional field, and only returns one file for each name.
#[test]
fn files_with_the_same_name_in_an_additional_field_are_reported() {
    let named = |files: [(&str, &str); 2]| {
        let parts = files.map(|(raw, _)| (raw, 0, false, &b"text"[..], &b"text"[..]));
        let mut bytes = zip_with(&parts);
        let mut at = 0;
        let mut added = 0;
        for (raw, name) in files {
            at += bytes[at..]
                .windows(4)
                .position(|part| part == b"PK\x01\x02")
                .unwrap();
            // Number, length, version, checksum of the usual name, name.
            let mut field = vec![0x75, 0x70, u8::try_from(name.len() + 5).unwrap(), 0, 1];
            field.extend(checksum(raw.as_bytes()).to_le_bytes());
            field.extend(name.as_bytes());
            bytes[at + 30] = u8::try_from(field.len()).unwrap();
            added += field.len();
            at += 46 + raw.len();
            bytes.splice(at..at, field);
        }
        let end = bytes.len() - 10;
        bytes[end] += u8::try_from(added).unwrap();
        bytes
    };
    let place = Place::new();
    let archive = place.write("one.zip", named([("a1", "x.txt"), ("a2", "x.txt")]));
    let result = place.unpack(&archive).unwrap();
    assert_eq!(result.files, 1);
    assert_eq!(codes(&result.failed), [("a1", ErrorCode::AlreadyExists)]);
    let archive = place.write("two.zip", named([("aa", "x.txt"), ("aa", "y.txt")]));
    let result = place.unpack(&archive).unwrap();
    assert_eq!((result.files, result.failed.len()), (2, 0));
    assert_eq!(place.out().keys().collect::<Vec<_>>(), ["x.txt", "y.txt"]);
}
