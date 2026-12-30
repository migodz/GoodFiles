//! What a missing or wrong password does to an archive: nothing of it is unpacked.

use super::hostile::{Parts, zip_crypto, zip_with};
use super::*;
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod};

const KEY: &str = "geheim";

/// `a.txt` can be read by everybody; `b.txt` and `c.txt` are encrypted.
fn partly(place: &Place, format: Format) -> PathBuf {
    let texts = ["open", "first secret", "second secret"].map(|text| text.repeat(50));
    let path = place.path("partly.tmp");
    let files = ["a.txt", "b.txt", "c.txt"].into_iter().zip(&texts);
    if format == Format::Zip {
        let mut archive = ::zip::ZipWriter::new(File::create(&path).unwrap());
        for (name, text) in files {
            let mut options = ::zip::write::SimpleFileOptions::default();
            if name != "a.txt" {
                options = options.with_aes_encryption(::zip::AesMode::Aes256, KEY);
            }
            archive.start_file(name, options).unwrap();
            archive.write_all(text.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
    } else {
        let mut archive = ArchiveWriter::create(&path).unwrap();
        for (name, text) in files {
            archive.set_content_methods(sevenz_methods(name != "a.txt", true));
            let entry = ArchiveEntry::new_file(name);
            archive
                .push_archive_entry(entry, Some(text.as_bytes()))
                .unwrap();
        }
        archive.set_content_methods(sevenz_methods(false, true));
        archive.finish().unwrap();
    }
    path
}

fn sevenz_methods(encrypted: bool, compressed: bool) -> Vec<EncoderConfiguration> {
    let mut aes = AesEncoderOptions::new(KEY.into());
    aes.num_cycles_power = 8;
    let mut methods = Vec::new();
    methods.extend(encrypted.then(|| aes.into()));
    methods.push(if compressed {
        Lzma2Options::from_level(1).into()
    } else {
        EncoderConfiguration::new(EncoderMethod::COPY)
    });
    methods
}

#[test]
fn nothing_is_written_when_some_files_need_another_password() {
    let place = Place::new();
    for format in [Format::Zip, Format::SevenZip] {
        let archive = partly(&place, format);
        for key in [None, Some(""), Some("falsch")] {
            let control = control();
            let out = place.empty_out();
            let error = unpack(&archive, &out, &[], secret(key).as_ref(), &control);
            let error = error.unwrap_err();
            assert_eq!(
                error.code,
                ErrorCode::PasswordRequired,
                "{format:?} {key:?}"
            );
            assert_eq!(error.path, Some(shown(&archive)));
            assert!(!format!("{error:?}").contains("falsch"));
            // Not even the file that comes before them and is not encrypted.
            assert!(place.out().is_empty(), "{format:?} {key:?}");
            assert_eq!((control.bytes(), control.items()), (0, 0));
            // Which can be had without a password.
            let result = place.unpack_with(&archive, &["a.txt"], key).unwrap();
            assert_eq!((result.files, result.failed.len()), (1, 0));
        }
        let result = place.unpack_with(&archive, &[], Some(KEY)).unwrap();
        assert_eq!((result.files, result.failed.len()), (3, 0));
    }
}

/// One of 256 wrong passwords passes the first check of the older encryption.
#[test]
fn a_checksum_finds_the_wrong_password_that_passed_the_first_check() {
    let place = Place::new();
    let open = b"open".repeat(100);
    let text = noise(3000);
    let packed = zip_crypto(KEY, &text, &text);
    let archive = zip_with(&[
        ("a.txt", 0, false, &open, &open),
        ("b.bin", 0, true, &text, &packed),
    ]);
    let archive = place.write("test.zip", archive);
    assert_eq!(
        place.unpack_with(&archive, &[], Some(KEY)).unwrap().files,
        2
    );
    for number in 0..600 {
        let result = place.unpack_with(&archive, &[], Some(&number.to_string()));
        assert_eq!(result.unwrap_err().code, ErrorCode::PasswordRequired);
        assert!(place.out().is_empty(), "{number}");
    }
}

/// Otherwise the user would type the right password again and again.
#[test]
fn damage_is_not_a_wrong_password_when_other_files_can_be_read() {
    let place = Place::new();
    // The smallest file is the damaged one.
    let texts: Vec<Vec<u8>> = (1..6).map(|size| noise(size * 1000)).collect();
    let packed: Vec<_> = texts
        .iter()
        .map(|text| zip_crypto(KEY, text, text))
        .collect();
    let names = ["a", "b", "c", "d", "e"];
    let files: Vec<Parts<'_>> = names
        .iter()
        .zip(texts.iter().zip(&packed))
        .map(|(name, (text, packed))| (*name, 0, true, &**text, &**packed))
        .collect();
    let mut bytes = zip_with(&files);
    bytes[500] ^= 1;
    let archive = place.write("test.zip", bytes);
    let result = place.unpack_with(&archive, &[], Some(KEY)).unwrap();
    assert_eq!(codes(&result.failed), [("a", ErrorCode::Corrupt)]);
    assert_eq!(result.files, 4);

    let path = place.path("test.7z");
    let mut archive = ArchiveWriter::create(&path).unwrap();
    archive.set_content_methods(sevenz_methods(true, false));
    let entries = names.map(ArchiveEntry::new_file).to_vec();
    let sources = texts
        .iter()
        .map(|text| sevenz_rust2::SourceReader::new(&**text));
    archive
        .push_archive_entries(entries, sources.collect())
        .unwrap();
    archive.finish().unwrap();
    let mut bytes = fs::read(&path).unwrap();
    bytes[500] ^= 1;
    fs::write(&path, bytes).unwrap();
    let result = place.unpack_with(&path, &[], Some(KEY)).unwrap();
    assert_eq!(codes(&result.failed), [("a", ErrorCode::Corrupt)]);
    assert_eq!(result.files, 4);
    let error = place.unpack_with(&path, &[], Some("falsch")).unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordRequired);
}

#[test]
fn a_password_can_be_checked_before_anything_else() {
    let place = Place::new();
    let check = |archive: &Path, entries: &[&str], key| {
        let entries: Vec<String> = entries.iter().map(|path| (*path).into()).collect();
        let result = unlock(archive, &entries, secret(key).as_ref(), &control());
        result.map_err(|error| (error.code, error.path))
    };
    for format in [Format::Zip, Format::SevenZip] {
        let archive = partly(&place, format);
        let locked = Err((ErrorCode::PasswordRequired, Some(shown(&archive))));
        for key in [None, Some(""), Some("falsch")] {
            for entries in [&[][..], &["b.txt"], &["a.txt", "c.txt"]] {
                assert_eq!(check(&archive, entries, key), locked, "{format:?} {key:?}");
            }
            assert_eq!(check(&archive, &["a.txt"], key), Ok(()));
        }
        assert_eq!(check(&archive, &[], Some(KEY)), Ok(()));
    }
    // Formats without encryption.
    let archive = tarred(&place, &[(b"a.txt", ::tar::EntryType::Regular, "a")]);
    assert_eq!(check(&archive, &[], Some("falsch")), Ok(()));
}
