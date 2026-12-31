use super::super::catalog::{Program, ProgramFile};
use super::*;
use crate::http::TIMED_OUT;
use std::io::Cursor;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::{OnceLock, Weak};
use zip::write::{SimpleFileOptions, ZipWriter};

const FIRST: &str = "https://first.example/";
const SECOND: &str = "https://second.example/";

/// A mirror pair that serves small files and can misbehave.
#[derive(Default)]
struct Mirrors {
    files: Vec<(&'static str, Vec<u8>)>,
    /// Host and range of every request.
    asked: Mutex<Vec<(String, Option<String>)>>,
    /// How long each request waits for a server that says nothing.
    quiet: Mutex<Vec<Option<Duration>>>,
    first: Mutex<Option<Fault>>,
    /// Ends every answer after so many bytes.
    breaks_after: Mutex<Option<usize>>,
    /// Holds answers back after their first bytes until cancelled.
    stalls: AtomicBool,
    /// Goes on for so long after it was cancelled, like a slow disk.
    lingers: Duration,
    /// Brings more bytes after that, which arrived just before.
    brings: usize,
}

#[derive(Clone, Copy)]
enum Fault {
    Status(u16),
    Redirect(&'static str),
    WrongBytes,
    SignInPage,
    PageWithoutLength,
    IgnoresRange,
    /// Accepts the request and says nothing.
    NoAnswer,
    /// Sends this many bytes and then nothing, while the connection stays open.
    FallsSilent(usize),
}

/// What Windows does with a request to a server that says nothing.
fn hear_nothing(quiet: Option<Duration>, cancel: &CancelToken) -> Result<()> {
    let until = Instant::now() + quiet.unwrap_or(Duration::from_secs(300));
    while Instant::now() < until {
        cancel.check()?;
        thread::sleep(Duration::from_millis(5));
    }
    Err(ErrorInfo {
        os_code: Some(TIMED_OUT),
        ..ErrorCode::Network.into()
    })
}

struct Body {
    bytes: Cursor<Vec<u8>>,
    stalls: Option<CancelToken>,
    lingers: Duration,
    brings: usize,
    /// Falls silent for so long.
    silent: Option<(Option<Duration>, CancelToken)>,
}

impl Read for Body {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.bytes.read(buffer)?;
        if let Some((quiet, cancel)) = self.silent.as_ref().filter(|_| read == 0) {
            let timed_out = hear_nothing(*quiet, cancel).is_err() && !cancel.is_cancelled();
            assert!(timed_out);
            return Err(ErrorKind::TimedOut.into());
        }
        match &self.stalls {
            Some(cancel) if read == 0 => {
                while !cancel.is_cancelled() {
                    thread::sleep(Duration::from_millis(5));
                }
                thread::sleep(self.lingers);
                if self.brings > 0 {
                    let brought = std::mem::take(&mut self.brings).min(buffer.len());
                    buffer[..brought].fill(0);
                    return Ok(brought);
                }
                Err(ErrorKind::ConnectionAborted.into())
            }
            _ => Ok(read),
        }
    }
}

impl Http for Mirrors {
    fn send(&self, request: &Request, cancel: &CancelToken) -> Result<Response> {
        cancel.check()?;
        let range = request.headers.first().map(|(_, value)| value.clone());
        assert!(request.headers.iter().all(|(name, _)| name == "range"));
        lock(&self.asked).push((request.url.clone(), range.clone()));
        lock(&self.quiet).push(request.quiet);
        let fault = *lock(&self.first);
        let fault = fault.filter(|_| request.url.starts_with(FIRST));
        let falls_silent = matches!(fault, Some(Fault::FallsSilent(_)));
        let answer = |status, headers: &[(&str, &str)], bytes: Vec<u8>| Response {
            status,
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).into(), (*value).into()))
                .collect(),
            body: Box::new(Body {
                bytes: Cursor::new(bytes),
                stalls: self.stalls.load(Ordering::SeqCst).then(|| cancel.clone()),
                lingers: self.lingers,
                brings: self.brings,
                silent: falls_silent.then(|| (request.quiet, cancel.clone())),
            }),
        };
        let name = request.url.rsplit('/').next().unwrap_or_default();
        let file = self.files.iter().find(|(known, _)| *known == name);
        let mut bytes = file.map(|(_, bytes)| bytes.clone()).unwrap_or_default();
        let total = bytes.len();
        let mut from = range.map_or(0, |range| {
            let from = range.trim_start_matches("bytes=").trim_end_matches('-');
            from.parse().unwrap()
        });
        match fault {
            Some(Fault::Status(status)) => return Ok(answer(status, &[], Vec::new())),
            Some(Fault::Redirect(to)) => {
                return Ok(answer(302, &[("location", to)], Vec::new()));
            }
            Some(Fault::SignInPage) => {
                return Ok(answer(200, &[("content-length", "4")], b"page".into()));
            }
            Some(Fault::PageWithoutLength) => return Ok(answer(200, &[], b"page".into())),
            Some(Fault::WrongBytes) => bytes.iter_mut().for_each(|byte| *byte ^= 1),
            Some(Fault::IgnoresRange) => from = 0,
            Some(Fault::NoAnswer) => hear_nothing(request.quiet, cancel)?,
            Some(Fault::FallsSilent(_)) | None => {}
        }
        let mut rest = bytes.split_off(from);
        let length = rest.len().to_string();
        if let Some(most) = *lock(&self.breaks_after) {
            rest.truncate(most);
        }
        if let Some(Fault::FallsSilent(most)) = fault {
            rest.truncate(most);
        }
        let range = format!("bytes {from}-{}/{total}", total - 1);
        Ok(answer(
            if from > 0 { 206 } else { 200 },
            &[("content-length", &length), ("content-range", &range)],
            rest,
        ))
    }
}

