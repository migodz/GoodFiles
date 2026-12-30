//! Installs this program as the application, in versions that work and versions that do not.

// Clippy recognises tests by `#[test]`, which a program with its own `main` does not have.
#![allow(clippy::unwrap_used, clippy::panic)]

use gf_install::{Installation, PROGRAM, State};
use gf_launcher::{AFTER_EXIT, Patience};
use std::ffi::OsString;
use std::fs;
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

type Test = fn(&Folder);

fn main() -> ExitCode {
    let program = std::env::current_exe().unwrap();
    if program.file_name().is_some_and(|name| name == PROGRAM) {
        return application(program.parent().unwrap());
    }
    let tests: [(&str, Test); 11] = [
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
    let line = format!("{version} {}\n", args.join("|"));
    let mut started = fs::read_to_string(root.join("started")).unwrap_or_default();
    started.push_str(&line);
    fs::write(root.join("started"), started).unwrap();
    match fs::read_to_string(folder.join("behaviour"))
        .unwrap()
        .as_str()
    {
        WORKS => gf_install::confirm_start().unwrap(),
        FAILS => return ExitCode::FAILURE,
        HANGS => std::thread::sleep(LONG),
        CLOSES => {}
        TIMED => fs::write(root.join("began"), now().to_string()).unwrap(),
        STAYS => {
            gf_install::confirm_start().unwrap();
            while root.join("open").exists() {
                std::thread::sleep(Duration::from_millis(20));
            }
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
    }

    fn set(&self, current: &str, next: Option<&str>) {
        let state = State {
            next: next.map(Into::into),
            ..State::new(current.into())
        };
        self.installation.lock().unwrap().store(&state).unwrap();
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
    assert_eq!(folder.state().failed.as_deref(), Some("1.1.0"));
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

fn nothing(folder: &Folder) {
    fs::create_dir_all(folder.installation.versions()).unwrap();
    assert!(folder.start(&[]).is_err());
    folder.set("1.0.0", None);
    assert!(folder.start(&[]).is_err());
}

/// Runs the real launcher and prints how much later the application begins because of it.
fn real_launcher(folder: &Folder) {
    const ROUNDS: usize = 20;
    folder.add("1.0.0", TIMED);
    folder.set("1.0.0", None);
    let launcher = folder.installation.launcher();
    fs::copy(env!("CARGO_BIN_EXE_goodfiles-launcher"), &launcher).unwrap();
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
