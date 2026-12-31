use super::*;
use gf_contracts::app::UpdateStatus as Shown;
use gf_contracts::settings::{ResetSettings, SetSettings, SettingsKeys, SettingsMap};
use gf_install::{ARCHITECTURE, PROGRAM, PublicKey, Release, Source, State};
use gf_runtime::{Runtime, Sink, WindowId, WindowTask};
use gf_updater::{FetchError, Setup, Transport, Web};
use semver::Version;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

const KEY: [u8; 32] = [7; 32];
const STABLE: &str = "/releases/latest/download/release.json";
const PREVIEW: &str = "/releases?per_page=20";

/// What GitHub has, and what was asked of it.
#[derive(Default)]
struct Server {
    release: Option<Vec<u8>>,
    requests: Mutex<Vec<String>>,
}

impl Server {
    fn has_seen(&self, end: &str) -> bool {
        let requests = self.requests.lock().unwrap();
        requests.iter().any(|url| url.ends_with(end))
    }

    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

struct Connection(Arc<Server>);

impl Transport for Connection {
    fn connect<'a>(
        &self,
        _cancelled: &'a (dyn Fn() -> bool + Sync),
    ) -> std::result::Result<Box<dyn Web + 'a>, FetchError> {
        Ok(Box::new(Self(self.0.clone())))
    }
}

impl Web for Connection {
    fn get(&self, url: &str, _limit: usize) -> std::result::Result<Vec<u8>, FetchError> {
        self.0.requests.lock().unwrap().push(url.into());
        self.0.release.clone().ok_or(FetchError::Server(404))
    }

    fn source(&self, _url: &str) -> Box<dyn Source + '_> {
        Box::new(NoPackage)
    }
}

/// The installed version has all files already.
struct NoPackage;

impl Source for NoPackage {
    fn read(&mut self, _: u64, _: u64) -> std::io::Result<Box<dyn std::io::Read + '_>> {
        panic!("nothing is to be downloaded");
    }
}

#[derive(Default)]
struct Events(Mutex<Vec<Shown>>);

impl Sink for Events {
    fn event(&self, to: Option<WindowId>, name: &'static str, data: Value) {
        if name == "app.updateStatusChanged" {
            assert_eq!(to, None, "every window shows it");
            let status = serde_json::from_value(data).unwrap();
            self.0.lock().unwrap().push(status);
        }
    }
    fn frame(&self, _to: WindowId, _bytes: Vec<u8>) {}
    fn run(&self, _on: WindowId, _task: WindowTask) {}
}

#[derive(Clone, Default)]
struct App {
    is_busy: Arc<AtomicBool>,
    /// A file operation begins at the last moment.
    refuses: Arc<AtomicBool>,
    quits: Arc<AtomicU32>,
}

impl Host for App {
    fn is_busy(&self) -> bool {
        self.is_busy.load(Ordering::Relaxed)
    }
    fn quit(&self) -> bool {
        self.quits.fetch_add(1, Ordering::Relaxed);
        !self.refuses.load(Ordering::Relaxed)
    }
}

/// An installation of version 1.0.0, removed at the end.
struct Computer {
    installation: Installation,
    server: Arc<Server>,
    app: App,
}

struct Session {
    runtime: Runtime,
    updates: Updates,
    events: Arc<Events>,
    starts: Arc<AtomicU32>,
}

impl Computer {
    fn new(server: Server) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("gf-app-update-{}-{count}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        let installation = Installation::at(root);
        fs::create_dir_all(installation.version("1.0.0")).unwrap();
        fs::write(installation.program("1.0.0"), "program").unwrap();
        let release = installation.version("1.0.0").join("release.json");
        fs::write(release, envelope("1.0.0")).unwrap();
        installation.set(&State::new("1.0.0".into())).unwrap();
        Self {
            installation,
            server: Arc::new(server),
            app: App::default(),
        }
    }

