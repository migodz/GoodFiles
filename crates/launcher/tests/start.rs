//! Installs this program as the application, in versions that work and versions that do not.

// Clippy recognises tests by `#[test]`, which a program with its own `main` does not have.
#![allow(clippy::unwrap_used, clippy::panic)]

use gf_install::{ARCHITECTURE, Installation, PROGRAM, Release, State, Trial};
use gf_launcher::{AFTER_EXIT, Patience};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PATIENCE: Patience = Patience {
    first_start: Duration::from_secs(3),
    exit: Duration::from_secs(10),
};
/// Longer than anything here takes on a slow computer.
const LONG: Duration = Duration::from_secs(20);

/// What a version does; written into its folder.
const WORKS: &str = "works";
const FAILS: &str = "fails";
const HANGS: &str = "hangs";
const CLOSES: &str = "closes";
/// Notes when it began.
const TIMED: &str = "timed";
/// Reports that it works and stays open while the file `open` exists.
const STAYS: &str = "stays";
/// Keeps the state from being stored, then fails, or stays open while the file `open` exists.
const BLOCKS: &str = "blocks";
/// Reports that it works when the launcher has just given up.
const LATE: &str = "late";
/// Leaves a second process open and fails.
const LEAVES: &str = "leaves";
/// Stays open without a report.
const SILENT: &str = "silent";

type Test = fn(&Folder);

fn main() -> ExitCode {
    let program = std::env::current_exe().unwrap();
    if program.file_name().is_some_and(|name| name == PROGRAM) {
        return application(program.parent().unwrap());
    }
    let tests: [(&str, Test); 31] = [
        ("a known version starts with all arguments", known),
        ("an update that works stays", update_works),
        ("an update that fails is taken back", update_fails),
        ("an update that hangs is taken back", update_hangs),
        ("an update that cannot run is taken back", update_cannot_run),
        ("an update closed early is tried again", update_closed),
        (
            "an update waits while the application runs",
            application_runs,
        ),
        ("a restart waits for the application to close", restart),
        ("a missing version is replaced", missing),
        ("a damaged version is replaced", damaged),
        ("every damaged version is tried once", all_damaged),
        (
            "a damaged version while nothing can be stored",
            damaged_unwritable,
        ),
        ("a version that failed is not chosen again", failed_before),
        ("a program in use for a moment starts", scanned),
        ("a state that cannot be read", unreadable),
        (
            "an unreadable state changes nothing for long",
            unreadable_once,
        ),
        ("an update waits while no launcher can lead", no_turn),
        ("the version that runs gets the arguments", old_version_runs),
        ("a silent version gets the arguments", silent_version_runs),
        ("an update that fails leaves a process", remains),
        ("a version on trial that is scanned", scanned_trial),
        ("an answer in the last moment counts", late_answer),
        ("an update waits while nothing can be stored", unwritable),
        (
            "a failed update that cannot be recorded",
            unwritable_failure,
        ),
        (
            "a silent update that cannot be recorded",
            unwritable_silence,
        ),
        ("a second start waits for the outcome", second_start),
        ("many starts at a time install once", many_starts),
        ("a version in use is not removed", in_use),
        ("a version being scanned does not run", scanned_update),
        ("nothing to start is an error", nothing),
        ("the program itself takes little time", real_launcher),
    ];
    for (index, (name, test)) in tests.into_iter().enumerate() {
        test(&Folder::new(index));
        println!("ok: {name}");
    }
    ExitCode::SUCCESS
}

fn now() -> u128 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap().as_micros()
}

