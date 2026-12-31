mod entries;
mod install;
mod others;
mod stand_ins;

use gf_install::{ARCHITECTURE, Installation, PROGRAM, Release, State};
use gf_setup::system::*;
use stand_ins::Behaviour;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::ops::ControlFlow;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode};
use std::time::{Duration, Instant};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW,
};
use windows::Win32::System::Threading::DETACHED_PROCESS;
use windows::core::HSTRING;

const WORKER: &str = "goodfiles-worker.exe";
const MCP: &str = "goodfiles-mcp.exe";

type Test = fn(&Folder);

pub fn main() -> ExitCode {
    if let Some(code) = stand_ins::run() {
        return code;
    }
    let tests: [(&str, Test); 53] = [
        ("an installation gets a folder of its own", own_folder),
        ("folders that cannot be used have a reason", problems),
        ("the entry in Windows comes, changes and goes", registration),
        ("only shortcuts to the installation are removed", shortcuts),
        ("a shortcut of the user is not replaced", taken_shortcut),
        ("short names lead to the same folder", short_names),
        ("the application is asked to close", closes),
        ("the application can refuse to close", refuses),
        ("only helpers of the installation are ended", helpers),
        ("everything is removed and nothing else", removes_all),
        ("files of the user stay", files_of_user),
        ("links are not followed", links),
        ("folders of others are refused", refused),
        (
            "nothing is removed while the application runs",
            application_runs,
        ),
        ("files in use keep the uninstaller", files_in_use),
        (
            "an application that hangs does not stop it",
            integration_hangs,
        ),
        (
            "the state before the application comes back",
            entries::restored,
        ),
        ("entries without notes are removed", entries::without_notes),
        ("entries of others stay", entries::of_others),
        ("the uninstaller removes itself", removes_itself),
        (
            "the uninstaller removes itself afterwards",
            removes_itself_late,
        ),
        ("data is measured and removed", data),
        ("downloads are complete or an error", downloads),
        ("only programs of Microsoft are trusted", trust),
        ("a first installation is complete", install::first),
        ("a canceled installation leaves nothing", install::canceled),
        ("a failed installation leaves nothing", install::failed),
        ("an update waits for the next start", install::update),
        (
            "an update that does not finish changes nothing",
            install::unfinished_update,
        ),
        ("a repair replaces what is damaged", install::repair),
        (
            "the setup program has its icon and manifest",
            install::resources,
        ),
        ("the real programs from beginning to end", install::real),
        (
            "a chosen folder has room for others",
            others::chosen_folders,
        ),
        ("nothing is installed over others", others::occupied),
        ("versions of others stay", others::versions),
        (
            "a copied uninstaller removes nothing",
            others::copied_uninstaller,
        ),
        ("files beside a copied version stay", others::beside_a_copy),
        (
            "a version that cannot be recognized keeps the uninstaller",
            others::unknown_version,
        ),
        ("leftovers are used again", others::leftovers),
        ("programs in the same folder stay", others::neighbours),
        ("two installers take turns", others::two_installers),
        ("waiting for others can be canceled", others::waiting),
        (
            "an update of the application meanwhile stays",
            others::update_meanwhile,
        ),
        (
            "a state that cannot be read changes nothing",
            others::unreadable_state,
        ),
        (
            "an interrupted installation can be repeated",
            others::interrupted,
        ),
        ("the application opens with usual rights", others::opened),
        ("an uninstallation can be repeated", others::retry),
        (
            "data stays while another copy needs it",
            others::shared_data,
        ),
        ("work with more rights is waited for", others::elevated),
        ("a folder that became a link stays", others::moved_parent),
        (
            "only folders of this installation go with it",
            others::made_folders,
        ),
        ("the real programs beside others", others::real),
        (
            "libraries beside the program are not used",
            others::libraries,
        ),
    ];
    let only = std::env::args().nth(1).unwrap_or_default();
    if only == "bootstrapper" {
        // On its own, because it needs the internet.
        bootstrapper(&Folder::new(tests.len()));
        return ExitCode::SUCCESS;
    }
    let mut failed = false;
    for (index, (name, test)) in tests.into_iter().enumerate() {
        if name.contains(&only) {
            let since = Instant::now();
            // The others tell more about what is wrong.
            let result = std::panic::catch_unwind(|| test(&Folder::new(index)));
            failed |= result.is_err();
            let result = result.map_or("FAILED", |()| "ok");
            println!("{result}: {name} ({} ms)", since.elapsed().as_millis());
        }
    }
    println!(
        "Windows build {}, WebView2 {:?}",
        build().unwrap(),
        runtime_version()
    );
    assert_eq!(is_supported().unwrap(), build().unwrap() >= MINIMUM_BUILD);
    if failed {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Wine lacks some of what these tests are about. They run in full on Windows.
fn is_wine(missing: &str) -> bool {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{s, w};
    // SAFETY: Reads the list of functions of a library that every program has.
    let is_wine = unsafe {
        GetProcAddress(
            GetModuleHandleW(w!("ntdll.dll")).unwrap(),
            s!("wine_get_version"),
        )
        .is_some()
    };
    if is_wine {
        println!("  not on Wine: {missing}");
    }
    is_wine
}

/// A folder and a registry key for one test, removed at the end.
struct Folder {
    path: PathBuf,
    key: String,
    shortcuts: Shortcuts,
}

impl Folder {
    fn new(test: usize) -> Self {
        let name = format!("gf-setup-{test}-{}", std::process::id());
        let path = std::env::temp_dir().join(&name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self {
            key: format!(r"Software\GoodFiles-Test\{name}"),
            shortcuts: stand_ins::shortcuts(&path),
            path,
        }
    }

    fn registration(&self) -> Registration {
        Registration::under(&self.key)
    }

    /// Complete, with an uninstaller, an entry in Windows and shortcuts.
    fn install(&self, name: &str, behaviour: Behaviour) -> Installation {
        let installation = Installation::at(self.path.join(name));
        for version in ["1.0.0", "1.1.0"] {
            fs::create_dir_all(installation.version(version).join("ui")).unwrap();
            fs::write(installation.version(version).join("ui/index.html"), "ui").unwrap();
            copy_self(&installation.program(version));
            copy_self(&installation.version(version).join(WORKER));
            copy_self(&installation.version(version).join(MCP));
            mark(&installation.version(version), version);
        }
        copy_self(&installation.launcher());
        copy_self(&installation.root().join(UNINSTALLER));
        behaviour.write(&installation);
        let state = State::new("1.1.0".into());
        installation.set(&state).unwrap();
        self.registration()
            .write(&installation, "1.1.0", 3_000_000)
            .unwrap();
        for place in [Place::StartMenu, Place::Desktop] {
            self.shortcuts.create(place, &installation).unwrap();
        }
        installation
    }

    fn uninstall(&self, installation: &Installation) -> Result<Removal, UninstallError> {
        self.uninstall_with(installation, None)
    }

    fn uninstall_with(
        &self,
        installation: &Installation,
        data: Option<&UserData>,
    ) -> Result<Removal, UninstallError> {
        Uninstall {
            installation,
            registration: &self.registration(),
            shortcuts: &self.shortcuts,
            entries: &Entries::under(&format!(r"{}\user", self.key)),
            data,
            original: None,
            integration_time: Duration::from_secs(3),
        }
        .run()
    }

    fn text(&self, name: &str) -> Option<String> {
        text(&self.key, name)
    }

    fn number(&self, name: &str) -> u32 {
        let mut number = 0_u32;
        let mut size = 4;
        // SAFETY: The size is that of the number.
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(format!(r"{}\{NAME}", self.key)),
                &HSTRING::from(name),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut number).cast()),
                Some(&mut size),
            )
        }
        .ok()
        .unwrap();
        number
    }
}

