use super::*;
use gf_install::{ARCHITECTURE, Failure, Manifest, PROGRAM, PackedFile, Sha256, State, Trial};
use lzma_rust2::{XzOptions, XzWriter};
use sha2::Digest;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

const KEY: [u8; 32] = [7; 32];
const STABLE: &str = "https://github.com/migodz/GoodFiles/releases/latest/download/release.json";
const LIST: &str = "https://api.github.com/repos/migodz/GoodFiles/releases?per_page=20";
const LONG: Duration = Duration::from_secs(20);
/// Enough for anything that would happen by mistake.
const MOMENT: Duration = Duration::from_millis(150);

const SOON: Timing = Timing {
    start: Duration::from_millis(20),
    day: NAP,
    retry: NAP,
};

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// What GitHub has. Without an entry, the answer is 404.
#[derive(Default)]
struct Server {
    files: Mutex<HashMap<String, Vec<u8>>>,
    /// Until it changes, requests whose address contains this wait or fail.
    silent: Mutex<&'static str>,
    offline: Mutex<&'static str>,
    requests: Mutex<Vec<(String, Instant)>>,
    /// Whether the thread was in background mode, for each request.
    modes: Mutex<Vec<bool>>,
    /// The same, for the last part of a package that was read.
    last_mode: Mutex<Option<bool>>,
}

impl Server {
    /// Releases a version whose program is as large as a few reads of the network.
    fn release(&self, name: &str, key: &[u8; 32]) {
        let program: Vec<u8> = (0_u32..)
            .flat_map(|block| sha2::Sha256::digest(format!("{name} {block}")))
            .take(300 << 10)
            .collect();
        let mut writer = XzWriter::new(Vec::new(), XzOptions::with_preset(1)).unwrap();
        writer.write_all(&program).unwrap();
        let package = writer.finish().unwrap();
        let manifest = Manifest {
            version: version(name),
            architecture: ARCHITECTURE.into(),
            notes: None,
            files: vec![PackedFile {
                path: PROGRAM.into(),
                size: program.len() as u64,
                sha256: Sha256(sha2::Sha256::digest(&program).into()),
                offset: 0,
                packed: package.len() as u64,
            }],
        };
        let envelope = Release::sign(&serde_json::to_string(&manifest).unwrap(), key).unwrap();
        let mut files = self.files.lock().unwrap();
        let list = files.entry(LIST.into()).or_insert_with(|| b"[]".to_vec());
        let mut releases: Vec<serde_json::Value> = serde_json::from_slice(list).unwrap();
        releases.push(serde_json::json!({
            "tag_name": format!("v{name}"), "draft": false, "assets": [{ "name": "release.json" }],
        }));
        *list = serde_json::to_vec(&releases).unwrap();
        let address = feed::package_address(&version(name));
        let (folder, _) = address.rsplit_once('/').unwrap();
        files.insert(format!("{folder}/release.json"), envelope.clone());
        if version(name).pre.is_empty() {
            files.insert(STABLE.into(), envelope);
        }
        files.insert(address, package);
    }

    /// What arrives is not what the release describes.
    fn damage(&self, name: &str) {
        let mut files = self.files.lock().unwrap();
        let package = files.get_mut(&feed::package_address(&version(name)));
        package.unwrap()[1000] ^= 1;
    }

    fn downloads(&self) -> usize {
        let requests = self.requests();
        requests.iter().filter(|url| url.ends_with(".pkg")).count()
    }

    fn requests(&self) -> Vec<String> {
        let requests = self.requests.lock().unwrap();
        requests.iter().map(|(url, _)| url.clone()).collect()
    }

    fn wait_for(&self, part: &str) {
        eventually(|| self.requests().iter().any(|url| url.contains(part)));
    }
}

struct Connection<'a>(Arc<Server>, &'a (dyn Fn() -> bool + Sync));

impl Transport for Arc<Server> {
    fn connect<'a>(
        &self,
        cancelled: &'a (dyn Fn() -> bool + Sync),
    ) -> Result<Box<dyn Web + 'a>, FetchError> {
        Ok(Box::new(Connection(self.clone(), cancelled)))
    }
}

impl Connection<'_> {
    fn answer(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        let requests = &self.0.requests;
        requests.lock().unwrap().push((url.into(), Instant::now()));
        let mode = priority::is_background();
        self.0.modes.lock().unwrap().push(mode);
        let applies = |to: &Mutex<&'static str>| {
            let part = *to.lock().unwrap();
            !part.is_empty() && url.contains(part)
        };
        while applies(&self.0.silent) {
            if (self.1)() {
                return Err(FetchError::Cancelled);
            }
            thread::sleep(Duration::from_millis(1));
        }
        if applies(&self.0.offline) {
            return Err(FetchError::Timeout);
        }
        let files = self.0.files.lock().unwrap();
        files.get(url).cloned().ok_or(FetchError::Server(404))
    }
}

impl Web for Connection<'_> {
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, FetchError> {
        let content = self.answer(url)?;
        if content.len() > limit {
            return Err(FetchError::Unexpected("too long"));
        }
        Ok(content)
    }

    fn source(&self, url: &str) -> Box<dyn Source + '_> {
        Box::new(Package(self, url.into()))
    }
}

struct Package<'a>(&'a Connection<'a>, String);

