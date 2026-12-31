use super::Folder;
use crate::{
    ARCHITECTURE, Failure, Installation, Manifest, PROGRAM, PackageError, PackedFile, Progress,
    PublicKey, Release, Sha256, Source, State, WINDOW,
};
use lzma_rust2::{XzOptions, XzWriter};
use sha2::Digest;
use std::cell::Cell;
use std::fs;
use std::io::{self, Read, Write};
use std::ops::ControlFlow;
use std::path::Path;

const KEY: [u8; 32] = [7; 32];

/// More than what is read along between two files.
const LARGE: usize = 100 << 10;

/// Does not get smaller when it is compressed.
fn noise(seed: u8, length: usize) -> Vec<u8> {
    let blocks =
        (0_u32..).map(|block| sha2::Sha256::digest([&[seed][..], &block.to_le_bytes()].concat()));
    blocks.flatten().take(length).collect()
}

fn pack(content: &[u8]) -> Vec<u8> {
    let mut writer = XzWriter::new(Vec::new(), XzOptions::with_preset(1)).unwrap();
    writer.write_all(content).unwrap();
    writer.finish().unwrap()
}

/// A package in memory. Remembers what was read.
struct Package {
    manifest: Manifest,
    content: Vec<u8>,
    reads: Vec<(u64, u64)>,
}

impl Package {
    fn new(version: &str, files: &[(&str, &[u8])]) -> Self {
        let mut package = Self {
            manifest: Manifest {
                version: version.parse().unwrap(),
                architecture: ARCHITECTURE.to_owned(),
                notes: None,
                files: Vec::new(),
            },
            content: Vec::new(),
            reads: Vec::new(),
        };
        for (path, content) in files {
            let packed = pack(content);
            package.manifest.files.push(PackedFile {
                path: (*path).to_owned(),
                size: content.len() as u64,
                sha256: Sha256(sha2::Sha256::digest(content).into()),
                offset: package.content.len() as u64,
                packed: packed.len() as u64,
            });
            package.content.extend(packed);
        }
        package
    }

    fn release(&self) -> Release {
        let manifest = serde_json::to_string(&self.manifest).unwrap();
        let envelope = Release::sign(&manifest, &KEY).unwrap();
        Release::open(&envelope, &[PublicKey::of(&KEY)]).unwrap()
    }

    /// Prepares the version and returns its name.
    fn prepare(&mut self, folder: &Folder) -> Result<String, PackageError> {
        let release = self.release();
        folder
            .0
            .prepare(&release, self, &mut |_| ControlFlow::Continue(()))
    }

    /// Makes the first file one with this content, compressed by the caller.
    fn replace(&mut self, content: &[u8], packed: Vec<u8>) {
        let file = &mut self.manifest.files[0];
        let old = file.packed;
        file.size = content.len() as u64;
        file.sha256 = Sha256(sha2::Sha256::digest(content).into());
        file.packed = packed.len() as u64;
        for file in &mut self.manifest.files[1..] {
            file.offset = file.offset - old + packed.len() as u64;
        }
        self.content.splice(..old as usize, packed);
    }

    fn place(&self, file: usize) -> (u64, u64) {
        (
            self.manifest.files[file].offset,
            self.manifest.files[file].packed,
        )
    }
}

impl Source for Package {
    fn read(&mut self, offset: u64, length: u64) -> io::Result<Box<dyn Read + '_>> {
        self.reads.push((offset, length));
        let range = offset as usize..(offset + length) as usize;
        Ok(Box::new(&self.content[range]))
    }
}

/// Everything in the folder of a version, except its release.
fn content(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.strip_prefix(folder).unwrap().to_str().unwrap();
            found.push((name.replace('\\', "/"), fs::read(&path).unwrap()));
        }
    }
    found.retain(|(name, _)| name != "release.json");
    found.sort();
    found
}

fn expected(files: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = files
        .iter()
        .map(|(path, content)| ((*path).to_owned(), content.to_vec()))
        .collect();
    files.sort();
    files
}