/// A folder for one test.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("gf-ai-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl std::ops::Deref for Folder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sha256(bytes: &[u8]) -> &'static str {
    digest(bytes, &CancelToken::new()).unwrap().leak()
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        let options = SimpleFileOptions::default();
        archive.start_file(*name, options).unwrap();
        archive.write_all(bytes).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

const SERVER: &[u8] = b"server";
const LIBRARY: &[u8] = b"library";

/// What is taken out of the archive; there is more in it.
fn program_files() -> &'static [ProgramFile] {
    let file = |name, bytes: &[u8]| ProgramFile {
        name,
        bytes: bytes.len() as u64,
        sha256: sha256(bytes),
    };
    vec![file("server.exe", SERVER), file("library.dll", LIBRARY)].leak()
}

fn archive() -> Vec<u8> {
    zip(&[
        ("other.exe", b"other"),
        ("../server.exe", b"outside"),
        ("server.exe", SERVER),
        ("folder/library.dll", b"elsewhere"),
        ("library.dll", LIBRARY),
    ])
}

struct Setup {
    mirrors: Arc<Mirrors>,
    folder: Folder,
    catalog: Catalog,
    states: Arc<Mutex<Vec<LocalModel>>>,
}

impl Setup {
    fn new(name: &str) -> Self {
        Self::with_archive(name, archive())
    }

