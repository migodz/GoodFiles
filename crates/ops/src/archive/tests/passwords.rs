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
    sevenz_methods_with(encrypted.then_some(KEY), compressed)
}

fn sevenz_methods_with(key: Option<&str>, compressed: bool) -> Vec<EncoderConfiguration> {
    let mut methods = Vec::new();
    methods.extend(key.map(|key| {
        let mut aes = AesEncoderOptions::new(key.into());
        aes.num_cycles_power = 8;
        aes.into()
    }));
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

/// Each file in a block of its own, encrypted with its own password.
fn sevenz_of(place: &Place, files: &[(&str, Option<&str>, &[u8])], compressed: bool) -> PathBuf {
    let path = place.path("own.7z");
    let mut archive = ArchiveWriter::create(&path).unwrap();
    for (name, key, content) in files {
        archive.set_content_methods(sevenz_methods_with(*key, compressed));
        let entry = ArchiveEntry::new_file(name);
        archive.push_archive_entry(entry, Some(*content)).unwrap();
    }
    archive.set_content_methods(sevenz_methods(false, true));
    archive.finish().unwrap();
    path
}

/// Whoever adds files to an archive can choose another password for them. Neither password is
/// right for all of it, and nothing is damaged.
#[test]
fn a_password_has_to_be_right_for_every_chosen_file() {
    let place = Place::new();
    let texts = [3, 5, 4].map(|size| noise(size * 1000));
    let keys = ["eins", "zwei", "eins"];
    let names = ["a.txt", "b.txt", "c.txt"];
    let mut archives = Vec::new();
    for compressed in [true, false] {
        let files: Vec<_> = (0..3)
            .map(|n| (names[n], Some(keys[n]), &*texts[n]))
            .collect();
        let made = sevenz_of(&place, &files, compressed);
        let path = place.path(&format!("{compressed}.7z"));
        fs::rename(made, &path).unwrap();
        archives.push(path);
    }
    let path = place.path("aes.zip");
    let mut archive = ::zip::ZipWriter::new(File::create(&path).unwrap());
    for n in 0..3 {
        let options = ::zip::write::SimpleFileOptions::default()
            .with_aes_encryption(::zip::AesMode::Aes256, keys[n]);
        archive.start_file(names[n], options).unwrap();
        archive.write_all(&texts[n]).unwrap();
    }
    archive.finish().unwrap();
    archives.push(path);
    let packed: Vec<_> = (0..3)
        .map(|n| zip_crypto(keys[n], &texts[n], &texts[n]))
        .collect();
    let files: Vec<Parts<'_>> = (0..3)
        .map(|n| (names[n], 0, true, &*texts[n], &*packed[n]))
        .collect();
    archives.push(place.write("old.zip", zip_with(&files)));

    for archive in archives {
        let check = |entries: &[&str], key| {
            let entries: Vec<String> = entries.iter().map(|path| (*path).into()).collect();
            let result = unlock(&archive, &entries, secret(Some(key)).as_ref(), &control());
            result.map_err(|error| error.code)
        };
        let locked = Err(ErrorCode::PasswordRequired);
        for key in ["eins", "zwei"] {
            assert_eq!(check(&[], key), locked, "{archive:?} {key}");
            let error = place.unpack_with(&archive, &[], Some(key)).unwrap_err();
            assert_eq!(error.code, ErrorCode::PasswordRequired, "{archive:?} {key}");
        }
        assert_eq!(check(&["a.txt", "c.txt"], "eins"), Ok(()));
        assert_eq!(check(&["b.txt"], "zwei"), Ok(()));
        let result = place.unpack_with(&archive, &["b.txt"], Some("zwei"));
        let result = result.unwrap();
        assert_eq!((result.files, result.failed.len()), (1, 0), "{archive:?}");
    }
}

/// Also when the names are encrypted: they have the last password.
#[test]
fn the_password_of_the_names_says_nothing_about_the_files() {
    let place = Place::new();
    let path = place.path("test.7z");
    let mut archive = ArchiveWriter::create(&path).unwrap();
    archive.set_encrypt_header(true);
    for (name, key) in [("a.txt", "eins"), ("b.txt", "zwei")] {
        archive.set_content_methods(sevenz_methods_with(Some(key), true));
        let text = noise(3000);
        let entry = ArchiveEntry::new_file(name);
        archive.push_archive_entry(entry, Some(&*text)).unwrap();
    }
    archive.finish().unwrap();
    let key = secret(Some("zwei"));
    assert_eq!(
        list(&path, key.as_ref(), &control()).unwrap().entries.len(),
        2
    );
    let error = unlock(&path, &[], key.as_ref(), &control()).unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordRequired);
}