/// From the entry under this key.
fn text(key: &str, name: &str) -> Option<String> {
    let mut text = [0_u16; 1024];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: The size is that of the buffer.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(format!(r"{key}\{NAME}")),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    Some(String::from_utf16(&text[..size as usize / 2 - 1]).unwrap())
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
        assert!(self.key.starts_with(r"Software\GoodFiles-Test\"));
        // SAFETY: A key that only this test uses.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.key)) };
        // SAFETY: Fails while other tests have keys in it.
        let _ = unsafe {
            windows::Win32::System::Registry::RegDeleteKeyW(
                HKEY_CURRENT_USER,
                windows::core::w!(r"Software\GoodFiles-Test"),
            )
        };
    }
}

/// Writes what every version of the application has in its folder.
fn mark(folder: &Path, version: &str) {
    let hash = "0".repeat(64);
    let manifest = format!(
        r#"{{"version":"{version}","architecture":"{ARCHITECTURE}","files":[
            {{"path":"{PROGRAM}","size":1,"sha256":"{hash}","offset":0,"packed":1}}]}}"#
    );
    let release = Release::sign(&manifest, &[1; 32]).unwrap();
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join("release.json"), release).unwrap();
}

fn copy_self(to: &Path) {
    fs::copy(std::env::current_exe().unwrap(), to).unwrap();
}