/// Runs as the application. Appends its version and arguments to `started`.
fn application(folder: &Path) -> ExitCode {
    let root = folder.parent().unwrap().parent().unwrap();
    let version = folder.file_name().unwrap().to_str().unwrap();
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string().unwrap())
        .collect();
    let stay = || {
        while root.join("open").exists() {
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    if args.first().is_some_and(|first| first == LEAVES) {
        stay();
        return ExitCode::SUCCESS;
    }
    let mut started = OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("started"))
        .unwrap();
    let line = format!("{version} {}\n", args.join("|"));
    started.write_all(line.as_bytes()).unwrap();
    drop(started);
    match fs::read_to_string(folder.join("behaviour"))
        .unwrap()
        .as_str()
    {
        // Tests look at the state; some keep it from being stored.
        WORKS => drop(gf_install::confirm_start()),
        FAILS => return ExitCode::FAILURE,
        HANGS => std::thread::sleep(LONG),
        CLOSES => {}
        TIMED => fs::write(root.join("began"), now().to_string()).unwrap(),
        STAYS => {
            let _ = gf_install::confirm_start();
            stay();
        }
        SILENT => stay(),
        LEAVES => {
            // Outlives this process on purpose.
            #[allow(clippy::zombie_processes)]
            Command::new(std::env::current_exe().unwrap())
                .arg(LEAVES)
                .spawn()
                .unwrap();
            return ExitCode::FAILURE;
        }
        LATE => {
            Installation::at(root)
                .change(|state| {
                    // Meanwhile the launcher waits to take this version back.
                    std::thread::sleep(PATIENCE.first_start + Duration::from_secs(1));
                    state.confirm();
                })
                .unwrap();
            stay();
        }
        BLOCKS => {
            fs::create_dir(root.join("state.new")).unwrap();
            if !root.join("open").exists() {
                return ExitCode::FAILURE;
            }
            stay();
        }
        other => panic!("{other}"),
    }
    ExitCode::SUCCESS
}

struct Folder {
    installation: Installation,
}