    fn with_archive(name: &str, archive: Vec<u8>) -> Self {
        let contents = |seed: u32, length: u32| -> Vec<u8> {
            (0..length).map(|i| (i * seed % 251) as u8).collect()
        };
        let files = vec![
            ("model.gguf", contents(7, 700_000)),
            ("vision.gguf", contents(11, 1000)),
            ("program.zip", archive),
        ];
        let remote = |index: usize| {
            let (name, bytes): &(&'static str, Vec<u8>) = &files[index];
            let addresses = [FIRST, SECOND].map(|mirror| &*format!("{mirror}{name}").leak());
            RemoteFile {
                name,
                bytes: bytes.len() as u64,
                sha256: sha256(bytes),
                addresses: Vec::from(addresses).leak(),
            }
        };
        let catalog = Catalog {
            folder: "model-2",
            files: [remote(0), remote(1)],
            program: Program {
                folder: "program-2",
                archive: remote(2),
                files: program_files(),
            },
        };
        Self {
            mirrors: Arc::new(Mirrors {
                files,
                ..Default::default()
            }),
            folder: Folder::new(name),
            catalog,
            states: Arc::default(),
        }
    }

    fn installer(&self) -> Installer {
        self.with_free_space(|_| None)
    }

    fn with_free_space(&self, free_space: fn(&Path) -> Option<u64>) -> Installer {
        let states = self.states.clone();
        Installer::with(Work {
            http: self.mirrors.clone(),
            catalog: self.catalog,
            root: self.root(),
            free_space,
            patience: Duration::from_millis(1),
            quiet: Duration::from_millis(100),
            mirror: AtomicUsize::new(0),
            state: Mutex::new(LocalModel::Verifying),
            telling: Mutex::default(),
            changed: Box::new(move |state| {
                let failed = matches!(state, LocalModel::Failed { .. });
                lock(&states).push(state);
                if failed {
                    // The user is faster than the end of the thread.
                    thread::sleep(Duration::from_millis(100));
                }
            }),
        })
    }

    fn root(&self) -> PathBuf {
        self.folder.join("models")
    }

    fn part(&self) -> PathBuf {
        self.root().join("model-2/model.gguf.part")
    }

    fn total(&self) -> f64 {
        self.catalog.download_bytes() as f64
    }

    fn installed(&self) -> LocalModel {
        LocalModel::Installed {
            bytes: self.catalog.installed_bytes() as f64,
        }
    }

    /// As if an earlier version had made these entries of the root.
    fn list(&self, names: &[&str]) {
        fs::create_dir_all(self.root()).unwrap();
        fs::write(self.root().join(LIST), names.join("\n")).unwrap();
    }

    /// Names of the entries of a folder below the root, without the list.
    fn entries(&self, folder: &str) -> Vec<String> {
        let entries = fs::read_dir(self.root().join(folder)).unwrap();
        let name = |entry: std::io::Result<fs::DirEntry>| entry.unwrap().file_name();
        let mut names: Vec<_> = entries
            .map(|entry| name(entry).into_string().unwrap())
            .collect();
        names.retain(|name| name != LIST);
        names.sort();
        names
    }

    fn asked(&self) -> Vec<(String, Option<String>)> {
        lock(&self.mirrors.asked).clone()
    }
}

/// Installs and waits for the end.
fn finish(installer: &Installer) -> LocalModel {
    installer.install().unwrap();
    let running = lock(&installer.running).take();
    running.unwrap().thread.join().unwrap();
    installer.state()
}

/// For tests of what needs an installed model.
pub fn installed(name: &str) -> (Folder, Installer) {
    let setup = Setup::new(name);
    let installer = setup.installer();
    assert_eq!(finish(&installer), setup.installed());
    (setup.folder, installer)
}

fn failure(state: &LocalModel) -> ErrorCode {
    match state {
        LocalModel::Failed { error, .. } => error.code,
        other => panic!("{other:?}"),
    }
}

fn until(mut done: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < limit, "nothing happened");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn downloads_checks_and_unpacks() {
    let setup = Setup::new("whole");
    let installer = setup.installer();
    let nothing = LocalModel::NotInstalled {
        download_bytes: setup.total(),
    };
    assert_eq!(installer.state(), nothing);
    assert_eq!(installer.files(), None);
    assert_eq!(finish(&installer), setup.installed());

    let files = installer.files().unwrap();
    assert_eq!(fs::read(files.model).unwrap(), setup.mirrors.files[0].1);
    assert_eq!(fs::read(files.vision).unwrap(), setup.mirrors.files[1].1);
    program::check(&files.program, files.contents, &CancelToken::new()).unwrap();
    // Nothing else came out of the archive, and nothing is left of the download.
    assert_eq!(setup.entries(""), ["model-2", "program-2"]);
    assert_eq!(setup.entries("model-2"), ["model.gguf", "vision.gguf"]);
    assert_eq!(setup.entries("program-2"), ["library.dll", "server.exe"]);

    let states = lock(&setup.states).clone();
    assert!(matches!(states[0], LocalModel::Downloading { done_bytes, .. } if done_bytes == 0.0));
    assert_eq!(states[states.len() - 2], LocalModel::Verifying);

    let asked = setup.asked().len();
    assert_eq!(setup.installer().state(), setup.installed());
    installer.install().unwrap();
    assert_eq!(setup.asked().len(), asked, "nothing is missing");
}

#[test]
fn replaces_only_what_an_older_version_lacks() {
    let mut setup = Setup::new("older");
    // An older version has the same model with an older program.
    setup.catalog.program.folder = "program-1";
    finish(&setup.installer());
    setup.catalog.program.folder = "program-2";
    lock(&setup.mirrors.asked).clear();
    let installer = setup.installer();
    let LocalModel::Installed { bytes } = setup.installed() else {
        panic!()
    };
    assert_eq!(
        installer.state(),
        LocalModel::Outdated {
            bytes,
            download_bytes: setup.catalog.program.archive.bytes as f64,
        }
    );
    assert_eq!(installer.files(), None);
    assert!(setup.asked().is_empty());
    assert_eq!(finish(&installer), setup.installed());
    assert_eq!(setup.asked().len(), 1);
    assert_eq!(setup.entries(""), ["model-2", "program-2"]);

    // The other way round, and the application ended before it removed the older one.
    setup.list(&["model-1", "model-2", "program-2"]);
    fs::create_dir(setup.root().join("model-1")).unwrap();
    fs::write(setup.root().join("model-1/model.gguf"), b"old").unwrap();
    assert_eq!(setup.installer().state(), setup.installed());
    assert_eq!(setup.entries(""), ["model-2", "program-2"]);
}

#[test]
fn the_beginning_of_an_older_download_counts_for_nothing() {
    let setup = Setup::new("older-part");
    let old = setup.root().join("model-1");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("model.gguf.part"), b"old").unwrap();
    fs::write(setup.root().join("program-1.zip.part"), b"old").unwrap();
    setup.list(&["model-1", "program-1.zip.part"]);
    let installer = setup.installer();
    assert!(matches!(installer.state(), LocalModel::NotInstalled { .. }));
    assert_eq!(finish(&installer), setup.installed());
    assert_eq!(setup.entries(""), ["model-2", "program-2"]);
}