    /// Version 1.1.0 waits for the next start.
    fn with_update() -> Self {
        let computer = Self::new(Server::default());
        let installation = &computer.installation;
        fs::create_dir_all(installation.version("1.1.0")).unwrap();
        fs::write(installation.program("1.1.0"), "program").unwrap();
        let state = State {
            next: Some("1.1.0".into()),
            ..State::new("1.0.0".into())
        };
        installation.set(&state).unwrap();
        computer
    }

    fn settings(&self) -> PathBuf {
        self.installation.root().join("settings.json")
    }

    fn start(&self) -> Session {
        let (installation, server) = (self.installation.clone(), self.server.clone());
        let starts = Arc::new(AtomicU32::new(0));
        let count = starts.clone();
        let start = move |settings, report| {
            count.fetch_add(1, Ordering::Relaxed);
            let setup = Setup {
                installation: Some(installation.clone()),
                keys: vec![PublicKey::of(&KEY)],
                data: installation.root().into(),
                settings,
            };
            let updater = Updater::start(setup, Connection(server.clone()), report);
            Some(Engine {
                installation: installation.clone(),
                updater: updater.unwrap(),
            })
        };
        self.start_with(starts, Box::new(start))
    }

    fn start_with(&self, starts: Arc<AtomicU32>, start: Start) -> Session {
        let updates = Updates::with(self.app.clone(), start);
        let events = Arc::new(Events::default());
        let runtime = Builder::new()
            .module(gf_settings::Settings::new(self.settings()))
            .module(updates.clone())
            .build(events.clone());
        Session {
            runtime,
            updates,
            events,
            starts,
        }
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.installation.root());
    }
}

impl Session {
    fn begin(&self) {
        self.updates.begin(self.runtime.context());
    }

    fn call<C: gf_contracts::Command<Params = Empty>>(&self) -> Result<C::Result> {
        self.runtime.context().call::<C>(Empty {})
    }

    fn status(&self) -> Shown {
        self.call::<GetUpdateStatus>().unwrap()
    }

    fn set(&self, key: &str, value: Value) {
        let values = [(key.to_owned(), value)].into();
        let context = self.runtime.context();
        context.call::<SetSettings>(SettingsMap { values }).unwrap();
    }
}

fn envelope(version: &str) -> Vec<u8> {
    let manifest = json!({
        "version": version,
        "architecture": ARCHITECTURE,
        "files": [{
            "path": PROGRAM,
            "size": 7,
            "sha256": "1310ca2c8932dbd118668bd97442558a3e1f546b5e15c69699dfbd6024f548d8",
            "offset": 0,
            "packed": 1,
        }],
    });
    Release::sign(&manifest.to_string(), &KEY).unwrap()
}

