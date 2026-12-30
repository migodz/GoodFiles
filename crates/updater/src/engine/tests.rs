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
    /// Until it changes, requests whose address ends like this wait or fail.
    silent: Mutex<&'static str>,
    offline: Mutex<&'static str>,
    requests: Mutex<Vec<(String, Instant)>>,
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
        files.insert(STABLE.into(), envelope);
        files.insert(feed::package_address(&version(name)), package);
    }

    fn requests(&self) -> Vec<String> {
        let requests = self.requests.lock().unwrap();
        requests.iter().map(|(url, _)| url.clone()).collect()
    }

    fn wait_for(&self, end: &str) {
        eventually(|| self.requests().iter().any(|url| url.ends_with(end)));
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
        let applies = |to: &Mutex<&'static str>| {
            let end = *to.lock().unwrap();
            !end.is_empty() && url.ends_with(end)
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
    fn get(&self, url: &str, _: usize) -> Result<Vec<u8>, FetchError> {
        self.answer(url)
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
        Ok(Box::new(io::Cursor::new(part)))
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
        let (sender, reports) = channel();
        let setup = Setup {
            installation: Some(self.installation.clone()),
            keys: vec![PublicKey::of(&KEY)],
            data: self.installation.root().into(),
            settings: settings(automatic),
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
        offered: None,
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
    eventually(|| session.updater.status() == available("1.1.0"));
    *computer.server.offline.lock().unwrap() = "";
    session.wait();
    assert_eq!(session.last(), ready("1.1.0"));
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
    let address = feed::package_address(&version("1.1.0"));
    let mut files = computer.server.files.lock().unwrap();
    files.get_mut(&address).unwrap()[1000] ^= 1;
    drop(files);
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
    assert_eq!(session.last(), available("1.1.0"));
    assert_eq!(session.last(), ready("1.1.0"));
}

#[test]
fn turning_automatic_updates_off_ends_a_download() {
    let computer = Computer::new();
    computer.server.release("1.1.0", &KEY);
    *computer.server.silent.lock().unwrap() = ".pkg";
    let session = computer.start(true, SOON);
    for request in [Request::Automatic, Request::Check] {
        session.updater.shared.ask(request);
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
    session.updater.configure(Settings {
        automatic: false,
        channel: Channel::Preview,
    });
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
    let later = SystemTime::now() + NAP;
    let due = updater.shared.next(later, NAP);
    assert_eq!(due, Some(Request::Automatic), "the clock was set back");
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