/// Ends the program with the test.
struct Running(Child);

impl Running {
    fn start(program: &Path) -> Self {
        let ready = program.with_extension("ready");
        let child = Command::new(program)
            .env("GF_READY", &ready)
            // Windows closes programs with a console by pressing Ctrl+C there, which would
            // reach the tests as well.
            .creation_flags(DETACHED_PROCESS.0)
            .spawn();
        let running = Self(child.unwrap());
        within_seconds(20, || ready.exists());
        fs::remove_file(ready).unwrap();
        running
    }

    fn is_open(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn within_seconds(seconds: u64, mut done: impl FnMut() -> bool) {
    let since = Instant::now();
    while !done() {
        assert!(since.elapsed() < Duration::from_secs(seconds), "too slow");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// False where the system cannot make one.
fn junction(link: &Path, target: &Path) -> bool {
    // `mklink` takes what follows a slash for an option.
    let path = |path: &Path| path.components().collect::<PathBuf>();
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([path(link), path(target)])
        .output()
        .unwrap();
    if made.status.success() && fs::read_dir(link).is_ok() {
        return true;
    }
    assert!(is_wine("junctions"), "{made:?}");
    false
}

fn own_folder(folder: &Folder) {
    let default = default_folder().unwrap();
    assert!(default.ends_with(r"Programs\GoodFiles"), "{default:?}");

    let new = folder.path.join("new");
    assert_eq!(folder_for(&new, &folder.registration()), new);
    fs::create_dir(&new).unwrap();
    assert_eq!(folder_for(&new, &folder.registration()), new);
    // Left by an installation that did not finish.
    fs::create_dir(new.join("versions")).unwrap();
    assert_eq!(folder_for(&new, &folder.registration()), new);
    fs::write(new.join("notes.txt"), "mine").unwrap();
    assert_eq!(folder_for(&new, &folder.registration()), new.join(NAME));

    let installation = folder.install("installed", Behaviour::Closes);
    fs::write(installation.root().join("notes.txt"), "mine").unwrap();
    assert!(is_installation(installation.root()));
    assert_eq!(
        folder_for(installation.root(), &folder.registration()),
        installation.root()
    );

    // Never spread out in a folder that has other purposes, even while it is empty.
    let drive = folder.path.ancestors().last().unwrap();
    assert_eq!(folder_for(drive, &folder.registration()), drive.join(NAME));
    let programs = default.parent().unwrap();
    assert_eq!(folder_for(programs, &folder.registration()), default);
}

fn problems(folder: &Folder) {
    let new = folder.path.join(r"a\b");
    let free = check(&new, 1).unwrap();
    assert!(free > 1);
    assert!(!folder.path.join("a").exists());
    assert_eq!(fs::read_dir(&folder.path).unwrap().count(), 0);
    assert!(matches!(
        check(&folder.path, u64::MAX),
        Err(Problem::Full { needed: u64::MAX, free }) if free > 0
    ));
    let long = folder.path.join("x".repeat(200));
    assert_eq!(check(&long, 1), Err(Problem::TooLong));

    let variable = |name| PathBuf::from(std::env::var_os(name).unwrap());
    for system in ["SystemRoot", "ProgramFiles", "ProgramData"] {
        let system = variable(system).join(NAME);
        assert_eq!(check(&system, 1), Err(Problem::System));
    }
    let data = variable("LOCALAPPDATA").join(NAME);
    assert_eq!(check(&data, 1), Err(Problem::Data));
    let share = Path::new(r"\\localhost\share\GoodFiles");
    assert_eq!(check(share, 1), Err(Problem::Network));
    let missing = ('E'..='Y')
        .map(|letter| PathBuf::from(format!(r"{letter}:\")))
        .find(|drive| !drive.exists());
    let missing = missing.unwrap().join(NAME);
    assert_eq!(check(&missing, 1), Err(Problem::Unavailable));

    let locked = folder.path.join("locked");
    fs::create_dir(&locked).unwrap();
    let deny = |action: &[&str]| {
        let user = std::env::var("USERNAME").unwrap();
        let args = action.iter().map(|part| part.replace("USER", &user));
        let done = Command::new("icacls").arg(&locked).args(args).output();
        done.is_ok_and(|done| done.status.success())
    };
    if !is_wine("permissions") {
        assert!(deny(&["/deny", "USER:(WD,AD)"]));
        assert_eq!(check(&locked, 1), Err(Problem::ReadOnly));
        assert_eq!(check(&locked.join("new"), 1), Err(Problem::ReadOnly));
        assert!(deny(&["/remove:d", "USER"]));
        check(&locked, 1).unwrap();
    }
}

fn registration(folder: &Folder) {
    let registration = folder.registration();
    assert!(registration.installation().is_none());
    let installation = folder.install("有 空格", Behaviour::Closes);
    let root = installation.root().to_str().unwrap();

    assert_eq!(folder.text("DisplayName").unwrap(), "GoodFiles");
    assert_eq!(folder.text("Publisher").unwrap(), "GoodFiles");
    assert_eq!(folder.text("DisplayVersion").unwrap(), "1.1.0");
    assert_eq!(folder.text("InstallLocation").unwrap(), root);
    let icon = format!(r"{root}\goodfiles.exe");
    assert_eq!(folder.text("DisplayIcon").unwrap(), icon);
    let uninstall = format!("\"{root}\\uninstall.exe\"");
    assert_eq!(folder.text("UninstallString").unwrap(), uninstall);
    let quiet = format!("{uninstall} --silent");
    assert_eq!(folder.text("QuietUninstallString").unwrap(), quiet);
    let date = folder.text("InstallDate").unwrap();
    assert!(date.len() == 8 && date.parse::<u32>().unwrap() > 20_260_000);
    assert!(folder.text("URLInfoAbout").unwrap().starts_with("https:"));
    assert_eq!(folder.number("EstimatedSize"), 2930);
    assert_eq!(folder.number("NoModify"), 1);
    assert_eq!(folder.number("NoRepair"), 1);
    assert_eq!(registration.installation().unwrap(), installation);

    registration.set_version(&installation, "1.2.0", 1).unwrap();
    assert_eq!(folder.text("DisplayVersion").unwrap(), "1.2.0");
    assert_eq!(folder.number("EstimatedSize"), 1);

    // Another copy, such as one from an earlier attempt, has no say.
    let other = Installation::at(folder.path.join("other"));
    registration.set_version(&other, "9.0.0", 1).unwrap();
    assert_eq!(folder.text("DisplayVersion").unwrap(), "1.2.0");

    fs::rename(installation.root(), folder.path.join("moved")).unwrap();
    assert!(registration.installation().is_none());
}

fn shortcuts(folder: &Folder) {
    let installation = folder.install("one", Behaviour::Closes);
    let other = folder.install("one-two", Behaviour::Closes);
    let shortcuts = &folder.shortcuts;
    // The later installation has taken over both.
    assert!(shortcuts.exists(Place::Desktop, &other));
    assert!(!shortcuts.exists(Place::Desktop, &installation));
    shortcuts.create(Place::StartMenu, &installation).unwrap();

    // The user has moved one and pinned another.
    let own = shortcuts.start_menu.join("GoodFiles.lnk");
    let moved = shortcuts.start_menu.join("工具/文件.lnk");
    fs::create_dir_all(moved.parent().unwrap()).unwrap();
    fs::copy(&own, &moved).unwrap();
    let pinned = shortcuts.pinned.as_ref().unwrap();
    let pinned = pinned.join("TaskBar/GoodFiles.lnk");
    fs::create_dir_all(pinned.parent().unwrap()).unwrap();
    fs::copy(&own, &pinned).unwrap();
    let foreign = shortcuts.start_menu.join("Notes.lnk");
    fs::write(&foreign, "not a shortcut").unwrap();

    folder.uninstall(&installation).unwrap();
    for removed in [&own, &moved, &pinned] {
        assert!(!removed.exists(), "{removed:?}");
    }
    assert!(foreign.exists());
    assert!(shortcuts.exists(Place::Desktop, &other));
    // The entry in Windows is that of the other one as well.
    assert!(folder.registration().belongs_to(&other));
}

fn taken_shortcut(folder: &Folder) {
    let installation = folder.install("one", Behaviour::Closes);
    let file = folder.shortcuts.desktop.join("GoodFiles.lnk");
    fs::write(&file, "of the user").unwrap();
    let result = folder.shortcuts.create(Place::Desktop, &installation);
    assert!(matches!(result, Err(ShortcutError::Taken)));
    assert_eq!(fs::read(&file).unwrap(), b"of the user");
}

/// The names that Windows gives to folders for programs from before 1995, and with which it
/// often tells the folder for temporary files.
fn short_names(folder: &Folder) {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::Win32::Storage::FileSystem::GetShortPathNameW;
    let short = |path: &Path| {
        let mut text = [0; 512];
        // SAFETY: The text and the buffer live until the call returns.
        let length = unsafe { GetShortPathNameW(&HSTRING::from(path), Some(&mut text)) };
        PathBuf::from(std::ffi::OsString::from_wide(&text[..length as usize]))
    };
    let long = folder.install("a folder with a long name", Behaviour::Closes);
    let installation = Installation::at(short(long.root()));
    if !installation
        .root()
        .as_os_str()
        .encode_wide()
        .any(|unit| unit == u16::from(b'~'))
    {
        // An administrator can turn them off.
        println!("  skipped: this drive has no short names");
        return;
    }
    assert_ne!(installation, long);
    for (started, asked) in [(&installation, &long), (&long, &installation)] {
        let application = Running::start(&started.program("1.1.0"));
        let programs = running(asked).unwrap();
        assert_eq!(programs.len(), 1, "{started:?}");
        assert_eq!(programs[0].id, application.0.id());
        assert!(programs[0].is_application());
    }
    assert!(folder.registration().belongs_to(&installation));
    let shortcuts = &folder.shortcuts;
    assert!(shortcuts.exists(Place::Desktop, &installation));
    shortcuts.create(Place::Desktop, &installation).unwrap();
    assert!(shortcuts.exists(Place::Desktop, &long));
    // `UNINST~1.EXE`
    let uninstaller = short(&long.root().join(UNINSTALLER));
    assert_ne!(uninstaller.file_name().unwrap(), UNINSTALLER);
    let found = installation_of(&uninstaller).unwrap();
    assert!(folder.registration().belongs_to(&found));
    assert_eq!(installation_of(&long.launcher()), None);

    let start = &long.root().join("Uninstall.EXE");
    assert!(installation_of(start).is_some());
    let removal = folder.uninstall(&installation).unwrap();
    assert!(removal.is_complete, "{removal:?}");
    assert!(!long.root().exists());
    assert!(folder.text("DisplayName").is_none());
    assert!(!shortcuts.desktop.join("GoodFiles.lnk").exists());
}

fn closes(folder: &Folder) {
    let installation = folder.install("one", Behaviour::Closes);
    let other = folder.install("other", Behaviour::Closes);
    close_application(&installation).unwrap();

    let mut application = Running::start(&installation.program("1.1.0"));
    let mut elsewhere = Running::start(&other.program("1.1.0"));
    let programs = running(&installation).unwrap();
    assert_eq!(programs.len(), 1);
    assert_eq!(programs[0].id, application.0.id());
    if is_wine("the Restart Manager") {
        return;
    }
    close_application(&installation).unwrap();
    assert!(!application.is_open());
    assert!(elsewhere.is_open());
}

fn refuses(folder: &Folder) {
    let installation = folder.install("one", Behaviour::Refuses);
    let mut application = Running::start(&installation.program("1.1.0"));
    if !is_wine("the Restart Manager") {
        match close_application(&installation) {
            Err(CloseError::Refused(programs)) => assert_eq!(programs[0].id, application.0.id()),
            other => panic!("{other:?}"),
        }
    }
    assert!(application.is_open());
}

fn helpers(folder: &Folder) {
    let installation = folder.install("one", Behaviour::Closes);
    let other = folder.install("one-two", Behaviour::Closes);
    let mut worker = Running::start(&installation.version("1.1.0").join(WORKER));
    let mut mcp = Running::start(&installation.version("1.0.0").join(MCP));
    let mut elsewhere = Running::start(&other.version("1.1.0").join(WORKER));
    let mut application = Running::start(&installation.program("1.1.0"));
    let left = end_helpers(&installation, Duration::from_millis(100)).unwrap();
    assert!(left.is_empty(), "{left:?}");
    assert!(!worker.is_open());
    assert!(!mcp.is_open());
    assert!(elsewhere.is_open());
    assert!(application.is_open());
}

fn removes_all(folder: &Folder) {
    let before = entries(&folder.path);
    let installation = folder.install("one", Behaviour::Closes);
    fs::create_dir(installation.version("~1.2.0")).unwrap();
    fs::write(installation.root().join("prepare.lock"), "").unwrap();
    let mut worker = Running::start(&installation.version("1.1.0").join(WORKER));
    let removal = folder.uninstall(&installation).unwrap();
    assert!(!worker.is_open());
    assert!(removal.is_complete, "{removal:?}");
    assert!(removal.left.is_empty(), "{removal:?}");
    assert!(matches!(removal.integration, Integration::Removed));
    assert_eq!(fs::read(folder.path.join("integration")).unwrap(), b"1.1.0");
    fs::remove_file(folder.path.join("integration")).unwrap();
    assert!(folder.text("DisplayName").is_none());
    assert!(folder.text("InstallLocation").is_none());
    for place in [&folder.shortcuts.start_menu, &folder.shortcuts.desktop] {
        fs::remove_dir(place).unwrap();
    }
    assert_eq!(entries(&folder.path), before);
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    entries
}

fn files_of_user(folder: &Folder) {
    let installation = folder.install("one", Behaviour::Closes);
    let root = installation.root();
    fs::write(root.join("笔记.txt"), "mine").unwrap();
    fs::create_dir_all(root.join("versions/backup")).unwrap();
    fs::write(root.join("versions/backup/a.txt"), "mine").unwrap();
    let removal = folder.uninstall(&installation).unwrap();
    assert!(removal.is_complete, "{removal:?}");
    assert_eq!(
        entries(root),
        [root.join("versions"), root.join("笔记.txt")]
    );
    let versions = installation.versions();
    assert_eq!(entries(&versions), [versions.join("backup")]);
    assert_eq!(fs::read(versions.join("backup/a.txt")).unwrap(), b"mine");
    assert!(folder.text("DisplayName").is_none());
}

fn links(folder: &Folder) {
    let outside = folder.path.join("outside");
    fs::create_dir_all(outside.join("2.0.0")).unwrap();
    let precious = [outside.join("2.0.0/a.txt"), outside.join("b.txt")];
    for file in &precious {
        fs::write(file, "mine").unwrap();
    }
    let intact = || {
        for file in &precious {
            assert_eq!(fs::read(file).unwrap(), b"mine");
        }
    };

    // One inside of a version and one that has the name of a version.
    let installation = folder.install("one", Behaviour::Closes);
    if !junction(&installation.version("1.0.0").join("ui/link"), &outside) {
        return;
    }
    let link = installation.version("2.0.0");
    assert!(junction(&link, &outside.join("2.0.0")));
    let removal = folder.uninstall(&installation).unwrap();
    assert!(removal.is_complete, "{removal:?}");
    intact();
    assert!(!installation.version("1.0.0").exists());
    assert!(fs::symlink_metadata(&link).is_ok(), "the link is not ours");

    // All versions somewhere else.
    let installation = folder.install("two", Behaviour::Closes);
    fs::remove_dir_all(installation.versions()).unwrap();
    assert!(junction(&installation.versions(), &outside));
    folder.uninstall(&installation).unwrap();
    intact();

    // Data in which a link leads out, and data that is a link.
    let parent = folder.path.join("data");
    let data = UserData::inside(&parent, "test-links/");
    fs::create_dir_all(data.folder()).unwrap();
    assert!(junction(&data.folder().join("link"), &outside));
    assert_eq!(data.size(), 0);
    data.remove().unwrap();
    assert!(!data.folder().exists());
    intact();
    assert!(junction(data.folder(), &outside));
    assert_eq!(data.size(), 0);
    assert!(matches!(data.remove(), Err(DataError::Refused(_))));
    intact();
}

fn refused(folder: &Folder) {
    let refuse = |root: &Path| {
        let result = folder.uninstall(&Installation::at(root));
        assert!(
            matches!(result, Err(UninstallError::Refused(_))),
            "{root:?}"
        );
    };
    // Looks like versions, but nothing says that they are of this application.
    let stranger = folder.path.join("stranger");
    fs::create_dir_all(stranger.join("versions/1.0.0")).unwrap();
    fs::write(stranger.join("versions/1.0.0/a.txt"), "mine").unwrap();
    refuse(&stranger);
    assert!(stranger.join("versions/1.0.0/a.txt").exists());

    refuse(Path::new(""));
    refuse(Path::new("one"));
    refuse(&folder.path.join("missing"));
    let installation = folder.install("one", Behaviour::Closes);
    refuse(&installation.versions().join("..").join("..").join("one"));
    refuse(folder.path.ancestors().last().unwrap());
    refuse(&PathBuf::from(std::env::var_os("USERPROFILE").unwrap()));
    refuse(&PathBuf::from(std::env::var_os("SystemRoot").unwrap()));
    assert!(is_installation(installation.root()));

    // The user has installed the application where its data is.
    let data = UserData::inside(&folder.path, "test-refused/");
    folder.install(NAME, Behaviour::Closes);
    assert!(matches!(data.remove(), Err(DataError::Refused(_))));
    assert!(is_installation(data.folder()));
}

fn application_runs(folder: &Folder) {
    let installation = folder.install("one", Behaviour::Closes);
    let mut application = Running::start(&installation.program("1.0.0"));
    match folder.uninstall(&installation) {
        Err(UninstallError::Running(programs)) => assert_eq!(programs[0].id, application.0.id()),
        other => panic!("{other:?}"),
    }
    assert!(application.is_open());
    assert!(is_installation(installation.root()));
    assert!(folder.shortcuts.exists(Place::Desktop, &installation));
    assert!(folder.text("DisplayName").is_some());
}

fn files_in_use(folder: &Folder) {
    let installation = folder.install("one", Behaviour::Closes);
    let path = installation.version("1.0.0").join("ui/index.html");
    let open = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    let removal = folder.uninstall(&installation).unwrap();
    assert!(!removal.is_complete);
    assert_eq!(removal.left.len(), 1);
    assert_eq!(removal.left[0].0, installation.version("1.0.0"));
    assert!(installation.root().join(UNINSTALLER).exists());
    assert!(folder.registration().belongs_to(&installation));

    drop(open);
    let _ = fs::remove_file(installation.program("1.0.0"));
    let removal = folder.uninstall(&installation).unwrap();
    assert!(matches!(removal.integration, Integration::Missing));
    assert!(removal.is_complete, "{removal:?}");
    assert!(!installation.root().exists());
    assert!(folder.text("DisplayName").is_none());
}

fn integration_hangs(folder: &Folder) {
    let installation = folder.install("one", Behaviour::Hangs);
    let removal = folder.uninstall(&installation).unwrap();
    assert!(
        matches!(&removal.integration, Integration::Failed(error)
            if error.kind() == std::io::ErrorKind::TimedOut),
        "{removal:?}"
    );
    assert!(removal.is_complete);
    assert!(!installation.root().exists());
}

fn removes_itself(folder: &Folder) {
    let installation = folder.install("有 空格", Behaviour::Closes);
    let left = uninstall_as_windows_does(folder, &installation, 7);
    // Nothing to wait for: everything is gone when the uninstaller ends.
    assert!(!installation.root().exists());
    assert!(folder.text("DisplayName").is_none());
    let left = left.unwrap();
    assert_eq!(entries(&left), [left.join("moved.exe")]);
    clear_copies();
    assert!(!left.exists());
}

/// As on another drive, where the running file cannot be moved to the temporary files.
fn removes_itself_late(folder: &Folder) {
    let installation = folder.install("one", Behaviour::CannotMove);
    // The copy lets the uninstaller end without an answer.
    let copy = uninstall_as_windows_does(folder, &installation, 0).unwrap();
    assert!(folder.text("DisplayName").is_none());
    within_seconds(10, || !installation.root().exists());
    within_seconds(10, || fs::remove_dir_all(&copy).is_ok());

    // Whoever has started it still learns that data is left.
    let installation = folder.install("one", Behaviour::CannotMove);
    let settings = folder.path.join(NAME).join("settings.json");
    fs::create_dir(settings.parent().unwrap()).unwrap();
    fs::write(&settings, "mine").unwrap();
    let open = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&settings)
        .unwrap();
    let copy = uninstall_as_windows_does(folder, &installation, 18).unwrap();
    drop(open);
    assert!(settings.exists());
    within_seconds(10, || !installation.root().exists());
    within_seconds(10, || fs::remove_dir_all(&copy).is_ok());
}

/// Starts the uninstaller and returns the folder of its copy.
fn uninstall_as_windows_does(
    folder: &Folder,
    installation: &Installation,
    code: i32,
) -> Option<PathBuf> {
    let status = Command::new(installation.root().join(UNINSTALLER))
        .args(["--silent", "带 空格\""])
        .env("GF_KEY", &folder.key)
        // Windows would keep this folder if the copy worked in it as well.
        .current_dir(installation.root())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(code));
    let args = fs::read_to_string(folder.path.join("args")).unwrap();
    let mut lines = args.lines();
    assert_eq!(lines.next(), Some("--silent|带 空格\""));
    lines.next().map(PathBuf::from)
}

fn data(folder: &Folder) {
    let name = format!("test-{}/", std::process::id());
    let data = UserData::inside(&folder.path, &name);
    assert_eq!(data.size(), 0);
    data.remove().unwrap();
    fs::create_dir_all(data.folder().join("WebView2/缓存")).unwrap();
    fs::write(data.folder().join("settings.json"), "12345").unwrap();
    let cached = data.folder().join("WebView2/缓存/data");
    fs::write(&cached, "1234567").unwrap();
    let mut permissions = fs::metadata(&cached).unwrap().permissions();
    permissions.set_readonly(!is_wine("removing read-only files"));
    fs::set_permissions(&cached, permissions).unwrap();
    assert_eq!(data.size(), 12);

    let ours = format!("GoodFiles/{name}key");
    let other = format!("GoodFiles-{name}key");
    for credential in [&ours, &other] {
        stand_ins::save_credential(credential);
    }
    // With an uninstallation, as the user would.
    let installation = folder.install("one", Behaviour::Closes);
    let removal = folder.uninstall_with(&installation, Some(&data)).unwrap();
    assert!(matches!(removal.data, Some(Ok(()))), "{removal:?}");
    assert!(!data.folder().exists());
    assert!(!stand_ins::has_credential(&ours));
    assert!(stand_ins::remove_credential(&other));

    // Where a developer keeps the data.
    let usual = UserData::of_user().unwrap().unwrap();
    assert!(usual.folder().ends_with(r"Local\GoodFiles"), "{usual:?}");
    for (replacement, is_ours) in [
        (usual.folder().to_owned(), false),
        (usual.folder().join("x"), false),
        (folder.path.clone(), true),
    ] {
        // SAFETY: No other thread runs now.
        unsafe { std::env::set_var("GOODFILES_DATA", &replacement) };
        let found = UserData::of_user().unwrap();
        assert_eq!(found.is_some(), is_ours, "{replacement:?}");
    }
    // SAFETY: As above.
    unsafe { std::env::remove_var("GOODFILES_DATA") };
}

fn downloads(folder: &Folder) {
    let content: Vec<u8> = (0..300_000_u32).map(|byte| byte as u8).collect();
    let answer = |status: &str, length: usize| {
        let mut answer =
            format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")
                .into_bytes();
        answer.extend(&content);
        answer
    };
    let get = |name: &str, answer: Vec<u8>, stop: bool| {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let serve = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut request = [0; 4096];
            let read = stream.read(&mut request).unwrap();
            let _ = stream.write_all(&answer);
            String::from_utf8_lossy(&request[..read]).into_owned()
        });
        let to = folder.path.join(name);
        let mut last = (0, None);
        let result = download(
            &format!("http://{address}/a?b=1"),
            &to,
            &mut |now, total| {
                last = (now, total);
                if stop && now > 0 {
                    return ControlFlow::Break(());
                }
                ControlFlow::Continue(())
            },
        );
        let request = serve.join().unwrap();
        assert!(request.starts_with("GET /a?b=1 HTTP/1.1"), "{request}");
        (result, fs::read(to).unwrap_or_default(), last)
    };
    let size = content.len();
    let (result, file, last) = get("complete", answer("200 OK", size), false);
    result.unwrap();
    assert!(file == content);
    assert_eq!(last, (size as u64, Some(size as u64)));
    let (result, ..) = get("cut", answer("200 OK", size + 1), false);
    assert!(
        matches!(result, Err(DownloadError::Network(_))),
        "{result:?}"
    );
    let (result, ..) = get("missing", answer("404 Not Found", size), false);
    assert!(
        matches!(result, Err(DownloadError::Status(404))),
        "{result:?}"
    );
    let (result, file, _) = get("stopped", answer("200 OK", size), true);
    assert!(
        matches!(result, Err(DownloadError::Cancelled)),
        "{result:?}"
    );
    assert!(file.len() < size);
}

fn trust(folder: &Folder) {
    const MICROSOFT: &str = "Microsoft Corporation";
    assert!(!is_signed_by(&std::env::current_exe().unwrap(), MICROSOFT));
    assert!(!is_signed_by(&folder.path.join("missing.exe"), MICROSOFT));
    if is_wine("programs with signatures") {
        return;
    }
    // Every Windows has Edge; the signatures of the system's own programs are elsewhere.
    let edge = PathBuf::from(std::env::var_os("ProgramFiles(x86)").unwrap())
        .join(r"Microsoft\Edge\Application\msedge.exe");
    assert!(is_signed_by(&edge, MICROSOFT));
    assert!(!is_signed_by(&edge, "Microsoft"));
    let mut changed = fs::read(&edge).unwrap();
    let middle = changed.len() / 2;
    changed[middle] ^= 1;
    let copy = folder.path.join("changed.exe");
    fs::write(&copy, changed).unwrap();
    assert!(!is_signed_by(&copy, MICROSOFT));
}

/// The link still leads to a program that the installer accepts. Does not start it.
fn bootstrapper(folder: &Folder) {
    let program = folder.path.join("setup.exe");
    download(
        BOOTSTRAPPER,
        &program,
        &mut |_, _| ControlFlow::Continue(()),
    )
    .unwrap();
    assert!(is_signed_by(&program, "Microsoft Corporation"));
}