impl Folder {
    fn new(test: usize) -> Self {
        let root = std::env::temp_dir().join(format!("gf-launcher-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        Self {
            installation: Installation::at(root),
        }
    }

    fn add(&self, version: &str, behaviour: &str) {
        fs::create_dir_all(self.installation.version(version)).unwrap();
        let program = self.installation.program(version);
        fs::copy(std::env::current_exe().unwrap(), program).unwrap();
        let file = self.installation.version(version).join("behaviour");
        fs::write(file, behaviour).unwrap();
        // Shows that the folder belongs to the application, so that it can be removed.
        let hash = "0".repeat(64);
        let manifest = format!(
            r#"{{"version":"{version}","architecture":"{ARCHITECTURE}","files":[
                {{"path":"{PROGRAM}","size":1,"sha256":"{hash}","offset":0,"packed":1}}]}}"#
        );
        let release = Release::sign(&manifest, &[1; 32]).unwrap();
        fs::write(
            self.installation.version(version).join("release.json"),
            release,
        )
        .unwrap();
    }

    fn set(&self, current: &str, next: Option<&str>) {
        let state = State {
            next: next.map(Into::into),
            ..State::new(current.into())
        };
        self.installation.set(&state).unwrap();
    }

    fn start(&self, args: &[&str]) -> std::io::Result<()> {
        let args = args.iter().map(OsString::from);
        gf_launcher::start(&self.installation, args, PATIENCE)
    }

    fn state(&self) -> State {
        self.installation.state().unwrap()
    }

    /// Waits until this many versions have started, because the launcher does not.
    fn started(&self, count: usize) -> Vec<String> {
        let since = Instant::now();
        loop {
            let text = fs::read_to_string(self.file("started")).unwrap_or_default();
            let lines: Vec<_> = text.lines().map(str::to_owned).collect();
            if lines.len() >= count {
                assert_eq!(lines.len(), count, "{lines:?}");
                return lines;
            }
            assert!(since.elapsed() < LONG, "only {lines:?} started");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Lets the versions that stay open end, and waits for this one.
    fn close(&self, version: &str) {
        fs::remove_file(self.file("open")).unwrap();
        let since = Instant::now();
        while self.installation.runs(version) {
            assert!(since.elapsed() < LONG, "{version} still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.installation.root().join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // The program that was started last may still be closing.
        let since = Instant::now();
        while fs::remove_dir_all(self.installation.root()).is_err() && since.elapsed() < LONG {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn known(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.set("1.0.0", None);
    folder.start(&["D:\\我的 文件", "--x", "\"a\" \\"]).unwrap();
    assert_eq!(folder.started(1), ["1.0.0 D:\\我的 文件|--x|\"a\" \\"]);
}

fn update_works(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", WORKS);
    folder.set("1.0.0", Some("1.1.0"));
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(1), ["1.1.0 x"]);
    assert_eq!(folder.state(), State::new("1.1.0".into()));
}

fn taken_back(folder: &Folder) {
    assert_eq!(folder.state().current, "1.0.0");
    assert_eq!(folder.state().failed.unwrap().version, "1.1.0");
    assert_eq!(folder.state().trial, None);
}

fn update_fails(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", FAILS);
    folder.set("1.0.0", Some("1.1.0"));
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(2), ["1.1.0 x", "1.0.0 x"]);
    taken_back(folder);
}

fn update_hangs(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", HANGS);
    folder.set("1.0.0", Some("1.1.0"));
    let since = Instant::now();
    folder.start(&[]).unwrap();
    assert!(since.elapsed() >= PATIENCE.first_start);
    assert_eq!(folder.started(2), ["1.1.0 ", "1.0.0 "]);
    assert!(!folder.installation.runs("1.1.0"));
    taken_back(folder);
}

fn update_cannot_run(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", WORKS);
    fs::write(folder.installation.program("1.1.0"), "damaged").unwrap();
    folder.set("1.0.0", Some("1.1.0"));
    folder.start(&[]).unwrap();
    assert_eq!(folder.started(1), ["1.0.0 "]);
    taken_back(folder);
}

fn update_closed(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", CLOSES);
    folder.set("1.0.0", Some("1.1.0"));
    for _ in 0..3 {
        folder.start(&[]).unwrap();
    }
    assert_eq!(folder.started(3), ["1.1.0 "; 3]);
    assert_eq!(folder.state().trial.unwrap().previous, "1.0.0");
}

fn application_runs(folder: &Folder) {
    folder.add("1.0.0", STAYS);
    folder.add("1.1.0", WORKS);
    folder.set("1.0.0", None);
    fs::write(folder.file("open"), "").unwrap();
    folder.start(&[]).unwrap();
    folder.started(1);
    folder.set("1.0.0", Some("1.1.0"));
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(2)[1], "1.0.0 x");
    assert_eq!(folder.state().next.as_deref(), Some("1.1.0"));
    fs::remove_file(folder.file("open")).unwrap();
}

fn restart(folder: &Folder) {
    folder.add("1.0.0", STAYS);
    folder.add("1.1.0", WORKS);
    folder.set("1.0.0", None);
    fs::write(folder.file("open"), "").unwrap();
    folder.start(&[]).unwrap();
    folder.started(1);
    folder.set("1.0.0", Some("1.1.0"));
    let open = folder.file("open");
    let closing = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        fs::remove_file(open).unwrap();
    });
    folder.start(&[AFTER_EXIT, "x"]).unwrap();
    closing.join().unwrap();
    assert_eq!(folder.started(2)[1], "1.1.0 x");
    assert_eq!(folder.state().current, "1.1.0");
}

fn missing(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.set("1.1.0", None);
    folder.start(&[]).unwrap();
    assert_eq!(folder.started(1), ["1.0.0 "]);
    assert_eq!(folder.state(), State::new("1.0.0".into()));
}

fn damaged_files(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", WORKS);
    fs::write(folder.installation.program("1.1.0"), "damaged").unwrap();
    folder.set("1.1.0", None);
}

fn damaged(folder: &Folder) {
    damaged_files(folder);
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(1), ["1.0.0 x"]);
    assert_eq!(folder.state().current, "1.0.0");
}