#[test]
fn cancelling_leaves_only_what_an_older_version_uses() {
    let setup = Setup::new("cancelled");
    fs::create_dir_all(setup.root().join("model-2")).unwrap();
    fs::write(setup.part(), b"begun").unwrap();
    let installer = setup.installer();
    installer.cancel().unwrap();
    assert!(matches!(installer.state(), LocalModel::NotInstalled { .. }));
    assert!(!setup.root().exists());

    // The model stays, because the older version has the same one.
    finish(&installer);
    let (old, new) = (
        setup.root().join("program-1"),
        setup.root().join("program-2"),
    );
    fs::rename(&new, &old).unwrap();
    setup.list(&["model-2", "program-1"]);
    fs::write(setup.root().join("program.zip.part"), b"begun").unwrap();
    let installer = setup.installer();
    assert!(matches!(installer.state(), LocalModel::Paused { .. }));
    installer.cancel().unwrap();
    assert!(matches!(installer.state(), LocalModel::Outdated { .. }));
    assert_eq!(setup.entries(""), ["model-2", "program-1"]);
    assert_eq!(setup.entries("model-2"), ["model.gguf", "vision.gguf"]);

    // Here it was downloaded, because the older version has another one.
    fs::create_dir(setup.root().join("model-1")).unwrap();
    fs::write(setup.root().join("model-1/model.gguf"), b"old").unwrap();
    setup.list(&["model-1", "model-2", "program-1"]);
    installer.cancel().unwrap();
    assert!(setup.entries("model-2").is_empty());
    assert_eq!(setup.entries("model-1"), ["model.gguf"]);
    assert_eq!(setup.entries("program-1"), ["library.dll", "server.exe"]);
}

#[test]
fn cancelling_tells_what_could_not_be_deleted() {
    let setup = Setup::new("cancelled-stuck");
    let old = setup.root().join("program-1");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("server.exe"), b"old").unwrap();
    setup.list(&["program-1"]);
    let archive = setup.root().join("program.zip.part");
    fs::write(&archive, b"begun").unwrap();
    let folder = setup.root().join("model-2");
    // Another program keeps the file open.
    #[cfg(windows)]
    let _held = {
        fs::create_dir(&folder).unwrap();
        fs::write(setup.part(), b"begun").unwrap();
        system::open_unchanging(&setup.part()).unwrap()
    };
    // Elsewhere that does not matter, but a file in place of the folder does.
    #[cfg(not(windows))]
    fs::write(&folder, b"").unwrap();

    let error = setup.installer().cancel().unwrap_err();
    assert_eq!(error.path, Some(setup.root().to_string_lossy().into()));
    assert!(folder.exists() && !archive.exists());
    assert_eq!(setup.entries("program-1"), ["server.exe"]);
}

#[test]
fn cancels_a_download_that_runs() {
    let setup = Setup::new("cancelled-running");
    *lock(&setup.mirrors.breaks_after) = Some(100_000);
    setup.mirrors.stalls.store(true, Ordering::SeqCst);
    let installer = setup.installer();
    installer.install().unwrap();
    until(|| length(&setup.part()) == 100_000);
    installer.cancel().unwrap();
    assert!(matches!(installer.state(), LocalModel::NotInstalled { .. }));
    assert!(!setup.root().exists());
}