#[test]
fn a_version_is_prepared_from_the_package() {
    let folder = Folder::new("prepare", &[]);
    let (program, page) = (noise(1, LARGE), b"page ".repeat(LARGE));
    let files = [
        (PROGRAM, &program[..]),
        ("ui/assets/index.html", &page),
        ("empty", b""),
    ];
    let mut package = Package::new("1.0.0-preview.2", &files);
    let release = package.release();
    let mut reports = Vec::new();
    let name = folder
        .0
        .prepare(&release, &mut package, &mut |progress| {
            reports.push(progress);
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(name, "1.0.0-preview.2");
    assert_eq!(folder.versions(), [&*name]);
    assert!(folder.0.has(&name));
    assert_eq!(content(&folder.0.version(&name)), expected(&files));
    let envelope = fs::read(folder.0.version(&name).join("release.json")).unwrap();
    assert_eq!(envelope, release.envelope());

    let total = package.content.len() as u64;
    assert_eq!(package.reads, [(0, total)], "one request for all of it");
    assert!(reports.iter().all(|progress| progress.total == total));
    assert!(reports.is_sorted_by_key(|progress| progress.done));
    assert_eq!(reports.last(), Some(&Progress { total, done: total }));
}

#[test]
fn an_update_reads_only_what_has_changed() {
    let folder = Folder::new("update", &[]);
    let noises: Vec<_> = (0..6).map(|seed| noise(seed, LARGE)).collect();
    let old = [
        (PROGRAM, &noises[0][..]),
        ("b", &noises[1]),
        ("c", &noises[2]),
        ("e", b"small"),
    ];
    Package::new("1.0.0", &old).prepare(&folder).unwrap();
    let new = [
        (PROGRAM, &noises[3][..]),
        ("a/moved", &noises[1]),
        ("c", &noises[4]),
        ("d", b"small"),
        ("e", &noises[5]),
    ];
    let mut package = Package::new("1.1.0", &new);
    assert_eq!(package.prepare(&folder).unwrap(), "1.1.0");
    assert_eq!(content(&folder.0.version("1.1.0")), expected(&new));
    // The unchanged file between the last two is too small for a request of its own.
    let (start, _) = package.place(2);
    let end = package.content.len() as u64;
    assert_eq!(package.reads, [package.place(0), (start, end - start)]);
}

#[test]
fn damaged_files_of_the_current_version_are_read_from_the_package() {
    let folder = Folder::new("damaged-copy", &[]);
    let (program, page) = (noise(1, LARGE), noise(2, LARGE));
    let files = [
        (PROGRAM, &program[..]),
        ("a", &page),
        ("b", b"b"),
        ("c", b"c"),
    ];
    Package::new("1.0.0", &files).prepare(&folder).unwrap();
    let old = folder.0.version("1.0.0");
    let mut changed = page.clone();
    changed[LARGE - 1] ^= 1;
    fs::write(old.join("a"), changed).unwrap();
    fs::write(old.join("b"), "longer").unwrap();
    fs::remove_file(old.join("c")).unwrap();
    let mut package = Package::new("1.1.0", &files);
    package.prepare(&folder).unwrap();
    assert_eq!(content(&folder.0.version("1.1.0")), expected(&files));
    let (start, _) = package.place(1);
    let end = package.content.len() as u64;
    assert_eq!(package.reads, [(start, end - start)]);
}

#[test]
fn an_installed_version_is_repaired_beside_itself() {
    let folder = Folder::new("repair", &[]);
    let (program, page) = (noise(1, LARGE), noise(2, LARGE));
    let files = [(PROGRAM, &program[..]), ("page", &page)];
    let mut package = Package::new("1.0.0", &files);
    package.prepare(&folder).unwrap();

    package.reads.clear();
    assert_eq!(package.prepare(&folder).unwrap(), "1.0.0");
    assert_eq!(package.reads, [], "complete");

    fs::write(folder.0.version("1.0.0").join("page"), "damaged").unwrap();
    assert_eq!(package.prepare(&folder).unwrap(), "1.0.0+2");
    assert_eq!(package.reads, [package.place(1)]);
    assert_eq!(content(&folder.0.version("1.0.0+2")), expected(&files));
    assert_eq!(folder.versions(), ["1.0.0", "1.0.0+2"]);
    assert_eq!(folder.0.state().unwrap().current, "1.0.0+2");
    assert_eq!(package.prepare(&folder).unwrap(), "1.0.0+2");

    fs::remove_file(folder.0.program("1.0.0+2")).unwrap();
    assert_eq!(package.prepare(&folder).unwrap(), "1.0.0+3");
    fs::write(folder.0.version("1.0.0+3").join("release.json"), "{}").unwrap();
    assert_eq!(package.prepare(&folder).unwrap(), "1.0.0+4");
}

#[test]
fn repairs_are_newer_than_what_they_replace() {
    let folder = Folder::new("order", &["1.0.0", "1.0.0+2", "1.0.0+10"]);
    assert_eq!(folder.0.state().unwrap().current, "1.0.0+10");
}

/// Prepares a version from a package that was changed, and expects that nothing stays behind.
fn refused(test: &str, change: impl FnOnce(&mut Package)) -> PackageError {
    let folder = Folder::new(test, &[]);
    let page = b"page ".repeat(LARGE);
    let mut package = Package::new("1.0.0", &[("page", &page), (PROGRAM, b"program")]);
    change(&mut package);
    let error = package.prepare(&folder).unwrap_err();
    assert_eq!(folder.versions(), [""; 0]);
    error
}

#[test]
fn damaged_content_is_refused() {
    let is_page = |error| matches!(error, PackageError::Damaged(path) if path == "page");
    // The content has one byte more or less than the manifest says.
    for (test, size) in [("too-long", -1), ("too-short", 1)] {
        let error = refused(test, |package| {
            let file = &mut package.manifest.files[0];
            file.size = file.size.saturating_add_signed(size);
        });
        assert!(is_page(error), "{test}");
    }
    assert!(is_page(refused("hash", |package| {
        package.manifest.files[0].sha256.0[0] ^= 1;
    })));
    assert!(is_page(refused("rest", |package| {
        // Something follows the compressed file that the manifest counts as part of it.
        let packed = [pack(b"page"), b"rest".to_vec()].concat();
        package.replace(b"page", packed);
    })));
}

#[test]
fn compressed_files_cannot_ask_for_any_amount_of_memory() {
    let packed = |window| {
        let mut options = XzOptions::with_preset(1);
        options.lzma_options.dict_size = window;
        let mut writer = XzWriter::new(Vec::new(), options).unwrap();
        writer.write_all(b"page").unwrap();
        writer.finish().unwrap()
    };
    let folder = Folder::new("window", &[]);
    let files = [("page", &b""[..]), (PROGRAM, b"program")];
    let mut package = Package::new("1.0.0", &files);
    package.replace(b"page", packed(WINDOW + 1));
    let error = package.prepare(&folder).unwrap_err();
    assert!(matches!(error, PackageError::Damaged(_)));
    let mut package = Package::new("1.0.0", &files);
    package.replace(b"page", packed(WINDOW));
    package.prepare(&folder).unwrap();
}

#[test]
fn any_changed_byte_is_noticed_or_does_not_matter() {
    let folder = Folder::new("bytes", &[]);
    let files = [(PROGRAM, &b"program program program"[..])];
    let good = Package::new("1.0.0", &files);
    for index in 0..good.content.len() {
        let mut package = Package::new("1.0.0", &files);
        package.content[index] ^= 1 << (index % 8);
        match package.prepare(&folder) {
            Ok(name) => {
                assert_eq!(content(&folder.0.version(&name)), expected(&files));
                fs::remove_dir_all(folder.0.version(&name)).unwrap();
            }
            Err(error) => assert!(matches!(error, PackageError::Damaged(_)), "{error}"),
        }
        assert_eq!(folder.versions(), [""; 0]);
    }
}

/// Delivers this many bytes, then the error or nothing more.
struct Broken<'a>(&'a Package, u64, Option<io::ErrorKind>);

impl Source for Broken<'_> {
    fn read(&mut self, offset: u64, _: u64) -> io::Result<Box<dyn Read + '_>> {
        struct Fails(Option<io::ErrorKind>);
        impl Read for Fails {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                self.0.map_or(Ok(0), |kind| Err(kind.into()))
            }
        }
        let content = &self.0.content[offset as usize..];
        Ok(Box::new(content.take(self.1).chain(Fails(self.2))))
    }
}