fn all_damaged(folder: &Folder) {
    for version in ["1.0.0", "1.1.0", "1.2.0", "1.3.0"] {
        folder.add(version, WORKS);
        fs::write(folder.installation.program(version), "damaged").unwrap();
    }
    folder.set("1.2.0", None);
    assert!(gf_launcher::is_damaged(&folder.start(&[]).unwrap_err()));
    folder.add("1.0.0", WORKS);
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(1), ["1.0.0 x"]);
    assert_eq!(folder.state().current, "1.0.0");
}

fn damaged_unwritable(folder: &Folder) {
    damaged_files(folder);
    block(folder);
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(1), ["1.0.0 x"]);
    fs::remove_dir(folder.file("state.new")).unwrap();
}

/// Opens a file like a virus scanner does, so that it can neither run nor be changed.
fn scan(file: &Path) -> File {
    let mut options = OpenOptions::new();
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(options.read(true), 0);
    #[cfg(not(windows))]
    options.append(true);
    options.open(file).unwrap()
}

fn while_scanned(folder: &Folder, version: &str, action: impl FnOnce()) {
    let scan = scan(&folder.installation.program(version));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            drop(scan);
        });
        action();
    });
}

fn scanned(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.set("1.0.0", None);
    while_scanned(folder, "1.0.0", || folder.start(&["x"]).unwrap());
    assert_eq!(folder.started(1), ["1.0.0 x"]);
}

fn scanned_update(folder: &Folder) {
    folder.add("1.0.0", STAYS);
    folder.add("1.1.0", WORKS);
    folder.set("1.0.0", Some("1.1.0"));
    if cfg!(windows) {
        let _scan = scan(&folder.installation.program("1.1.0"));
        assert_eq!(folder.installation.running(&[]), None);
    }
    folder.start(&[]).unwrap();
    assert_eq!(folder.started(1), ["1.1.0 "]);
}

/// A folder in its place can neither be read nor replaced.
fn unreadable(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", WORKS);
    fs::create_dir(folder.file("state.json")).unwrap();
    folder.start(&["x"]).unwrap();
    // Nobody knows whether the newer one has ever worked.
    assert_eq!(folder.started(1), ["1.0.0 x"]);
}

fn trial(current: &str, previous: &str) -> State {
    State {
        trial: Some(Trial {
            previous: previous.into(),
            starts: 1,
        }),
        ..State::new(current.into())
    }
}

/// The state of an update that failed when nothing could be stored.
fn old_version_runs(folder: &Folder) {
    folder.add("1.0.0", STAYS);
    folder.add("1.1.0", WORKS);
    folder.set("1.0.0", None);
    fs::write(folder.file("open"), "").unwrap();
    folder.start(&[]).unwrap();
    folder.started(1);
    let state = trial("1.1.0", "1.0.0");
    folder.installation.set(&state).unwrap();
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(2)[1], "1.0.0 x");
    assert_eq!(folder.state(), state);
    fs::remove_file(folder.file("open")).unwrap();
}

/// The launcher that watched it was ended, or its answer could not be stored.
fn silent_version_runs(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", SILENT);
    folder.set("1.1.0", None);
    fs::write(folder.file("open"), "").unwrap();
    folder.start(&[]).unwrap();
    folder.started(1);
    folder.installation.set(&trial("1.1.0", "1.0.0")).unwrap();
    let since = Instant::now();
    folder.start(&["x"]).unwrap();
    assert!(since.elapsed() < PATIENCE.first_start, "it waited");
    assert_eq!(folder.started(2)[1], "1.1.0 x");
    fs::remove_file(folder.file("open")).unwrap();
}

fn late_answer(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", LATE);
    folder.set("1.0.0", Some("1.1.0"));
    fs::write(folder.file("open"), "").unwrap();
    folder.start(&[]).unwrap();
    folder.close("1.1.0");
    assert_eq!(folder.started(1), ["1.1.0 "]);
    assert_eq!(folder.state(), State::new("1.1.0".into()));
}