impl Source for Package<'_> {
    fn read(&mut self, offset: u64, length: u64) -> io::Result<Box<dyn Read + '_>> {
        let package = self.0.answer(&self.1)?;
        let part = package[offset as usize..][..length as usize].to_vec();
        Ok(Box::new(Part(&self.0.0, io::Cursor::new(part))))
    }
}

struct Part<'a>(&'a Server, io::Cursor<Vec<u8>>);

impl Read for Part<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        *self.0.last_mode.lock().unwrap() = Some(priority::is_background());
        self.1.read(buffer)
    }
}

/// An installation of version 1.0.0 and the server for it, removed at the end.
struct Computer {
    installation: Installation,
    server: Arc<Server>,
}

/// A running application.
struct Session {
    updater: Updater,
    reports: Receiver<Status>,
}

impl Computer {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("gf-updater-{}-{count}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let computer = Self {
            installation: Installation::at(root),
            server: Arc::default(),
        };
        computer.install("1.0.0");
        computer.store(State::new("1.0.0".into()));
        computer
    }

    fn install(&self, name: &str) {
        fs::create_dir_all(self.installation.version(name)).unwrap();
        fs::write(self.installation.program(name), "program").unwrap();
    }

    fn store(&self, state: State) {
        self.installation.set(&state).unwrap();
    }

    fn start(&self, automatic: bool, timing: Timing) -> Session {
        self.start_with(settings(automatic), timing)
    }

    fn start_with(&self, settings: Settings, timing: Timing) -> Session {
        let (sender, reports) = channel();
        let setup = Setup {
            installation: Some(self.installation.clone()),
            keys: vec![PublicKey::of(&KEY)],
            data: self.installation.root().into(),
            settings,
        };
        let updater = Updater::with(timing, setup, self.server.clone(), move |status| {
            let _ = sender.send(status.clone());
        });
        Session {
            updater: updater.unwrap(),
            reports,
        }
    }

    fn next(&self) -> Option<String> {
        self.installation.state().unwrap().next
    }

    fn last_check(&self) -> LastCheck {
        let file = self.installation.root().join("update-check.json");
        serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
    }

    fn versions(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.installation.versions())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        // The thread of a session may still be at it.
        let since = Instant::now();
        while fs::remove_dir_all(self.installation.root()).is_err() && since.elapsed() < LONG {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Session {
    /// Waits for the end of what is going on, and returns every status on the way.
    fn wait(&self) -> Vec<Status> {
        let mut seen = Vec::new();
        loop {
            let status = self.reports.recv_timeout(LONG).unwrap();
            seen.push(status.clone());
            match status {
                Status::Checking | Status::Downloading { .. } => {}
                _ => return seen,
            }
        }
    }

    fn last(&self) -> Status {
        let status = self.wait().pop().unwrap();
        assert_eq!(self.updater.status(), status);
        status
    }

    fn check(&self) -> Status {
        self.updater.check();
        self.last()
    }

    fn download(&self) -> Status {
        self.updater.download();
        self.last()
    }

    fn is_quiet(&self) -> bool {
        self.reports.recv_timeout(MOMENT).is_err()
    }
}

fn eventually(condition: impl Fn() -> bool) {
    let since = Instant::now();
    while !condition() {
        assert!(since.elapsed() < LONG);
        thread::sleep(Duration::from_millis(1));
    }
}

fn settings(automatic: bool) -> Settings {
    Settings {
        automatic,
        channel: Channel::Stable,
    }
}

fn preview(automatic: bool) -> Settings {
    Settings {
        automatic,
        channel: Channel::Preview,
    }
}

fn ready(name: &str) -> Status {
    Status::Ready {
        version: version(name),
    }
}

fn available(name: &str) -> Status {
    Status::Available {
        version: version(name),
    }
}

fn is_latest(status: &Status) -> bool {
    matches!(status, Status::Latest { checked } if checked.elapsed().is_ok_and(|time| time < LONG))
}

#[test]
fn updates_are_prepared_without_being_asked() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    computer.install("0.9.0");
    let session = computer.start(true, SOON);
    let mut reports = session.wait();
    assert_eq!(reports.pop(), Some(ready("1.1.0")));
    let percents: Vec<_> = reports
        .iter()
        .map(|status| match status {
            Status::Downloading { version, percent } if version.minor == 1 => *percent,
            _ => panic!("{status:?}"),
        })
        .collect();
    assert!(percents.is_sorted() && percents.len() > 2, "{percents:?}");
    assert_eq!((percents[0], percents.last()), (0, Some(&100)));
    assert_eq!(computer.next().as_deref(), Some("1.1.0"));
    assert!(computer.installation.has("1.1.0"));
    eventually(|| computer.versions() == ["1.0.0", "1.1.0"]);

    drop(session);
    assert_eq!(computer.start(true, SOON).last(), ready("1.1.0"));
}

#[test]
fn checking_and_downloading_are_separate_when_updates_are_not_automatic() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    let session = computer.start(false, SOON);
    assert!(session.is_quiet());
    assert_eq!(computer.server.requests(), [""; 0]);

    session.updater.check();
    assert_eq!(session.wait(), [Status::Checking, available("1.1.0")]);
    assert_eq!(computer.server.requests(), [STABLE]);
    drop(session);

    let session = computer.start(false, SOON);
    assert_eq!(session.last(), available("1.1.0"), "still known");
    assert_eq!(session.download(), ready("1.1.0"));
    assert_eq!(computer.server.requests().len(), 3);
    assert_eq!(session.check(), ready("1.1.0"));
    assert_eq!(session.download(), ready("1.1.0"));
    assert_eq!(computer.server.requests()[3..], [STABLE; 2]);

    computer.server.release("1.2.0", &KEY);
    assert_eq!(session.download(), ready("1.2.0"));
    assert_eq!(computer.next().as_deref(), Some("1.2.0"));
    eventually(|| computer.versions() == ["1.0.0", "1.2.0"]);
}