#[test]
fn leaves_alone_what_it_did_not_make() {
    let setup = Setup::new("unknown");
    let mine = setup.root().join("my-models");
    fs::create_dir_all(&mine).unwrap();
    fs::write(mine.join("mine.gguf"), b"mine").unwrap();
    fs::write(setup.root().join("notes.txt"), b"mine").unwrap();
    fs::write(setup.folder.join("outside"), b"mine").unwrap();
    // A list that somebody changed leads nowhere else.
    setup.list(&["../outside", "..", ".", "", "model-1"]);

    let installer = setup.installer();
    assert!(matches!(installer.state(), LocalModel::NotInstalled { .. }));
    assert_eq!(finish(&installer), setup.installed());
    let installer = setup.installer();
    assert_eq!(installer.state(), setup.installed());
    installer.remove().unwrap();
    assert_eq!(setup.entries(""), ["my-models", "notes.txt"]);
    assert_eq!(setup.entries("my-models"), ["mine.gguf"]);
    assert!(setup.folder.join("outside").exists());
}

#[test]
fn notices_files_that_are_gone() {
    let setup = Setup::new("gone");
    let installer = setup.installer();
    finish(&installer);
    for name in ["model-2/vision.gguf", "program-2/library.dll"] {
        fs::remove_file(setup.root().join(name)).unwrap();
        lock(&setup.mirrors.asked).clear();
        assert_eq!(installer.files(), None, "{name}");
        assert!(matches!(installer.state(), LocalModel::Paused { .. }));
        assert_eq!(finish(&installer), setup.installed());
        assert_eq!(setup.asked().len(), 1);
    }
    // Without asking for the files in between.
    fs::remove_file(setup.root().join("model-2/vision.gguf")).unwrap();
    assert_eq!(finish(&installer), setup.installed());
    assert!(installer.files().is_some());
}

#[test]
fn downloads_again_only_what_is_damaged_of_an_unreadable_model() {
    let setup = Setup::new("unreadable");
    let installer = setup.installer();
    finish(&installer);
    lock(&setup.mirrors.asked).clear();
    let model = setup.root().join("model-2/model.gguf");
    fs::write(&model, vec![0; 700_000]).unwrap();
    installer.discard_model();
    assert_eq!(failure(&installer.state()), ErrorCode::VerificationFailed);
    assert_eq!(installer.files(), None);
    assert_eq!(finish(&installer), setup.installed());
    let asked = setup.asked();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].0.ends_with("model.gguf"));
    assert_eq!(fs::read(model).unwrap(), setup.mirrors.files[0].1);
}

#[test]
fn removes_what_an_interruption_left() {
    let setup = Setup::new("interrupted");
    finish(&setup.installer());
    fs::write(setup.root().join("program.zip.part"), b"zip").unwrap();
    fs::create_dir(setup.root().join("program-2.new")).unwrap();
    assert_eq!(setup.installer().state(), setup.installed());
    assert_eq!(setup.entries(""), ["model-2", "program-2"]);
}

#[test]
fn does_not_use_a_program_that_was_changed() {
    let setup = Setup::new("changed");
    let installer = setup.installer();
    finish(&installer);
    let files = installer.files().unwrap();
    let check = || {
        let result = program::check(&files.program, files.contents, &CancelToken::new());
        result.map(|_| ()).map_err(|error| error.code)
    };
    let changed = Err(ErrorCode::VerificationFailed);
    assert_eq!(check(), Ok(()));
    fs::write(files.program.join("ggml-cpu-new.dll"), b"more").unwrap();
    assert_eq!(check(), changed);
    fs::remove_file(files.program.join("ggml-cpu-new.dll")).unwrap();
    fs::write(files.program.join("library.dll"), b"changed").unwrap();
    assert_eq!(check(), changed);
    fs::remove_file(files.program.join("library.dll")).unwrap();
    assert_eq!(check(), changed);

    installer.discard_program();
    assert_eq!(failure(&installer.state()), ErrorCode::VerificationFailed);
    assert_eq!(installer.files(), None);
    lock(&setup.mirrors.asked).clear();
    assert_eq!(finish(&installer), setup.installed());
    assert_eq!(setup.asked().len(), 1, "the model is still good");
    assert_eq!(check(), Ok(()));
}