/// Its files are still in use when the old version starts.
fn remains(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", LEAVES);
    folder.set("1.0.0", Some("1.1.0"));
    fs::write(folder.file("open"), "").unwrap();
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(2), ["1.1.0 x", "1.0.0 x"]);
    folder.close("1.1.0");
    taken_back(folder);
}

fn scanned_trial(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", FAILS);
    folder.installation.set(&trial("1.1.0", "1.0.0")).unwrap();
    while_scanned(folder, "1.1.0", || folder.start(&["x"]).unwrap());
    assert_eq!(folder.started(2), ["1.1.0 x", "1.0.0 x"]);
    taken_back(folder);
}

/// 1.1.0 is a proven update and 1.0.0 not yet removed.
fn unreadable_once(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", STAYS);
    folder.set("1.0.0", Some("1.1.0"));
    fs::write(folder.file("open"), "").unwrap();
    folder.start(&[]).unwrap();
    folder.started(1);
    folder.close("1.1.0");
    fs::write(folder.file("open"), "").unwrap();
    let (state, away) = (folder.file("state.json"), folder.file("away"));
    fs::rename(&state, &away).unwrap();
    fs::create_dir(&state).unwrap();
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(2)[1], "1.1.0 x");
    fs::remove_dir(&state).unwrap();
    fs::rename(&away, &state).unwrap();
    folder.start(&["y"]).unwrap();
    assert_eq!(folder.started(3)[2], "1.1.0 y");
    folder.close("1.1.0");
}

/// A folder in the place of the file keeps every launcher from having it.
fn no_turn(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", WORKS);
    folder.set("1.0.0", Some("1.1.0"));
    fs::create_dir(folder.file("start.lock")).unwrap();
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(1), ["1.0.0 x"]);
    assert_eq!(folder.state().next.as_deref(), Some("1.1.0"));
}

fn failed_before(folder: &Folder) {
    for version in ["1.0.0", "1.1.0", "1.2.0"] {
        folder.add(version, WORKS);
    }
    fs::write(folder.installation.program("1.1.0"), "damaged").unwrap();
    let mut state = trial("1.2.0", "1.1.0");
    state.take_back("it fails");
    folder.installation.set(&state).unwrap();
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(1), ["1.0.0 x"]);
    assert_eq!(folder.state().failed, state.failed);
}

/// A folder in the place of the temporary file keeps the state from being stored.
fn block(folder: &Folder) {
    fs::create_dir(folder.file("state.new")).unwrap();
}

fn unwritable(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", WORKS);
    folder.set("1.0.0", Some("1.1.0"));
    block(folder);
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(1), ["1.0.0 x"]);
    fs::remove_dir(folder.file("state.new")).unwrap();
    folder.start(&["y"]).unwrap();
    assert_eq!(folder.started(2)[1], "1.1.0 y");
}

fn unwritable_failure(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", BLOCKS);
    folder.set("1.0.0", Some("1.1.0"));
    folder.start(&["x"]).unwrap();
    assert_eq!(folder.started(2), ["1.1.0 x", "1.0.0 x"]);
}

fn unwritable_silence(folder: &Folder) {
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", BLOCKS);
    fs::write(folder.file("open"), "").unwrap();
    folder.set("1.0.0", Some("1.1.0"));
    folder.start(&["x"]).unwrap();
    // It may work and only be unable to say so.
    assert_eq!(folder.started(1), ["1.1.0 x"]);
    assert!(folder.installation.runs("1.1.0"));
    fs::remove_file(folder.file("open")).unwrap();
}

fn second_start(folder: &Folder) {
    folder.add("1.0.0", STAYS);
    folder.add("1.1.0", SILENT);
    folder.set("1.0.0", Some("1.1.0"));
    fs::write(folder.file("open"), "").unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| folder.start(&["x"]).unwrap());
        folder.started(1);
        folder.start(&["y"]).unwrap();
    });
    let started = folder.started(3);
    assert_eq!(started[0], "1.1.0 x");
    assert!(started.contains(&"1.0.0 x".into()) && started.contains(&"1.0.0 y".into()));
    assert!(!folder.installation.runs("1.1.0"));
    fs::remove_file(folder.file("open")).unwrap();
}