#[test]
fn there_is_nothing_new() {
    let computer = Computer::new();
    let session = computer.start(false, SOON);
    assert!(is_latest(&session.check()), "nothing is released");
    for name in ["1.0.0", "0.9.0"] {
        computer.server.release(name, &KEY);
        assert!(is_latest(&session.download()), "{name}");
    }
    assert_eq!(computer.server.requests(), [STABLE; 3]);

    // Published as a stable version by mistake.
    let preview = "1.2.0-preview.1";
    computer.server.release(preview, &KEY);
    let mut files = computer.server.files.lock().unwrap();
    let address = feed::package_address(&version(preview));
    let envelope = format!("{}/release.json", address.rsplit_once('/').unwrap().0);
    let envelope = files[&envelope].clone();
    files.insert(STABLE.into(), envelope);
    drop(files);
    assert!(is_latest(&session.download()));
    assert_eq!(computer.next(), None);
}

#[test]
fn the_time_of_the_last_check_is_kept() {
    let computer = Computer::new();
    drop(computer.start(true, SOON).last());
    let session = computer.start(true, SOON);
    assert!(is_latest(&session.last()));
    assert!(session.is_quiet());
    assert_eq!(computer.server.requests().len(), 1);
    drop(session);

    let file = computer.installation.root().join("update-check.json");
    let later = SystemTime::now() + NAP * 9;
    let last = LastCheck {
        time: Some(later),
        ..LastCheck::default()
    };
    for content in [serde_json::to_vec(&last).unwrap(), b"damaged".to_vec()] {
        let before = computer.server.requests().len();
        fs::write(&file, content).unwrap();
        let session = computer.start(true, SOON);
        eventually(|| is_latest(&session.updater.status()));
        assert_eq!(computer.server.requests().len(), before + 1);
    }
}

#[test]
fn checks_are_repeated() {
    let computer = Computer::new();
    let timing = Timing {
        day: Duration::from_millis(50),
        ..SOON
    };
    let session = computer.start(true, timing);
    assert!(is_latest(&session.wait()[0]));
    computer.server.release("1.1.0", &KEY);
    eventually(|| session.updater.status() == ready("1.1.0"));
}

#[test]
fn automatic_checks_fail_silently_and_less_and_less_often() {
    let computer = Computer::new();
    *computer.server.offline.lock().unwrap() = STABLE;
    let retry = Duration::from_millis(40);
    let session = computer.start(true, Timing { retry, ..SOON });
    eventually(|| computer.server.requests().len() == 4);
    assert!(session.reports.try_recv().is_err());
    assert_eq!(session.updater.status(), Status::Idle);
    let requests = computer.server.requests.lock().unwrap().clone();
    for (index, pair) in requests.windows(2).enumerate() {
        assert!(pair[1].1 - pair[0].1 >= retry * (1 << index), "{index}");
    }

    computer.server.release("1.1.0", &KEY);
    *computer.server.offline.lock().unwrap() = ".pkg";
    assert_eq!(session.last(), Status::Idle, "goes on by itself");
    *computer.server.offline.lock().unwrap() = "";
    let mut reports = std::iter::from_fn(|| Some(session.last()));
    let shown = reports.find(|status| *status != Status::Idle);
    assert_eq!(shown, Some(ready("1.1.0")));
}

#[test]
fn whoever_asks_is_told_about_failures() {
    let computer = Computer::new();
    let session = computer.start(false, SOON);
    *computer.server.offline.lock().unwrap() = STABLE;
    let reason = FetchError::Timeout.to_string();
    assert_eq!(session.check(), Status::CheckFailed { reason });

    *computer.server.offline.lock().unwrap() = "";
    computer.server.release("1.1.0", &[8; 32]);
    let status = session.download();
    assert!(matches!(status, Status::CheckFailed { .. }), "{status:?}");
    assert_eq!(computer.server.requests(), [STABLE; 2], "not signed");

    computer.server.release("1.1.0", &KEY);
    computer.server.damage("1.1.0");
    let status = session.download();
    assert!(
        matches!(&status, Status::InstallFailed { version, .. } if version.minor == 1),
        "{status:?}"
    );
    assert_eq!(computer.next(), None);
    assert_eq!(computer.versions(), ["1.0.0"]);

    computer.server.release("1.1.0", &KEY);
    assert_eq!(session.download(), ready("1.1.0"));
}

#[test]
fn a_download_is_cancelled_and_started_again() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start(true, SOON);
    computer.server.wait_for(".pkg");
    session.updater.cancel();
    assert_eq!(session.last(), available("1.1.0"));
    assert!(session.is_quiet(), "not by itself");
    assert_eq!(computer.next(), None);
    assert_eq!(computer.versions(), ["1.0.0"]);

    *computer.server.silent.lock().unwrap() = "";
    assert_eq!(session.download(), ready("1.1.0"));
}