#[test]
fn an_archive_with_other_files_is_not_unpacked() {
    for (name, archive) in [
        ("no-library", zip(&[("server.exe", SERVER)])),
        (
            "other-library",
            zip(&[("server.exe", SERVER), ("library.dll", b"LIBRARY")]),
        ),
        ("no-archive", b"no archive".into()),
    ] {
        let setup = Setup::with_archive(name, archive);
        let state = finish(&setup.installer());
        assert_eq!(failure(&state), ErrorCode::VerificationFailed, "{name}");
        assert!(!setup.root().join("program-2").exists());
    }
}

#[test]
fn goes_on_after_the_connection_broke() {
    let setup = Setup::new("breaks");
    *lock(&setup.mirrors.breaks_after) = Some(300_000);
    assert_eq!(finish(&setup.installer()), setup.installed());
    let ranges: Vec<_> = setup.asked().into_iter().map(|(_, range)| range).collect();
    assert_eq!(
        ranges,
        [
            None,
            Some("bytes=300000-".into()),
            Some("bytes=600000-".into()),
            None,
            None
        ]
    );
}

#[test]
fn pauses_at_once_and_goes_on_after_a_restart() {
    let setup = Setup::new("pause");
    *lock(&setup.mirrors.breaks_after) = Some(100_000);
    setup.mirrors.stalls.store(true, Ordering::SeqCst);
    let installer = setup.installer();
    installer.install().unwrap();
    until(|| length(&setup.part()) == 100_000);
    let began = Instant::now();
    installer.pause();
    assert!(began.elapsed() < Duration::from_millis(200));
    let paused = LocalModel::Paused {
        done_bytes: 100_000.0,
        total_bytes: setup.total(),
    };
    assert_eq!(installer.state(), paused);

    drop(installer);
    setup.mirrors.stalls.store(false, Ordering::SeqCst);
    *lock(&setup.mirrors.breaks_after) = None;
    let installer = setup.installer();
    assert_eq!(installer.state(), paused);
    assert!(matches!(finish(&installer), LocalModel::Installed { .. }));
    assert_eq!(setup.asked()[1].1.as_deref(), Some("bytes=100000-"));
}

#[test]
fn does_not_wait_for_a_slow_end_of_the_download() {
    let mut setup = Setup::new("slow-end");
    let mirrors = Arc::get_mut(&mut setup.mirrors).unwrap();
    mirrors.lingers = Duration::from_millis(500);
    *lock(&mirrors.breaks_after) = Some(100_000);
    mirrors.stalls = true.into();
    let installer = setup.installer();
    installer.install().unwrap();
    until(|| length(&setup.part()) == 100_000);
    let began = Instant::now();
    installer.pause();
    assert!(began.elapsed() < Duration::from_millis(200));
    assert!(matches!(installer.state(), LocalModel::Paused { .. }));

    // The next one begins when the first has let go of the file.
    setup.mirrors.stalls.store(false, Ordering::SeqCst);
    assert_eq!(finish(&installer), setup.installed());
}

/// The thread can be busy with the disk while the user pauses, and even goes on.
#[test]
fn a_pause_does_not_flicker() {
    let mut setup = Setup::new("flicker");
    let mirrors = Arc::get_mut(&mut setup.mirrors).unwrap();
    // Longer than progress is not reported.
    mirrors.lingers = REPORT * 2;
    mirrors.brings = 10;
    *lock(&mirrors.breaks_after) = Some(100_000);
    mirrors.stalls = true.into();
    let installer = setup.installer();
    let is_paused = |state: &LocalModel| matches!(state, LocalModel::Paused { .. });
    let stopped = || {
        let running = lock(&installer.running);
        running.as_ref().is_some_and(|r| r.thread.is_finished())
    };

    installer.install().unwrap();
    until(|| length(&setup.part()) == 100_000);
    installer.pause();
    lock(&setup.states).clear();
    until(stopped);
    let states = std::mem::take(&mut *lock(&setup.states));
    assert!(states.iter().all(is_paused), "{states:?}");
    // What arrived in the end is told.
    assert_eq!(
        installer.state(),
        LocalModel::Paused {
            done_bytes: 100_010.0,
            total_bytes: setup.total(),
        }
    );

    // The user goes on before the first thread has ended.
    installer.install().unwrap();
    until(|| setup.asked().len() == 2 && length(&setup.part()) == 200_010);
    installer.pause();
    setup.mirrors.stalls.store(false, Ordering::SeqCst);
    *lock(&setup.mirrors.breaks_after) = None;
    lock(&setup.states).clear();
    installer.install().unwrap();
    until(|| setup.asked().len() > 2);
    let states = std::mem::take(&mut *lock(&setup.states));
    assert!(!states.iter().any(is_paused), "{states:?}");
}