/// Damage in one block does not make the password wrong, unless it is at the very beginning.
#[test]
fn a_damaged_block_is_not_one_with_another_password() {
    let place = Place::new();
    // Damaged far behind the part that shows whether the password is right.
    let text: String = (0..300_000).map(|n| format!("{n} ")).collect();
    let small = noise(3000);
    let files = [
        ("a.txt", Some(KEY), &*small),
        ("b.txt", Some(KEY), text.as_bytes()),
        ("c.txt", Some(KEY), &*small),
    ];
    let archive = sevenz_of(&place, &files, true);
    let mut bytes = fs::read(&archive).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    fs::write(&archive, bytes).unwrap();
    let key = secret(Some(KEY));
    unlock(&archive, &[], key.as_ref(), &control()).unwrap();
    let result = place.unpack_with(&archive, &[], Some(KEY)).unwrap();
    assert_eq!(codes(&result.failed), [("b.txt", ErrorCode::Corrupt)]);
    assert_eq!(result.files, 2);
    let error = place.unpack_with(&archive, &[], Some("falsch"));
    assert_eq!(error.unwrap_err().code, ErrorCode::PasswordRequired);
}

/// The first bytes of an encrypted file tell whether the password is right, so damage there cannot
/// be told from another password. The others can still be chosen.
#[test]
fn files_can_be_chosen_when_the_start_of_another_one_is_damaged() {
    let place = Place::new();
    let archive = partly(&place, Format::Zip);
    let mut bytes = fs::read(&archive).unwrap();
    let name = bytes.windows(5).position(|part| part == b"b.txt");
    let head = name.unwrap() - 30;
    let extra = usize::from(u16::from_le_bytes([bytes[head + 28], bytes[head + 29]]));
    bytes[head + 35 + extra] ^= 1;
    let archive = place.write("salt.zip", bytes);
    let key = secret(Some(KEY));
    let error = unlock(&archive, &[], key.as_ref(), &control()).unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordRequired);
    let chosen = place.unpack_with(&archive, &["a.txt", "c.txt"], Some(KEY));
    assert_eq!(chosen.unwrap().files, 2);
}

/// Every file of the newer encryption has a key of its own, which takes a millisecond.
#[test]
fn many_files_are_checked_by_several_threads() {
    let place = Place::new();
    let path = place.path("many.zip");
    let mut archive = ::zip::ZipWriter::new(File::create(&path).unwrap());
    for number in 0..200 {
        let key = if number == 150 { "zwei" } else { "eins" };
        let options = ::zip::write::SimpleFileOptions::default()
            .with_aes_encryption(::zip::AesMode::Aes256, key);
        archive.start_file(format!("{number}"), options).unwrap();
        archive.write_all(b"text").unwrap();
    }
    archive.finish().unwrap();
    let key = secret(Some("eins"));
    let error = unlock(&path, &[], key.as_ref(), &control()).unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordRequired);
    let most: Vec<String> = (0..150).map(|number| number.to_string()).collect();
    unlock(&path, &most, key.as_ref(), &control()).unwrap();
    let cancelled = control();
    cancelled.cancel();
    let error = unlock(&path, &most, key.as_ref(), &cancelled).unwrap_err();
    assert_eq!(error.code, ErrorCode::Cancelled);
}

/// With one wrong password in 256, the decrypted data begins like a part that is not compressed,
/// and up to 64 KB of nonsense follow without an error.
#[test]
fn no_wrong_password_is_taken_for_the_right_one() {
    let place = Place::new();
    let content = noise(400_000);
    let archive = sevenz_of(&place, &[("a", Some(KEY), &content)], true);
    for n in 0..3000 {
        let key = secret(Some(&format!("wrong {n}")));
        let error = unlock(&archive, &[], key.as_ref(), &control()).unwrap_err();
        assert_eq!(error.code, ErrorCode::PasswordRequired, "wrong {n}");
    }
    unlock(&archive, &[], secret(Some(KEY)).as_ref(), &control()).unwrap();
}