#[test]
fn a_cancelled_version_is_not_downloaded_by_itself_for_a_day() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let retry = Duration::from_millis(20);
    let session = computer.start(true, Timing { retry, ..SOON });
    computer.server.wait_for(".pkg");
    session.updater.cancel();
    assert_eq!(session.last(), available("1.1.0"));

    *computer.server.silent.lock().unwrap() = "";
    *computer.server.offline.lock().unwrap() = STABLE;
    let status = session.check();
    assert!(matches!(status, Status::CheckFailed { .. }), "{status:?}");
    *computer.server.offline.lock().unwrap() = "";
    eventually(|| session.updater.status() == available("1.1.0"));
    thread::sleep(MOMENT);
    assert_eq!(computer.server.downloads(), 1);

    session.updater.configure(settings(false));
    session.updater.configure(settings(true));
    eventually(|| session.updater.status() == ready("1.1.0"));
}

#[test]
fn every_cancelled_version_is_remembered() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    computer.server.release("1.2.0-preview.1", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start(true, SOON);
    computer.server.wait_for("GoodFiles-1.1.0-");
    session.updater.cancel();
    assert_eq!(session.last(), available("1.1.0"));
    session.updater.configure(preview(true));
    computer.server.wait_for("GoodFiles-1.2.0-preview.1-");
    session.updater.cancel();
    eventually(|| session.updater.status() == available("1.2.0-preview.1"));

    *computer.server.silent.lock().unwrap() = "";
    session.updater.configure(settings(true));
    eventually(|| session.updater.status() == available("1.1.0"));
    assert!(session.reports.try_iter().count() > 0 && session.is_quiet());
    assert_eq!(computer.server.downloads(), 2);
    assert_eq!(computer.next(), None);

    // Also after the user has changed their mind about the other one.
    session.updater.configure(preview(true));
    eventually(|| session.updater.status() == available("1.2.0-preview.1"));
    session.updater.download();
    eventually(|| session.updater.status() == ready("1.2.0-preview.1"));
    session.updater.configure(settings(true));
    eventually(|| session.updater.status() == available("1.1.0"));
    assert_eq!(computer.server.downloads(), 3);
}

#[test]
fn a_cancelled_version_that_is_asked_for_again_is_tried_again() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let retry = MOMENT;
    let session = computer.start(true, Timing { retry, ..SOON });
    computer.server.wait_for(".pkg");
    session.updater.cancel();
    assert_eq!(session.last(), available("1.1.0"));

    *computer.server.offline.lock().unwrap() = ".pkg";
    *computer.server.silent.lock().unwrap() = "";
    let status = session.download();
    assert!(matches!(status, Status::InstallFailed { .. }), "{status:?}");
    *computer.server.offline.lock().unwrap() = "";
    eventually(|| session.updater.status() == ready("1.1.0"));
}

#[test]
fn a_cancelled_version_is_downloaded_a_day_later() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let day = MOMENT * 2;
    let session = computer.start(true, Timing { day, ..SOON });
    computer.server.wait_for(".pkg");
    let since = Instant::now();
    session.updater.cancel();
    *computer.server.silent.lock().unwrap() = "";
    eventually(|| computer.server.downloads() == 2);
    assert!(since.elapsed() >= day);
}

#[test]
fn an_interrupted_download_goes_on_at_the_next_start() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start(true, SOON);
    computer.server.wait_for(".pkg");
    drop(session);
    // The thread ends by itself.
    eventually(|| Arc::strong_count(&computer.server) == 1);

    *computer.server.silent.lock().unwrap() = "";
    let session = computer.start(true, SOON);
    let reports = session.wait();
    assert!(
        matches!(reports[0], Status::Downloading { .. }),
        "{reports:?}"
    );
    assert_eq!(reports.last(), Some(&ready("1.1.0")));
}

#[test]
fn turning_automatic_updates_off_ends_a_download() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start(true, SOON);
    for request in [Request::Automatic, Request::Check] {
        session.updater.shared.lock().ask(request);
        session.updater.shared.wake.notify_one();
        eventually(|| matches!(session.updater.status(), Status::Downloading { .. }));
        session.updater.configure(settings(false));
        assert_eq!(session.last(), available("1.1.0"), "{request:?}");
        // Not `configure`, which asks.
        session.updater.shared.lock().settings = settings(true);
    }
}

#[test]
fn a_requested_download_does_not_depend_on_the_settings() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start(false, SOON);
    session.updater.download();
    computer.server.wait_for(".pkg");
    session.updater.configure(settings(true));
    session.updater.configure(settings(false));
    assert!(session.reports.try_iter().count() == 2 && session.is_quiet());
    *computer.server.silent.lock().unwrap() = "";
    assert_eq!(session.last(), ready("1.1.0"));
    assert!(session.is_quiet());
    assert_eq!(computer.server.requests().len(), 2, "off again");
}

#[test]
fn another_channel_is_checked_at_once() {
    let computer = Computer::new();
    let session = computer.start(false, SOON);
    session.updater.configure(preview(false));
    computer.server.wait_for("/releases?per_page=20");
}

#[test]
fn turning_automatic_updates_on_installs_what_was_found() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    let session = computer.start(false, SOON);
    assert_eq!(session.check(), available("1.1.0"));
    session.updater.configure(settings(true));
    assert_eq!(session.last(), ready("1.1.0"));
}