/// Otherwise the files could be removed in between, and the pause would be what is told last.
#[test]
fn nothing_comes_between_a_pause_and_its_state() {
    let mut setup = Setup::new("between");
    let mirrors = Arc::get_mut(&mut setup.mirrors).unwrap();
    mirrors.lingers = Duration::from_millis(500);
    *lock(&mirrors.breaks_after) = Some(100_000);
    mirrors.stalls = true.into();
    let held: Arc<OnceLock<Weak<Installer>>> = Arc::default();
    let alone: Arc<Mutex<Vec<bool>>> = Arc::default();
    let mut installer = setup.installer();
    let work = Arc::get_mut(&mut installer.work).unwrap();
    let (known, seen, here) = (held.clone(), alone.clone(), thread::current().id());
    work.changed = Box::new(move |state| {
        if thread::current().id() == here && matches!(state, LocalModel::Paused { .. }) {
            let installer = known.get().unwrap().upgrade().unwrap();
            lock(&seen).push(installer.running.try_lock().is_err());
        }
    });
    let installer = Arc::new(installer);
    held.set(Arc::downgrade(&installer)).unwrap();
    installer.install().unwrap();
    until(|| length(&setup.part()) == 100_000);
    installer.pause();
    assert_eq!(*lock(&alone), [true]);
}

/// The application ends while a state is told, which then holds the last reference.
#[test]
fn can_be_dropped_by_who_hears_of_it() {
    let setup = Setup::new("dropped");
    let last: Arc<Mutex<Option<Installer>>> = Arc::default();
    let (done, dropped) = channel();
    let mut installer = setup.installer();
    let work = Arc::get_mut(&mut installer.work).unwrap();
    let (held, here) = (last.clone(), thread::current().id());
    work.changed = Box::new(move |_| {
        if thread::current().id() != here
            && let Some(installer) = lock(&held).take()
        {
            drop(installer);
            done.send(()).unwrap();
        }
    });
    let mut last = lock(&last);
    installer.install().unwrap();
    *last = Some(installer);
    drop(last);
    dropped.recv_timeout(Duration::from_secs(20)).unwrap();
}

#[test]
fn can_be_started_again_as_soon_as_it_failed() {
    let setup = Setup::new("again");
    *lock(&setup.mirrors.breaks_after) = Some(0);
    let installer = setup.installer();
    installer.install().unwrap();
    until(|| matches!(installer.state(), LocalModel::Failed { .. }));
    *lock(&setup.mirrors.breaks_after) = None;
    assert_eq!(finish(&installer), setup.installed());
}

#[test]
fn an_answer_without_length_does_not_replace_what_is_there() {
    let setup = Setup::new("no-length");
    *lock(&setup.mirrors.first) = Some(Fault::PageWithoutLength);
    assert_eq!(finish(&setup.installer()), setup.installed());

    fs::rename(setup.root().join("model-2/model.gguf"), setup.part()).unwrap();
    let begun = File::options().write(true).open(setup.part()).unwrap();
    begun.set_len(600_000).unwrap();
    drop(begun);
    lock(&setup.mirrors.asked).clear();
    assert_eq!(finish(&setup.installer()), setup.installed());
    let asked = setup.asked();
    assert_eq!(asked.len(), 2);
    assert!(asked[1].0.starts_with(SECOND));
    assert_eq!(asked[1].1.as_deref(), Some("bytes=600000-"));
}

#[test]
fn starts_again_when_the_server_ignores_the_range() {
    let setup = Setup::new("no-range");
    let installer = setup.installer();
    fs::create_dir_all(setup.part().parent().unwrap()).unwrap();
    fs::write(setup.part(), b"old").unwrap();
    *lock(&setup.mirrors.first) = Some(Fault::IgnoresRange);
    assert!(matches!(finish(&installer), LocalModel::Installed { .. }));
}