#[test]
fn a_failing_source_is_not_a_damaged_package() {
    let folder = Folder::new("source", &["0.9.0"]);
    let package = Package::new("1.0.0", &[(PROGRAM, &noise(1, 3 * LARGE)), ("b", b"b")]);
    let release = package.release();
    let last = package.content.len() as u64 - 1;
    for bytes in [0, 1, LARGE as u64, last] {
        for failure in [None, Some(io::ErrorKind::ConnectionReset)] {
            let mut source = Broken(&package, bytes, failure);
            let error = folder
                .0
                .prepare(&release, &mut source, &mut |_| ControlFlow::Continue(()))
                .unwrap_err();
            let expected = failure.unwrap_or(io::ErrorKind::UnexpectedEof);
            assert!(matches!(error, PackageError::Source(error) if error.kind() == expected));
            assert_eq!(folder.versions(), ["0.9.0"]);
        }
    }
}

#[test]
fn preparing_can_be_cancelled_at_any_time() {
    let folder = Folder::new("cancel", &[]);
    let (program, page) = (noise(1, 3 * LARGE), noise(2, LARGE));
    let old = [(PROGRAM, &program[..])];
    Package::new("1.0.0", &old).prepare(&folder).unwrap();
    let mut package = Package::new("1.1.0", &[(PROGRAM, &program), ("page", &page)]);
    let release = package.release();
    // First while copying and reading, then while the complete version is compared.
    for before in [&["1.0.0"][..], &["1.0.0", "1.1.0"]] {
        for steps in 1.. {
            assert_eq!(folder.versions(), before);
            let mut left = steps;
            let result = folder.0.prepare(&release, &mut package, &mut |_| {
                left -= 1;
                assert!(left >= 0, "called again after it was cancelled");
                if left == 0 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            });
            match result {
                Err(error) => assert!(matches!(error, PackageError::Cancelled)),
                Ok(_) => {
                    assert!(steps > 4);
                    break;
                }
            }
        }
    }
    assert_eq!(folder.versions(), ["1.0.0", "1.1.0"]);
}