#[test]
fn nobody_waits_for_an_automatic_check() {
    let computer = Computer::new();
    *computer.server.silent.lock().unwrap() = STABLE;
    let session = computer.start(true, SOON);
    computer.server.wait_for(STABLE);
    session.updater.check();
    let status = session.reports.recv_timeout(LONG).unwrap();
    assert_eq!(status, Status::Checking);
    *computer.server.silent.lock().unwrap() = "";
    assert!(is_latest(&session.last()));
}

#[test]
fn a_version_that_did_not_work_is_installed_only_on_request() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    let reason = "no answer".to_owned();
    computer.store(State {
        failed: Some(Failure {
            version: "1.1.0".into(),
            reason: reason.clone(),
        }),
        ..State::new("1.0.0".into())
    });
    let failed = Status::InstallFailed {
        version: version("1.1.0"),
        reason,
    };
    let session = computer.start(true, SOON);
    assert_eq!(session.last(), failed);
    assert_eq!(computer.server.requests(), [STABLE]);
    drop(session);

    let session = computer.start(false, SOON);
    assert_eq!(session.last(), failed, "known from the start");
    assert_eq!(session.check(), available("1.1.0"));
    session.updater.configure(settings(true));
    assert_eq!(session.last(), failed);
    assert_eq!(session.check(), ready("1.1.0"));
    assert_eq!(computer.next().as_deref(), Some("1.1.0"));
}

#[test]
fn leaving_the_preview_channel_takes_a_waiting_preview_back() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    computer.server.release("1.2.0-preview.1", &KEY);
    let session = computer.start_with(preview(true), SOON);
    assert_eq!(session.last(), ready("1.2.0-preview.1"));

    session.updater.configure(settings(true));
    let reports = session.wait();
    assert_eq!(reports[0], Status::Checking, "{reports:?}");
    assert_eq!(reports.last(), Some(&ready("1.1.0")));
    assert_eq!(computer.next().as_deref(), Some("1.1.0"));
    eventually(|| computer.versions() == ["1.0.0", "1.1.0"]);

    session.updater.configure(preview(true));
    assert_eq!(session.last(), ready("1.2.0-preview.1"));

    // Without a network, too.
    *computer.server.offline.lock().unwrap() = STABLE;
    session.updater.configure(settings(true));
    let status = session.last();
    assert!(matches!(status, Status::CheckFailed { .. }), "{status:?}");
    assert_eq!(computer.next(), None);
}

#[test]
fn a_waiting_preview_is_taken_back_while_a_stable_version_is_downloaded() {
    let computer = Computer::new();
    computer.server.release("1.2.0-preview.1", &KEY);
    let session = computer.start_with(preview(true), SOON);
    assert_eq!(session.last(), ready("1.2.0-preview.1"));
    computer.server.release("1.2.0", &KEY);
    *computer.server.silent.lock().unwrap() = "GoodFiles-1.2.0-x64";
    session.updater.check();
    computer.server.wait_for("GoodFiles-1.2.0-x64");

    session.updater.configure(settings(true));
    eventually(|| computer.next().is_none());
    let status = session.updater.status();
    assert!(matches!(status, Status::Downloading { .. }), "{status:?}");
    *computer.server.silent.lock().unwrap() = "";
    eventually(|| computer.next().as_deref() == Some("1.2.0"));
    assert_eq!(computer.server.downloads(), 2, "the download went on");
}

#[test]
fn a_channel_that_was_never_checked_has_no_latest_version() {
    let (stable, preview) = (Channel::Stable, Channel::Preview);
    for (from, to, offline) in [(stable, preview, "?per_page=20"), (preview, stable, STABLE)] {
        for automatic in [true, false] {
            let [from, to] = [from, to].map(|channel| Settings { automatic, channel });
            let computer = Computer::new();
            computer.server.release("1.0.0", &KEY);
            let retry = Duration::from_millis(20);
            let session = computer.start_with(from, Timing { retry, ..SOON });
            assert!(is_latest(&session.check()));

            *computer.server.offline.lock().unwrap() = offline;
            session.updater.configure(to);
            let status = session.last();
            assert!(matches!(status, Status::CheckFailed { .. }), "{status:?}");
            if automatic {
                assert_eq!(session.last(), Status::Idle, "after the next failure");
            }
            drop(session);
            eventually(|| Arc::strong_count(&computer.server) == 1);

            let session = computer.start_with(to, SOON);
            assert!(session.is_quiet());
            assert_eq!(session.updater.status(), Status::Idle);
            drop(session);
            *computer.server.offline.lock().unwrap() = "";
            if automatic {
                let session = computer.start_with(to, SOON);
                assert!(is_latest(&session.last()), "checked at the next start");
            }
        }
    }
}