fn many_starts(folder: &Folder) {
    const STARTS: usize = 6;
    folder.add("1.0.0", WORKS);
    folder.add("1.1.0", STAYS);
    folder.set("1.0.0", Some("1.1.0"));
    fs::write(folder.file("open"), "").unwrap();
    std::thread::scope(|scope| {
        for _ in 0..STARTS {
            scope.spawn(|| folder.start(&[]).unwrap());
        }
    });
    assert_eq!(folder.started(STARTS), ["1.1.0 "; STARTS]);
    assert_eq!(folder.state(), State::new("1.1.0".into()));
    fs::remove_file(folder.file("open")).unwrap();
}

fn in_use(folder: &Folder) {
    folder.add("1.0.0", STAYS);
    folder.add("1.1.0", WORKS);
    fs::write(folder.file("open"), "").unwrap();
    folder.set("1.0.0", None);
    folder.start(&[]).unwrap();
    folder.started(1);
    folder.set("1.1.0", None);
    folder.installation.tidy().unwrap();
    assert!(
        folder
            .installation
            .version("1.0.0")
            .join("behaviour")
            .exists()
    );
    fs::remove_file(folder.file("open")).unwrap();
    let since = Instant::now();
    while folder.installation.version("1.0.0").exists() {
        folder.installation.tidy().unwrap();
        assert!(since.elapsed() < LONG, "the unused version was not removed");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn nothing(folder: &Folder) {
    fs::create_dir_all(folder.installation.versions()).unwrap();
    assert!(folder.start(&[]).is_err());
    folder.set("1.0.0", None);
    assert!(folder.start(&[]).is_err());
}

/// The application has no console, and creating one takes longer than all the rest.
fn without_console(program: &Path) {
    if cfg!(windows) {
        let mut bytes = fs::read(program).unwrap();
        let header = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
        let subsystem = &mut bytes[header + 0x5c];
        assert_eq!(*subsystem, 3, "a console program");
        *subsystem = 2;
        fs::write(program, bytes).unwrap();
    }
}

/// Runs the real launcher and prints how much later the application begins because of it.
fn real_launcher(folder: &Folder) {
    const ROUNDS: usize = 40;
    folder.add("1.0.0", TIMED);
    folder.set("1.0.0", None);
    let launcher = folder.installation.launcher();
    fs::copy(env!("CARGO_BIN_EXE_goodfiles-launcher"), &launcher).unwrap();
    without_console(&folder.installation.program("1.0.0"));
    let began = |program: &Path| {
        let _ = fs::remove_file(folder.file("began"));
        let start = now();
        assert!(Command::new(program).status().unwrap().success());
        let since = Instant::now();
        loop {
            let text = fs::read_to_string(folder.file("began")).unwrap_or_default();
            if let Ok(began) = text.parse::<u128>() {
                return began - start;
            }
            assert!(since.elapsed() < LONG, "the application did not begin");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    // Also finds the version without a state.
    fs::remove_file(folder.file("state.json")).unwrap();
    began(&launcher);
    assert_eq!(folder.state(), State::new("1.0.0".into()));

    began(&folder.installation.program("1.0.0"));
    let mut direct = Vec::new();
    let mut launched = Vec::new();
    for _ in 0..ROUNDS {
        direct.push(began(&folder.installation.program("1.0.0")));
        launched.push(began(&launcher));
    }
    for (name, times) in [
        ("directly", &mut direct),
        ("with the launcher", &mut launched),
    ] {
        times.sort_unstable();
        let ms = |index: usize| times[index] as f64 / 1000.0;
        let (median, p95) = (ms(ROUNDS / 2), ms(ROUNDS * 95 / 100));
        println!("application begins {name} after {median:.1} ms, P95 {p95:.1} ms");
    }
}