/// Puts a folder where a file has to go as soon as the package is read.
struct Blocks<'a>(&'a mut Package, &'a Installation);

impl Source for Blocks<'_> {
    fn read(&mut self, offset: u64, length: u64) -> io::Result<Box<dyn Read + '_>> {
        fs::create_dir(self.1.version("~1.0.0").join("page"))?;
        self.0.read(offset, length)
    }
}

#[test]
fn nothing_stays_behind_when_the_disk_fails() {
    let folder = Folder::new("write", &[]);
    let mut package = Package::new("1.0.0", &[(PROGRAM, b"program"), ("page", b"page")]);
    let release = package.release();
    let mut source = Blocks(&mut package, &folder.0);
    let error = folder
        .0
        .prepare(&release, &mut source, &mut |_| ControlFlow::Continue(()))
        .unwrap_err();
    assert!(matches!(error, PackageError::Write(_)), "{error}");
    assert_eq!(folder.versions(), [""; 0]);
    package.prepare(&folder).unwrap();
}

/// Runs the action while the package is being read.
struct Meanwhile<'a, F>(&'a mut Package, F);

impl<F: FnMut()> Source for Meanwhile<'_, F> {
    fn read(&mut self, offset: u64, length: u64) -> io::Result<Box<dyn Read + '_>> {
        self.1();
        self.0.read(offset, length)
    }
}

#[test]
fn the_application_starts_and_tidies_while_a_version_is_prepared() {
    let folder = Folder::new("meanwhile", &["0.9.0", "1.0.0"]);
    let change = |edit: fn(&mut State)| folder.0.change(edit).unwrap();
    change(|state| {
        state.failed = Some(Failure {
            version: "0.9.0".into(),
            reason: String::new(),
        });
    });
    let mut package = Package::new("1.1.0", &[(PROGRAM, b"program")]);
    let release = package.release();
    let mut source = Meanwhile(&mut package, || {
        change(State::confirm);
        folder.0.tidy().unwrap();
        assert_eq!(folder.versions(), ["0.9.0", "1.0.0", "~1.1.0"]);
        assert_eq!(folder.0.state().unwrap().current, "1.0.0");
    });
    folder
        .0
        .prepare(&release, &mut source, &mut |_| ControlFlow::Continue(()))
        .unwrap();
    folder.0.tidy().unwrap();
    assert_eq!(folder.versions(), ["1.0.0"]);
}

#[test]
fn one_version_is_prepared_at_a_time() {
    let folder = Folder::new("twice", &[]);
    let files = [(PROGRAM, &noise(1, LARGE)[..])];
    let mut first = Package::new("1.0.0", &files);
    let release = first.release();
    let (waits, waiting) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let mut second = None;
        let mut source = Meanwhile(&mut first, || {
            // It has to report that it waits, so it can be cancelled.
            let (waits, folder, release) = (waits.clone(), &folder, &release);
            second = Some(scope.spawn(move || {
                let mut package = Package::new("1.0.0", &files);
                let name = folder.0.prepare(release, &mut package, &mut |_| {
                    let _ = waits.send(());
                    ControlFlow::Continue(())
                });
                (name.unwrap(), package.reads)
            }));
            waiting.recv().unwrap();
        });
        let name = folder
            .0
            .prepare(&release, &mut source, &mut |_| ControlFlow::Continue(()))
            .unwrap();
        assert_eq!(second.unwrap().join().unwrap(), (name, vec![]));
    });
}