#[test]
fn leaving_the_preview_channel_changes_nothing_else() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    let trial = Some(Trial {
        previous: "1.0.0".into(),
        starts: 1,
    });
    computer.install("1.2.0-preview.1");
    computer.install("1.2.0-preview.2");
    let state = State {
        trial,
        next: Some("1.2.0-preview.2".into()),
        ..State::new("1.2.0-preview.1".into())
    };
    computer.store(state.clone());
    let session = computer.start_with(preview(true), SOON);
    assert_eq!(session.last(), ready("1.2.0-preview.2"));
    session.updater.configure(settings(true));
    assert!(is_latest(&session.last()), "does not go back to 1.1.0");
    let expected = State {
        next: None,
        ..state
    };
    assert_eq!(computer.installation.state().unwrap(), expected);

    computer.server.release("1.2.0", &KEY);
    assert_eq!(session.check(), ready("1.2.0"));
    session.updater.configure(preview(true));
    session.wait();
    // Otherwise it would come back at once.
    *computer.server.offline.lock().unwrap() = STABLE;
    session.updater.configure(settings(true));
    assert_eq!(session.last(), ready("1.2.0"), "a stable version stays");
    drop(session);
    // Its thread may still tidy up.
    eventually(|| Arc::strong_count(&computer.server) == 1);

    let repair = "1.2.0-preview.1+2";
    computer.install(repair);
    computer.store(State {
        next: Some(repair.into()),
        ..State::new("1.2.0-preview.1".into())
    });
    *computer.server.offline.lock().unwrap() = STABLE;
    let session = computer.start_with(preview(false), SOON);
    session.wait();
    session.updater.configure(settings(false));
    session.wait();
    assert_eq!(computer.next().as_deref(), Some(repair));
}

#[test]
fn leaving_the_preview_channel_ends_the_download_of_a_preview() {
    for (silent, is_requested) in [
        ("GoodFiles-1.2.0-preview.1-", false),
        ("GoodFiles-1.2.0-preview.1-", true),
        ("?per_page=20", false),
        ("?per_page=20", true),
    ] {
        let computer = Computer::new();
        computer.server.release("1.1.0", &KEY);
        computer.server.release("1.2.0-preview.1", &KEY);
        *computer.server.silent.lock().unwrap() = silent;
        let session = computer.start_with(preview(!is_requested), SOON);
        if is_requested {
            session.updater.download();
        }
        computer.server.wait_for(silent);
        session.updater.configure(settings(!is_requested));
        let expected = if is_requested { available } else { ready };
        assert_eq!(session.last(), expected("1.1.0"), "{silent}");
        let next = (!is_requested).then_some("1.1.0");
        assert_eq!(computer.next().as_deref(), next);
    }
}

#[test]
fn a_preview_does_not_wait_when_the_channel_changes_at_the_last_moment() {
    let computer = Computer::new();
    computer.server.release("1.2.0-preview.1", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start_with(preview(true), SOON);
    computer.server.wait_for(".pkg");
    let lock = fs::File::create(computer.installation.root().join("state.lock")).unwrap();
    lock.lock().unwrap();
    *computer.server.silent.lock().unwrap() = "";
    eventually(|| computer.installation.has("1.2.0-preview.1"));
    session.updater.configure(settings(true));
    drop(session);
    drop(lock);
    eventually(|| Arc::strong_count(&computer.server) == 1);
    assert_eq!(computer.next(), None);
}

/// Without anything that would take the preview back later.
#[test]
fn a_preview_does_not_wait_when_the_channel_no_longer_offers_it() {
    let computer = Computer::new();
    computer.server.release("1.2.0-preview.1", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start_with(preview(true), SOON);
    computer.server.wait_for(".pkg");
    let lock = fs::File::create(computer.installation.root().join("state.lock")).unwrap();
    lock.lock().unwrap();
    *computer.server.silent.lock().unwrap() = "";
    eventually(|| computer.installation.has("1.2.0-preview.1"));
    // Not `configure`, which asks.
    session.updater.shared.lock().settings = settings(true);
    drop(lock);
    session.last();
    assert_eq!(computer.next(), None);
}

#[test]
fn a_waiting_preview_is_taken_back_when_the_application_ends() {
    let computer = Computer::new();
    computer.server.release("1.2.0-preview.1", &KEY);
    let session = computer.start_with(preview(true), SOON);
    assert_eq!(session.last(), ready("1.2.0-preview.1"));
    // At once, so that the thread does not begin another check.
    {
        let mut inner = session.updater.shared.lock();
        inner.configure(settings(true));
        inner.stopping = true;
    }
    drop(session);
    eventually(|| Arc::strong_count(&computer.server) == 1);
    assert_eq!(computer.next(), None);
}

#[test]
fn a_waiting_preview_stays_when_the_user_returns_to_its_channel() {
    let computer = Computer::new();
    computer.server.release("1.2.0-preview.1", &KEY);
    let session = computer.start_with(preview(true), SOON);
    assert_eq!(session.last(), ready("1.2.0-preview.1"));
    // Otherwise it would come back at once.
    *computer.server.offline.lock().unwrap() = "?per_page=20";
    // Before the thread looks at it.
    let mut inner = session.updater.shared.lock();
    inner.configure(settings(true));
    inner.configure(preview(true));
    drop(inner);
    session.updater.shared.wake.notify_one();
    assert_eq!(session.last(), ready("1.2.0-preview.1"));
    assert_eq!(computer.next().as_deref(), Some("1.2.0-preview.1"));
}

#[test]
fn a_download_that_the_new_channel_also_offers_goes_on() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start(true, SOON);
    computer.server.wait_for(".pkg");
    session.updater.configure(preview(true));
    session.updater.configure(settings(true));
    session.updater.configure(preview(true));
    thread::sleep(MOMENT);
    *computer.server.silent.lock().unwrap() = "";
    eventually(|| computer.next().is_some());
    computer.server.wait_for("?per_page=20");
    assert_eq!(computer.server.downloads(), 1);
}

#[test]
fn another_channel_does_not_install_a_version_that_did_not_work() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    computer.store(State {
        failed: Some(Failure {
            version: "1.1.0".into(),
            reason: String::new(),
        }),
        ..State::new("1.0.0".into())
    });
    let session = computer.start(true, SOON);
    let failed = session.last();
    assert!(matches!(failed, Status::InstallFailed { .. }), "{failed:?}");
    session.updater.configure(preview(true));
    assert_eq!(session.wait(), [Status::Checking, failed]);
    assert_eq!(computer.next(), None);
}