#[test]
fn deletes_a_damaged_file_and_takes_the_other_mirror() {
    let setup = Setup::new("damaged");
    let installer = setup.installer();
    *lock(&setup.mirrors.first) = Some(Fault::WrongBytes);
    let state = finish(&installer);
    assert_eq!(failure(&state), ErrorCode::VerificationFailed);
    assert_eq!(setup.entries(""), ["model-2"]);
    assert!(setup.entries("model-2").is_empty());
    assert_eq!(installer.files(), None);
    assert!(matches!(finish(&installer), LocalModel::Installed { .. }));
}

#[test]
fn turns_to_the_other_mirror() {
    for (name, fault) in [
        ("missing", Fault::Status(404)),
        ("broken", Fault::Status(503)),
        ("busy", Fault::Status(429)),
        ("sign-in", Fault::SignInPage),
        (
            "unencrypted",
            Fault::Redirect("http://first.example/model.gguf"),
        ),
        ("foreign", Fault::Redirect("//other.example/model.gguf")),
        ("circle", Fault::Redirect("/model.gguf")),
        ("no-answer", Fault::NoAnswer),
    ] {
        let setup = Setup::new(name);
        *lock(&setup.mirrors.first) = Some(fault);
        let state = finish(&setup.installer());
        assert!(matches!(state, LocalModel::Installed { .. }), "{name}");
        let asked = setup.asked();
        let first = asked.iter().take_while(|(url, _)| url.starts_with(FIRST));
        let most = if name == "circle" {
            MOST_REDIRECTS + 1
        } else {
            1
        };
        assert_eq!(first.count(), most, "{name}");
        assert!(asked.iter().all(|(url, _)| url.starts_with("https://")));
    }
}

#[test]
fn a_mirror_that_falls_silent_is_left_for_the_other_one() {
    let setup = Setup::new("silent");
    *lock(&setup.mirrors.first) = Some(Fault::FallsSilent(100_000));
    let began = Instant::now();
    assert_eq!(finish(&setup.installer()), setup.installed());
    assert!(began.elapsed() < Duration::from_secs(10));
    let asked = setup.asked();
    assert!(asked[0].0.starts_with(FIRST));
    // It goes on where the first one stopped.
    assert!(asked[1].0.starts_with(SECOND));
    assert_eq!(asked[1].1.as_deref(), Some("bytes=100000-"));
}

#[test]
fn downloads_wait_for_thirty_seconds_and_no_longer() {
    let setup = Setup::new("quiet");
    let mirrors = setup.mirrors.clone();
    let installer = Installer::new(mirrors, setup.catalog, &setup.root(), |_| {});
    finish(&installer);
    let quiet = lock(&setup.mirrors.quiet).clone();
    assert!(!quiet.is_empty());
    let expected = Some(Duration::from_secs(30));
    assert!(quiet.iter().all(|quiet| *quiet == expected), "{quiet:?}");
}

#[test]
fn follows_an_encrypted_redirect() {
    let setup = Setup::new("redirect");
    *lock(&setup.mirrors.first) = Some(Fault::Redirect("https://second.example/model.gguf"));
    let installer = setup.installer();
    installer.install().unwrap();
    until(|| setup.asked().len() > 1);
    assert_eq!(setup.asked()[1].0, format!("{SECOND}model.gguf"));
}

#[test]
fn gives_up_when_no_mirror_answers() {
    let setup = Setup::new("nobody");
    *lock(&setup.mirrors.breaks_after) = Some(0);
    let state = finish(&setup.installer());
    assert_eq!(failure(&state), ErrorCode::Network);
    assert_eq!(setup.asked().len(), ATTEMPTS as usize);
}

#[test]
fn needs_enough_space_for_what_is_missing() {
    let setup = Setup::new("full");
    let state = finish(&setup.with_free_space(|_| Some(RESERVE)));
    assert_eq!(failure(&state), ErrorCode::DiskFull);
    assert!(setup.asked().is_empty());
    let state = finish(&setup.with_free_space(|_| Some(RESERVE + 702_000)));
    assert!(matches!(state, LocalModel::Installed { .. }));
}

#[test]
fn removes_only_its_own_folder() {
    let setup = Setup::new("remove");
    let installer = setup.installer();
    finish(&installer);
    fs::write(setup.folder.join("other"), b"").unwrap();
    installer.remove().unwrap();
    assert!(matches!(installer.state(), LocalModel::NotInstalled { .. }));
    assert!(!setup.root().exists());
    assert!(setup.folder.join("other").exists());
    installer.remove().unwrap();
}