#[test]
fn what_was_interrupted_is_replaced() {
    let folder = Folder::new("interrupted", &["~1.0.0"]);
    fs::write(folder.0.version("~1.0.0").join("old"), "old").unwrap();
    let files = [(PROGRAM, &b"new"[..])];
    Package::new("1.0.0", &files).prepare(&folder).unwrap();
    assert_eq!(folder.versions(), ["1.0.0"]);
    assert_eq!(content(&folder.0.version("1.0.0")), expected(&files));
}

/// The first file was not complete when the computer lost power. Nothing else can be there then,
/// so with other files the folder may be somebody else's.
#[test]
fn an_incomplete_release_is_replaced_when_it_is_alone() {
    let files = [(PROGRAM, &b"new"[..])];
    let whole = super::envelope("1.0.0");
    let foreign = br#"{"tag_name": "1.0.0"}"#;
    for (content, is_ours) in [
        (&[][..], true),
        (&[0; 100], true),
        (&whole[..whole.len() / 2], true),
        (foreign, false),
    ] {
        for is_alone in [true, false] {
            let folder = Folder::new("incomplete", &[]);
            let unfinished = folder.0.version("~1.0.0");
            fs::create_dir(&unfinished).unwrap();
            fs::write(unfinished.join("release.json"), content).unwrap();
            if !is_alone {
                fs::write(unfinished.join("mine.txt"), "mine").unwrap();
            }
            Package::new("1.0.0", &files).prepare(&folder).unwrap();
            let expected: &[_] = match is_ours && is_alone {
                true => &["1.0.0"],
                false => &["1.0.0+2", "~1.0.0"],
            };
            assert_eq!(folder.versions(), expected, "{content:?} {is_alone}");
        }
    }
}

#[test]
fn an_unfinished_version_of_others_stays() {
    let folder = Folder::new("unfinished", &[]);
    let mine = folder.0.version("~1.0.0").join("mine.txt");
    fs::create_dir_all(mine.parent().unwrap()).unwrap();
    fs::write(&mine, "mine").unwrap();
    let files = [(PROGRAM, &b"new"[..])];
    let name = Package::new("1.0.0", &files).prepare(&folder).unwrap();
    assert_eq!(content(&folder.0.version(&name)), expected(&files));
    assert_eq!(fs::read(mine).unwrap(), b"mine");
}

/// The computer may lose power at any moment, and the next installation removes what is left.
#[test]
fn an_unfinished_version_says_whose_it_is() {
    let folder = Folder::new("marked", &[]);
    let mut package = Package::new("1.0.0", &[(PROGRAM, b"program")]);
    let release = package.release();
    let mut source = Meanwhile(&mut package, || {
        let marked = fs::read(folder.0.version("~1.0.0").join("release.json"));
        assert!(marked.unwrap() == release.envelope());
    });
    folder
        .0
        .prepare(&release, &mut source, &mut |_| ControlFlow::Continue(()))
        .unwrap();
}

#[test]
fn nothing_goes_back_to_an_older_version() {
    let folder = Folder::new("older", &["1.0.0", "1.1.0+2", "1.2.0"]);
    let prepare = |version| Package::new(version, &[(PROGRAM, b"program")]).prepare(&folder);
    let refused = |version, installed: &str| {
        let error = prepare(version).unwrap_err();
        assert!(matches!(error, PackageError::Older(found) if found.to_string() == installed));
    };
    folder.0.set(&State::new("1.1.0+2".into())).unwrap();
    refused("1.0.0", "1.1.0");
    refused("1.1.0-preview.1", "1.1.0");
    assert_eq!(prepare("1.1.0").unwrap(), "1.1.0");

    // One that waits for the next start counts as soon as it is complete.
    let mut state = State {
        next: Some("1.3.0".into()),
        ..State::new("1.1.0".into())
    };
    folder.0.set(&state).unwrap();
    assert_eq!(prepare("1.1.1").unwrap(), "1.1.1");
    state.next = Some("1.2.0".into());
    folder.0.set(&state).unwrap();
    refused("1.1.1", "1.2.0");
    assert_eq!(folder.versions().len(), 5);
}

#[test]
fn a_repair_that_failed_is_the_version_that_failed() {
    let mut state = State::new("1.0.0".into());
    let version = |text: &str| text.parse().unwrap();
    assert!(!state.has_failed(&version("1.1.0")));
    state.failed = Some(Failure {
        version: "1.1.0+2".into(),
        reason: String::new(),
    });
    assert!(state.has_failed(&version("1.1.0")));
    assert!(!state.has_failed(&version("1.1.1")));
}