#[test]
fn a_download_that_keeps_failing_does_not_start_again_with_the_application() {
    let computer = Computer::new();
    let timing = || Timing {
        day: NAP * 24,
        ..SOON
    };
    computer.server.release("1.1.0", &KEY);
    computer.server.damage("1.1.0");
    for _ in 0..3 {
        let session = computer.start(true, timing());
        eventually(|| computer.server.downloads() == 1);
        // The failure is stored before the last status.
        eventually(|| session.updater.status() == Status::Idle);
        thread::sleep(MOMENT);
    }
    assert_eq!(computer.server.downloads(), 1);

    // As if the last check was so many hours ago. The second failure doubles the wait.
    let file = computer.installation.root().join("update-check.json");
    let earlier = |hours: u32| {
        let mut last = computer.last_check();
        last.time = last.time.map(|time| time - NAP * hours);
        fs::write(&file, serde_json::to_vec(&last).unwrap()).unwrap();
    };
    earlier(1);
    let session = computer.start(true, timing());
    eventually(|| computer.server.downloads() == 2);
    session.last();
    drop(session);
    earlier(1);
    let session = computer.start(true, timing());
    thread::sleep(MOMENT);
    assert_eq!(computer.server.downloads(), 2);
    drop(session);

    // Another version has not failed yet.
    computer.server.release("1.1.1", &KEY);
    *computer.server.silent.lock().unwrap() = "GoodFiles-1.1.1-";
    earlier(1);
    let session = computer.start(true, timing());
    computer.server.wait_for("GoodFiles-1.1.1-");
    drop(session);
    eventually(|| Arc::strong_count(&computer.server) == 1);
    *computer.server.silent.lock().unwrap() = "";
    assert_eq!(computer.start(true, timing()).last(), ready("1.1.1"));
}

#[test]
fn a_retry_waits_from_the_end_of_the_failed_download() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    computer.server.damage("1.1.0");
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start(true, SOON);
    computer.server.wait_for(".pkg");
    let end = SystemTime::now();
    *computer.server.silent.lock().unwrap() = "";
    assert_eq!(session.last(), Status::Idle);
    assert!(computer.last_check().time >= Some(end));
}

/// Another name for the old file still leads to the old content afterwards.
#[test]
fn the_last_check_is_replaced_as_a_whole() {
    let computer = Computer::new();
    let session = computer.start(false, SOON);
    session.check();
    let file = computer.installation.root().join("update-check.json");
    let old = computer.installation.root().join("old.json");
    fs::hard_link(&file, &old).unwrap();
    let content = fs::read(&file).unwrap();
    session.check();
    assert_ne!(fs::read(&file).unwrap(), content);
    assert_eq!(fs::read(&old).unwrap(), content);
}

#[test]
fn a_failed_check_leaves_what_is_ready() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    let session = computer.start(false, SOON);
    assert_eq!(session.download(), ready("1.1.0"));
    *computer.server.offline.lock().unwrap() = "";
    computer.server.release("1.2.0", &KEY);
    computer.server.damage("1.2.0");
    assert_eq!(session.download(), ready("1.1.0"));
    *computer.server.offline.lock().unwrap() = STABLE;
    assert_eq!(session.check(), ready("1.1.0"));
}

#[test]
fn a_check_that_waits_survives_the_end_of_the_download() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start(true, SOON);
    computer.server.wait_for(".pkg");
    session.updater.configure(preview(true));
    session.updater.cancel();
    assert_eq!(session.last(), available("1.1.0"), "not downloaded again");
    computer.server.wait_for("?per_page=20");
    assert!(session.is_quiet());
    assert_eq!(computer.server.downloads(), 1);

    *computer.server.silent.lock().unwrap() = "";
    computer.server.release("1.2.0-preview.1", &KEY);
    assert_eq!(session.check(), ready("1.2.0-preview.1"));
}

#[test]
fn a_version_that_waits_for_its_download_is_shown_when_updates_are_no_longer_automatic() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.offline.lock().unwrap() = ".pkg";
    let session = computer.start(true, SOON);
    session.wait();
    session.updater.configure(settings(false));
    assert_eq!(session.last(), available("1.1.0"));
    assert_eq!(computer.server.downloads(), 1);
}

#[test]
fn the_start_of_the_application_comes_first() {
    let computer = Computer::new();
    let start = MOMENT * 2;
    let since = Instant::now();
    let _session = computer.start(true, Timing { start, ..SOON });
    computer.server.wait_for(STABLE);
    assert!(computer.server.requests.lock().unwrap()[0].1 - since >= start);
}

#[test]
fn a_release_has_a_limited_length() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    let mut files = computer.server.files.lock().unwrap();
    files.get_mut(STABLE).unwrap().resize((1 << 20) + 1, b' ');
    drop(files);
    let reason = FetchError::Unexpected("too long").to_string();
    let session = computer.start(false, SOON);
    assert_eq!(session.check(), Status::CheckFailed { reason });
}

