//! Archives that are damaged, made by unusual programs, or made to do harm.

use super::*;
use crate::archive::text::Names;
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
        tally.add(name, 10).unwrap();
    }
    assert_eq!(tally.add(1, 10).unwrap_err().code, ErrorCode::TooLarge);
    let mut tally = Tally::default();
    tally.add(1, 1).unwrap();
    assert_eq!(tally.add(1, 1).unwrap_err().code, ErrorCode::TooLarge);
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
        fn wants(&self, path: &str) -> bool {
            path.ends_with("test4.bin")
        }
        fn entry(&mut self, entry: &Entry, data: &mut Data<'_>) -> Result<()> {
            if self.wants(&entry.path) {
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

    // The same in XZ, where the property 40 stands for 4 GB.
    let mut xz = xz(content.as_bytes());
    let at = xz.windows(2).position(|part| part == [0x21, 1]).unwrap();
    xz[at + 2] = 40;
    let mut crc = Crc::new();
    let end = 12 + (usize::from(xz[12]) + 1) * 4 - 4;
    crc.update(&xz[12..end]);
    xz[end..end + 4].copy_from_slice(&crc.sum().to_le_bytes());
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
    let mut crc = Crc::new();
    crc.update(content);
    let size = |length: usize| u32::try_from(length).unwrap().to_le_bytes();
    let mut common = vec![63, 0, 0, 0];
    common.extend(method.to_le_bytes());
    common.extend([0, 0, 0x21, 0x28]);
    common.extend(crc.sum().to_le_bytes());
    common.extend(size(packed.len()));
    common.extend(size(content.len()));
    common.extend([5, 0, 0, 0]);
    let mut bytes = b"PK\x03\x04".to_vec();
    bytes.extend(&common);
    bytes.extend(b"a.txt");
    bytes.extend(packed);
    let index = bytes.len();
    bytes.extend(b"PK\x01\x02\x3f\0");
    bytes.extend(&common);
    // Comment, part, attributes, and the place of the file.
    bytes.extend([0; 14]);
    bytes.extend(b"a.txt");
    let length = bytes.len() - index;
    bytes.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    bytes.extend(size(length));
    bytes.extend(size(index));
    bytes.extend([0, 0]);
    bytes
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
    zip::read_with(&open, None, Some(b"cn"), &mut listing).unwrap();
    assert_eq!(listing.entries[0].path, "é.txt");
}