#[test]
fn files_that_are_compressed_well_are_reported_as_they_are_written() {
    let folder = Folder::new("zeros", &[]);
    let zeros = vec![0; 64 * LARGE];
    let mut package = Package::new("1.0.0", &[(PROGRAM, &zeros)]);
    let release = package.release();
    let mut reports = 0;
    let mut prepare = |most| {
        reports = 0;
        folder.0.prepare(&release, &mut package, &mut |_| {
            reports += 1;
            if reports == most {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
    };
    let error = prepare(50).unwrap_err();
    assert!(matches!(error, PackageError::Cancelled));
    prepare(0).unwrap();
    assert!(reports >= zeros.len() / (64 << 10));
}

/// Has more than it was asked for, and delivers it slowly. Counts what is taken from it.
struct Slow<'a>(&'a Package, &'a Cell<usize>);

impl Source for Slow<'_> {
    fn read(&mut self, offset: u64, _: u64) -> io::Result<Box<dyn Read + '_>> {
        struct Slowly<'a>(io::Cursor<Vec<u8>>, &'a Cell<usize>);
        impl Read for Slowly<'_> {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let most = buffer.len().min(1000);
                let read = self.0.read(&mut buffer[..most])?;
                self.1.set(self.1.get() + read);
                Ok(read)
            }
        }
        let content = [&self.0.content[offset as usize..], &[1; 1000]].concat();
        Ok(Box::new(Slowly(io::Cursor::new(content), self.1)))
    }
}

#[test]
fn every_read_is_reported_and_none_goes_too_far() {
    let folder = Folder::new("slow", &[]);
    let program = noise(1, LARGE);
    let package = Package::new("1.0.0", &[(PROGRAM, &program)]);
    let (taken, mut reports) = (Cell::new(0), 0);
    folder
        .0
        .prepare(&package.release(), &mut Slow(&package, &taken), &mut |_| {
            reports += 1;
            ControlFlow::Continue(())
        })
        .unwrap();
    assert_eq!(taken.get(), package.content.len());
    assert!(reports >= package.content.len() / 1000);
}

#[test]
fn nothing_is_downloaded_when_the_disk_fails_while_copying() {
    let folder = Folder::new("write-copy", &[]);
    let files = [(PROGRAM, &b"program"[..]), ("page", b"page")];
    Package::new("1.0.0", &files).prepare(&folder).unwrap();
    let mut package = Package::new("1.1.0", &files);
    let release = package.release();
    // After the first file, a folder is where the second one has to go.
    let blocked = folder.0.version("~1.1.0").join("page");
    let error = folder
        .0
        .prepare(&release, &mut package, &mut |_| {
            let _ = fs::create_dir(&blocked);
            ControlFlow::Continue(())
        })
        .unwrap_err();
    assert!(matches!(error, PackageError::Write(_)), "{error}");
    assert_eq!(package.reads, []);
    assert_eq!(folder.versions(), ["1.0.0"]);
}

/// What a virus scanner does with new files.
#[cfg(windows)]
#[test]
fn files_that_others_have_open_are_waited_for() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Duration;

    let hold = |path: std::path::PathBuf, share| {
        let file = fs::OpenOptions::new()
            .read(true)
            .share_mode(share)
            .open(path)
            .unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            drop(file);
        })
    };
    let mut package = Package::new("1.0.0", &[(PROGRAM, b"program"), ("page", b"page")]);
    // What an interrupted download left. Others can let it be read only, or removed as well.
    for share in [1, 7] {
        let folder = Folder::new("held-old", &["~1.0.0"]);
        let left = hold(folder.0.program("~1.0.0"), share);
        package.prepare(&folder).unwrap();
        left.join().unwrap();
    }

    // The finished folder.
    let folder = Folder::new("held-new", &[]);
    let release = package.release();
    let mut held = None;
    let program = folder.0.program("~1.0.0");
    let page = folder.0.version("~1.0.0").join("page");
    folder
        .0
        .prepare(&release, &mut package, &mut |_| {
            if held.is_none() && page.exists() {
                held = Some(hold(program.clone(), 7));
            }
            ControlFlow::Continue(())
        })
        .unwrap();
    held.unwrap().join().unwrap();
    assert_eq!(folder.versions(), ["1.0.0"]);
}