/// Whoever waits for a lock would otherwise wait for a thread that nobody lets run. That the
/// lock of the window is never taken there is checked in all tests, see [`Shared::lock`].
#[test]
fn only_an_automatic_preparation_runs_in_the_background() {
    if !priority::is_supported() {
        return;
    }
    for automatic in [true, false] {
        let computer = Computer::new();
        computer.server.release("1.1.0", &KEY);
        let (sender, reports) = channel();
        let setup = Setup {
            installation: Some(computer.installation.clone()),
            keys: vec![PublicKey::of(&KEY)],
            data: computer.installation.root().into(),
            settings: settings(automatic),
        };
        let updater = Updater::with(SOON, setup, computer.server.clone(), move |status| {
            let _ = sender.send((status.clone(), priority::is_background()));
        });
        let updater = updater.unwrap();
        if !automatic {
            updater.download();
        }
        loop {
            let (status, is_background) = reports.recv_timeout(LONG).unwrap();
            assert!(!is_background, "{status:?}");
            if status == ready("1.1.0") {
                break;
            }
        }
        let modes = computer.server.modes.lock().unwrap().clone();
        assert_eq!(modes, [false, automatic], "the release, the package");
    }
}

#[test]
fn a_download_that_the_user_asks_for_meanwhile_leaves_the_background() {
    if !priority::is_supported() {
        return;
    }
    for is_asked in [false, true] {
        let computer = Computer::new();
        computer.server.release("1.1.0", &KEY);
        *computer.server.silent.lock().unwrap() = ".pkg";
        let session = computer.start(true, SOON);
        computer.server.wait_for(".pkg");
        if is_asked {
            session.updater.download();
        }
        *computer.server.silent.lock().unwrap() = "";
        eventually(|| session.updater.status() == ready("1.1.0"));
        let last = *computer.server.last_mode.lock().unwrap();
        assert_eq!(last, Some(!is_asked));
        assert_eq!(computer.server.downloads(), 1, "the same download");
    }
}

/// Changes the state while version 1.1.0 is being downloaded.
fn changed_meanwhile(change: impl FnOnce(&Computer)) -> (Computer, Status) {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start(true, SOON);
    computer.server.wait_for(".pkg");
    change(&computer);
    *computer.server.silent.lock().unwrap() = "";
    let status = session.last();
    (computer, status)
}

#[test]
fn the_state_may_change_during_a_download() {
    let (computer, status) = changed_meanwhile(|computer| {
        computer.install("1.2.0");
        computer.store(State::new("1.2.0".into()));
    });
    assert!(is_latest(&status), "{status:?}");
    assert_eq!(computer.next(), None, "older than the current one");

    let (computer, status) = changed_meanwhile(|computer| {
        computer.install("1.2.0");
        computer.store(State {
            next: Some("1.2.0".into()),
            ..State::new("1.0.0".into())
        });
    });
    assert_eq!(status, ready("1.2.0"));
    assert_eq!(computer.next().as_deref(), Some("1.2.0"));

    let trial = Some(Trial {
        previous: "1.0.0".into(),
        starts: 1,
    });
    let (computer, status) = changed_meanwhile(|computer| {
        computer.install("1.0.5");
        computer.store(State {
            trial: trial.clone(),
            ..State::new("1.0.5".into())
        });
    });
    assert_eq!(status, ready("1.1.0"));
    let state = computer.installation.state().unwrap();
    assert_eq!((state.current.as_str(), state.trial), ("1.0.5", trial));

    let (computer, status) = changed_meanwhile(|computer| {
        computer.store(State {
            failed: Some(Failure {
                version: "1.1.0".into(),
                reason: String::new(),
            }),
            ..State::new("1.0.0".into())
        });
    });
    assert!(matches!(status, Status::InstallFailed { .. }), "{status:?}");
    assert_eq!(computer.next(), None);
}

#[test]
fn development_builds_check_nothing() {
    let server = Arc::new(Server::default());
    let setup = Setup {
        installation: None,
        keys: Vec::new(),
        data: PathBuf::new(),
        settings: settings(true),
    };
    let updater = Updater::with(SOON, setup, server.clone(), |status| {
        panic!("{status:?}");
    })
    .unwrap();
    updater.check();
    thread::sleep(MOMENT);
    assert_eq!(updater.status(), Status::Idle);
    assert_eq!(server.requests(), [""; 0]);

    // Nothing takes requests here, so this looks at the wait itself.
    updater.shared.lock().asked = None;
    let next = |clock, wait| {
        let since = Instant::now();
        let request = updater.shared.next(Moment(clock, since), wait);
        assert_eq!(request, Some(Request::Automatic));
        since.elapsed()
    };
    let now = SystemTime::now();
    assert!(next(now + NAP, MOMENT) >= MOMENT, "the clock was set back");
    assert!(next(now - NAP, NAP) < LONG, "the computer was asleep");
}

/// A folder in place of the lock is refused in the same way as a folder of the administrator.
#[cfg(windows)]
#[test]
fn an_installation_of_the_administrator_is_left_alone() {
    let computer = Computer::new();
    let lock = computer.installation.root().join("state.lock");
    fs::remove_file(&lock).unwrap();
    fs::create_dir(&lock).unwrap();
    let session = computer.start(true, SOON);
    assert_eq!(session.last(), Status::Managed);
    session.updater.check();
    assert!(session.is_quiet());
    assert_eq!(computer.server.requests(), [""; 0]);
}