fn eventually(condition: impl Fn() -> bool) {
    let since = Instant::now();
    while !condition() {
        assert!(since.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn error<T: std::fmt::Debug>(result: Result<T>) -> ErrorCode {
    result.unwrap_err().code
}

fn ready() -> Shown {
    Shown::Ready {
        version: "1.1.0".into(),
    }
}

#[test]
fn every_status_has_its_counterpart() {
    let version = Version::new(1, 2, 0);
    let text = || "1.2.0".to_owned();
    let reason = || "secret".to_owned();
    let checked = UNIX_EPOCH + Duration::from_millis(1_234_567);
    for (status, expected) in [
        (Status::Idle, Shown::Idle),
        (Status::Checking, Shown::Checking),
        (
            Status::Latest { checked },
            Shown::Latest {
                checked_ms: 1_234_567,
            },
        ),
        (
            Status::Available {
                version: version.clone(),
            },
            Shown::Available { version: text() },
        ),
        (
            Status::Downloading {
                version: version.clone(),
                percent: 42,
            },
            Shown::Downloading {
                version: text(),
                percent: 42,
            },
        ),
        (
            Status::Ready {
                version: version.clone(),
            },
            Shown::Ready { version: text() },
        ),
        (Status::CheckFailed { reason: reason() }, Shown::CheckFailed),
        (
            Status::InstallFailed {
                version,
                reason: reason(),
            },
            Shown::InstallFailed { version: text() },
        ),
        (Status::Managed, Shown::Managed),
    ] {
        assert_eq!(shown(&status), expected);
    }
}

#[test]
fn values_that_differ_from_the_defaults_count() {
    let of = |values: Value| settings_of(&serde_json::from_value(values).unwrap());
    let expected = |automatic, channel| Settings { automatic, channel };
    let default = expected(true, Channel::Stable);
    assert_eq!(of(json!({})), default);
    let changed = json!({ "settings.autoUpdate": false, "settings.updateChannel": "preview" });
    assert_eq!(of(changed), expected(false, Channel::Preview));
    let broken = json!({ "settings.autoUpdate": "no", "settings.updateChannel": 1 });
    assert_eq!(of(broken), default);
}

/// The tests are such a copy themselves: they do not run in an installation.
#[test]
fn a_copy_that_is_not_installed_is_not_updated() {
    let computer = Computer::new(Server::default());
    #[cfg(windows)]
    let start = super::start;
    #[cfg(not(windows))]
    let start = |_, _| None;
    let session = computer.start_with(Arc::default(), Box::new(start));
    for _ in 0..2 {
        assert_eq!(session.status(), Shown::Idle);
        let unavailable = ErrorCode::Unavailable;
        assert_eq!(error(session.call::<CheckForUpdate>()), unavailable);
        assert_eq!(error(session.call::<DownloadUpdate>()), unavailable);
        let install = session.call::<InstallUpdate>();
        assert_eq!(error(install), ErrorCode::NotFound);
        session.set(CHANNEL, "preview".into());
        session.begin();
    }
    assert!(session.events.0.lock().unwrap().is_empty());
    assert_eq!(computer.app.quits.load(Ordering::Relaxed), 0);
}

#[test]
fn nothing_starts_before_the_first_window_has_appeared() {
    let computer = Computer::with_update();
    let session = computer.start();
    assert_eq!(session.status(), Shown::Idle);
    session.set(CHANNEL, "preview".into());
    assert_eq!(error(session.call::<InstallUpdate>()), ErrorCode::NotFound);
    assert!(!session.updates.has_begun());
    assert_eq!(session.starts.load(Ordering::Relaxed), 0);

    session.begin();
    session.begin();
    assert_eq!(session.starts.load(Ordering::Relaxed), 1);
    eventually(|| *session.events.0.lock().unwrap() == [ready()]);
    assert_eq!(session.status(), ready());
    assert_eq!(computer.server.count(), 0, "not for the first minute");
}

#[test]
fn an_update_is_checked_and_downloaded_on_request() {
    let computer = Computer::new(Server {
        release: Some(envelope("1.1.0")),
        ..Server::default()
    });
    let session = computer.start();
    session.set(AUTOMATIC, false.into());
    // Before the window has appeared, but the person has asked for it.
    session.call::<CheckForUpdate>().unwrap();
    let version = || "1.1.0".to_owned();
    let available = Shown::Available { version: version() };
    eventually(|| session.status() == available);
    assert_eq!(error(session.call::<InstallUpdate>()), ErrorCode::NotFound);
    session.call::<DownloadUpdate>().unwrap();
    eventually(|| session.status() == ready());
    eventually(|| session.events.0.lock().unwrap().last() == Some(&ready()));
    let events = session.events.0.lock().unwrap();
    assert_eq!(events[..2], [Shown::Checking, available]);
    let next = computer.installation.state().unwrap().next;
    assert_eq!(next, Some(version()));
}

#[test]
fn the_time_of_a_check_is_shown() {
    let computer = Computer::new(Server::default());
    let session = computer.start();
    let now = || {
        shown(&Status::Latest {
            checked: SystemTime::now(),
        })
    };
    let before = now();
    session.call::<CheckForUpdate>().unwrap();
    eventually(|| matches!(session.status(), Shown::Latest { .. }));
    let time = |status: &Shown| match status {
        Shown::Latest { checked_ms } => *checked_ms,
        _ => panic!("{status:?}"),
    };
    let checked = time(&session.status());
    assert!((time(&before)..=time(&now())).contains(&checked));
}

#[test]
fn stored_settings_apply_from_the_start() {
    let computer = Computer::new(Server::default());
    let session = computer.start();
    session.set(CHANNEL, "preview".into());
    session.set(AUTOMATIC, false.into());
    session.call::<CheckForUpdate>().unwrap();
    eventually(|| computer.server.has_seen(PREVIEW));
    assert!(!computer.server.has_seen(STABLE));
}

#[test]
fn changed_settings_apply_at_once() {
    let computer = Computer::new(Server::default());
    let session = computer.start();
    session.begin();
    session.set("settings.theme", "dark".into());
    session.set(CHANNEL, "preview".into());
    eventually(|| computer.server.has_seen(PREVIEW));
    assert!(!computer.server.has_seen(STABLE), "no other setting counts");
    let keys = vec![CHANNEL.to_owned()];
    let context = session.runtime.context();
    context
        .call::<ResetSettings>(SettingsKeys { keys })
        .unwrap();
    eventually(|| computer.server.has_seen(STABLE));
    eventually(|| matches!(session.status(), Shown::Latest { .. }));

    // Turning them on again checks at once.
    session.set(AUTOMATIC, false.into());
    let before = computer.server.count();
    session.set(AUTOMATIC, true.into());
    eventually(|| computer.server.count() == before + 1);
}

/// Starts, but does nothing: it is a copy of these tests, which do not know the argument.
fn put_launcher(computer: &Computer) {
    fs::copy(
        std::env::current_exe().unwrap(),
        computer.installation.launcher(),
    )
    .unwrap();
}

#[test]
fn an_update_is_not_installed_during_file_operations() {
    let computer = Computer::with_update();
    put_launcher(&computer);
    let session = computer.start();
    session.begin();
    eventually(|| session.status() == ready());
    let quits = || computer.app.quits.load(Ordering::Relaxed);

    computer.app.is_busy.store(true, Ordering::Relaxed);
    assert_eq!(error(session.call::<InstallUpdate>()), ErrorCode::InUse);
    assert_eq!(quits(), 0);
    computer.app.is_busy.store(false, Ordering::Relaxed);
    computer.app.refuses.store(true, Ordering::Relaxed);
    assert_eq!(error(session.call::<InstallUpdate>()), ErrorCode::InUse);
    assert_eq!(quits(), 1);

    computer.app.refuses.store(false, Ordering::Relaxed);
    session.call::<InstallUpdate>().unwrap();
    session.call::<InstallUpdate>().unwrap();
    assert_eq!(quits(), 2, "a second click changes nothing");
    assert_eq!(session.status(), ready());
}

#[test]
fn the_application_goes_on_when_the_launcher_does_not_start() {
    let computer = Computer::with_update();
    let session = computer.start();
    session.begin();
    eventually(|| session.status() == ready());
    let error = session.call::<InstallUpdate>().unwrap_err();
    assert_eq!(error.code, ErrorCode::Corrupt);
    assert!(error.path.unwrap().ends_with(PROGRAM));
    assert_eq!(computer.app.quits.load(Ordering::Relaxed), 0);
}

/// Windows starts no scripts, and there is no other small program at hand.
#[cfg(unix)]
#[test]
fn the_launcher_waits_for_the_end_and_goes_with_a_refusal() {
    use std::os::unix::fs::PermissionsExt;
    let computer = Computer::with_update();
    let launcher = computer.installation.launcher();
    let script = "#!/bin/sh\nsleep 0.3\necho \"$@\" > \"$0.args\"\n";
    fs::write(&launcher, script).unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
    let args = launcher.with_extension("args");
    let session = computer.start();
    session.begin();
    eventually(|| session.status() == ready());

    computer.app.refuses.store(true, Ordering::Relaxed);
    assert_eq!(error(session.call::<InstallUpdate>()), ErrorCode::InUse);
    std::thread::sleep(Duration::from_millis(600));
    assert!(!args.exists());
    computer.app.refuses.store(false, Ordering::Relaxed);
    session.call::<InstallUpdate>().unwrap();
    eventually(|| fs::read_to_string(&args).is_ok_and(|args| args == "--after-exit\n"));
}
