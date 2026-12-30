//! Installing: every part with folders and keys of the test, then the real programs, which
//! change the computer as they do for a user.

use super::stand_ins::{Behaviour, FAILS, LOG, STAYS, WHAT, WORKS};
use super::{Folder, Running, copy_self, is_wine, mark, text, within_seconds};
use gf_install::{
    ARCHITECTURE, Bundle, Installation, LAUNCHER, Manifest, PROGRAM, PackedFile, Progress,
    PublicKey, Release, Sha256, State, write_bundle,
};
use gf_setup::system::*;
use lzma_rust2::{XzOptions, XzWriter};
use sha2::Digest;
use std::cell::Cell;
use std::fs;
use std::io::Write;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::time::Instant;
use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::LibraryLoader::{
    FindResourceW, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW,
    LoadResource, LockResource, SizeofResource,
};
use windows::Win32::UI::WindowsAndMessaging::{RT_GROUP_ICON, RT_MANIFEST};
use windows::core::{HSTRING, PCWSTR};

pub const SETUP: &str = env!("CARGO_BIN_EXE_goodfiles-setup");
const PAGE: &str = "ui/index.html";

/// A new one for every run.
pub static KEY: LazyLock<[u8; 32]> = LazyLock::new(|| {
    let seed = format!("{:?} {}", std::time::SystemTime::now(), std::process::id());
    sha2::Sha256::digest(seed).into()
});

struct Content {
    size: u64,
    sha256: Sha256,
    packed: Vec<u8>,
}

impl Content {
    fn new(content: &[u8]) -> Self {
        let mut writer = XzWriter::new(Vec::new(), XzOptions::with_preset(0)).unwrap();
        writer.write_all(content).unwrap();
        Self {
            size: content.len() as u64,
            sha256: Sha256(sha2::Sha256::digest(content).into()),
            packed: writer.finish().unwrap(),
        }
    }
}

/// Writes a setup program with this version to `path`.
fn write_setup(path: &Path, version: &str, files: &[(&str, &Content)]) {
    let mut package = Vec::new();
    let mut manifest = Manifest {
        version: version.parse().unwrap(),
        architecture: ARCHITECTURE.into(),
        notes: None,
        files: Vec::new(),
    };
    for (path, content) in files {
        manifest.files.push(PackedFile {
            path: (*path).to_owned(),
            size: content.size,
            sha256: content.sha256,
            offset: package.len() as u64,
            packed: content.packed.len() as u64,
        });
        package.extend(&content.packed);
    }
    let release = Release::sign(&serde_json::to_string(&manifest).unwrap(), &KEY).unwrap();
    let mut file = fs::File::create(path).unwrap();
    let program = fs::read(SETUP).unwrap();
    write_bundle(&program, &release, &mut &*package, &mut file).unwrap();
}

fn noise(length: usize) -> Vec<u8> {
    let blocks = (0_u32..).flat_map(|block| sha2::Sha256::digest(block.to_le_bytes()));
    blocks.take(length).collect()
}

/// A release with programs that only have to be there.
pub struct Small {
    release: Release,
    bundle: Bundle,
}

impl Small {
    pub fn new(folder: &Folder, version: &str) -> Self {
        let path = folder.path.join(format!("setup-{version}.exe"));
        let content = |name: &str| Content::new(format!("{name} {version}").as_bytes());
        write_setup(
            &path,
            version,
            &[
                (PROGRAM, &content("program")),
                (LAUNCHER, &content("launcher")),
                (PAGE, &content("page")),
                // Does not get smaller, so that reading it takes several reports.
                ("large", &Content::new(&noise(600 << 10))),
            ],
        );
        let mut bundle = Bundle::open(&path).unwrap().unwrap();
        let envelope = bundle.release().unwrap();
        Self {
            release: Release::open(&envelope, &[PublicKey::of(&KEY)]).unwrap(),
            bundle,
        }
    }

    pub fn install(&mut self, folder: &Folder, installation: &Installation) {
        self.install_until(folder, installation, usize::MAX)
            .unwrap();
    }

    /// Is canceled when it reports for the `end`th time.
    pub fn install_until(
        &mut self,
        folder: &Folder,
        installation: &Installation,
        end: usize,
    ) -> Result<(), InstallError> {
        let mut reports = 0;
        self.install_with(folder, installation, &mut |_| {
            reports += 1;
            if reports > end {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
    }

    pub fn install_with(
        &mut self,
        folder: &Folder,
        installation: &Installation,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<(), InstallError> {
        Install {
            installation,
            registration: &folder.registration(),
            shortcuts: &folder.shortcuts,
            release: &self.release,
            bundle: &mut self.bundle,
            desktop_shortcut: true,
        }
        .run(progress)
    }
}

fn installed(installation: &Installation) -> String {
    let version = installed_version(installation).unwrap();
    version.unwrap().to_string()
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap()
}

/// Everything in a folder, with its content.
fn everything(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.push((path.clone(), Vec::new()));
            found.extend(everything(&path));
        } else {
            found.push((path.clone(), fs::read(&path).unwrap()));
        }
    }
    found.sort();
    found
}

pub fn first(folder: &Folder) {
    let installation = Installation::at(folder.path.join(r"a\b"));
    assert!(installed_version(&installation).unwrap().is_none());
    let mut setup = Small::new(folder, "1.0.0");
    setup.install(folder, &installation);
    let root = installation.root();
    assert_eq!(
        installation.stored().unwrap().unwrap(),
        State::new("1.0.0".into())
    );
    assert_eq!(read(installation.program("1.0.0")), "program 1.0.0");
    assert_eq!(read(installation.version("1.0.0").join(PAGE)), "page 1.0.0");
    assert_eq!(read(installation.launcher()), "launcher 1.0.0");
    // The program without the package.
    assert!(fs::read(root.join(UNINSTALLER)).unwrap() == fs::read(SETUP).unwrap());
    for place in [Place::StartMenu, Place::Desktop] {
        assert!(folder.shortcuts.exists(place, &installation));
    }
    assert!(folder.registration().belongs_to(&installation));
    assert_eq!(folder.text("DisplayVersion").unwrap(), "1.0.0");
    assert!(folder.number("EstimatedSize") > 1000);
    assert_eq!(installed(&installation), "1.0.0");

    let removal = folder.uninstall(&installation).unwrap();
    assert!(removal.is_complete);
    assert!(!root.exists() && folder.text("DisplayName").is_none());

    // The folder around it goes as well, but not while it has something of the user, nor when
    // it was there before.
    let around = folder.path.join("a");
    assert!(!around.exists());
    setup.install(folder, &installation);
    fs::write(around.join("mine"), "").unwrap();
    folder.uninstall(&installation).unwrap();
    assert_eq!(names(&around), ["mine"]);
    fs::remove_file(around.join("mine")).unwrap();
    setup.install(folder, &installation);
    folder.uninstall(&installation).unwrap();
    assert!(around.exists());
    fs::remove_dir(&around).unwrap();
    setup.install(folder, &installation);
    // A repair does not forget that.
    setup.install(folder, &installation);
    folder.uninstall(&installation).unwrap();
    assert!(!around.exists());
}

pub fn canceled(folder: &Folder) {
    let mut setup = Small::new(folder, "1.0.0");
    let parent = folder.path.join("new");
    let installation = Installation::at(parent.join("GoodFiles"));
    let mut end = 0;
    while let Err(error) = setup.install_until(folder, &installation, end) {
        assert!(matches!(
            error,
            InstallError::Package(gf_install::PackageError::Cancelled)
        ));
        assert!(!parent.exists(), "{end}: {:?}", everything(&parent));
        assert!(folder.registration().folder().is_none());
        end += 1;
    }
    // At least before, while and after the files are written.
    assert!(end > 3, "{end}");
    assert!(installation.launcher().exists());
}

pub fn failed(folder: &Folder) {
    let mut setup = Small::new(folder, "1.0.0");
    // Folders of the user in the way: early, and at the very last step.
    for (index, name) in [PROGRAM, UNINSTALLER, "state.new"].into_iter().enumerate() {
        let installation = Installation::at(folder.path.join(format!("taken-{index}")));
        let mine = installation.root().join(name).join("mine");
        fs::create_dir_all(mine.parent().unwrap()).unwrap();
        fs::write(&mine, "mine").unwrap();
        // Left by an installation that did not finish, without which the folder is somebody
        // else's.
        mark(&installation.version("~0.9.0"), "0.9.0");
        let before = everything(installation.root());
        let error = setup.install_until(folder, &installation, usize::MAX);
        assert!(
            matches!(error, Err(InstallError::Failed(_))),
            "{name}: {error:?}"
        );
        assert_eq!(everything(installation.root()), before);
        assert!(folder.registration().folder().is_none());
        assert_eq!(everything(&folder.shortcuts.start_menu), []);
        assert_eq!(everything(&folder.shortcuts.desktop), []);
    }
}

pub fn update(folder: &Folder) {
    let installation = Installation::at(folder.path.join("app"));
    Small::new(folder, "1.0.0").install(folder, &installation);
    // The user does not want this one any more.
    fs::remove_file(folder.shortcuts.desktop.join("GoodFiles.lnk")).unwrap();
    installation
        .change(|state| {
            state.failed = Some(gf_install::Failure {
                version: "1.1.0".into(),
                reason: "crashed".into(),
            });
        })
        .unwrap();
    // The launcher is running, so its file cannot be overwritten.
    fs::remove_file(installation.launcher()).unwrap();
    copy_self(&installation.launcher());
    Behaviour::Closes.write(&installation);
    let running = Running::start(&installation.launcher());

    let mut setup = Small::new(folder, "1.1.0");
    setup.install(folder, &installation);
    assert_eq!(read(installation.launcher()), "launcher 1.1.0");
    let state = installation.state().unwrap();
    // The launcher switches, and can take it back.
    assert_eq!(state.current, "1.0.0");
    assert_eq!(state.next.as_deref(), Some("1.1.0"));
    assert_eq!(state.failed, None);
    assert_eq!(read(installation.program("1.0.0")), "program 1.0.0");
    assert_eq!(read(installation.program("1.1.0")), "program 1.1.0");
    assert_eq!(folder.text("DisplayVersion").unwrap(), "1.1.0");
    assert!(!folder.shortcuts.exists(Place::Desktop, &installation));
    assert_eq!(installed(&installation), "1.1.0");
    drop(running);

    let before = everything(installation.root());
    let error = Small::new(folder, "1.0.5").install_until(folder, &installation, usize::MAX);
    let Err(InstallError::Newer(newer)) = error else {
        panic!("{error:?}");
    };
    assert_eq!(newer.to_string(), "1.1.0");
    assert_eq!(everything(installation.root()), before);
}

pub fn unfinished_update(folder: &Folder) {
    let installation = Installation::at(folder.path.join("app"));
    Small::new(folder, "1.0.0").install(folder, &installation);
    let state = read(installation.root().join("state.json"));
    let version = everything(&installation.version("1.0.0"));
    let unchanged = |what: &str| {
        assert_eq!(
            read(installation.root().join("state.json")),
            state,
            "{what}"
        );
        let versions = fs::read_dir(installation.versions()).unwrap().count();
        assert_eq!(versions, 1, "{what}");
        assert_eq!(everything(&installation.version("1.0.0")), version);
        // Either one starts every version.
        assert!(read(installation.launcher()).starts_with("launcher"));
        assert!(installation.root().join(UNINSTALLER).exists());
        assert_eq!(folder.text("DisplayVersion").unwrap(), "1.0.0");
        assert!(folder.shortcuts.exists(Place::StartMenu, &installation));
    };

    let mut setup = Small::new(folder, "1.1.0");
    let path = folder.path.join("setup-1.1.0.exe");
    let good = fs::read(&path).unwrap();
    // In the last file of the package.
    let page = Content::new(b"page 1.1.0").packed;
    let at = good.windows(page.len()).rposition(|part| part == page);
    let mut damaged = good.clone();
    damaged[at.unwrap() + page.len() / 2] ^= 1;
    fs::write(&path, damaged).unwrap();
    let error = setup.install_until(folder, &installation, usize::MAX);
    assert!(
        matches!(
            error,
            Err(InstallError::Package(gf_install::PackageError::Damaged(_)))
        ),
        "{error:?}"
    );
    unchanged("damaged");
    fs::write(&path, good).unwrap();

    let mut end = 0;
    while setup.install_until(folder, &installation, end).is_err() {
        unchanged(&format!("canceled at {end}"));
        end += 1;
    }
    assert!(end > 3, "{end}");
    assert_eq!(installation.state().unwrap().next.unwrap(), "1.1.0");
}

pub fn repair(folder: &Folder) {
    let installation = Installation::at(folder.path.join("app"));
    let mut setup = Small::new(folder, "1.0.0");
    setup.install(folder, &installation);
    let damage = || {
        fs::remove_file(installation.launcher()).unwrap();
        fs::remove_file(installation.root().join(UNINSTALLER)).unwrap();
        fs::remove_file(folder.shortcuts.start_menu.join("GoodFiles.lnk")).unwrap();
    };
    damage();
    setup.install(folder, &installation);
    assert_eq!(read(installation.launcher()), "launcher 1.0.0");
    assert!(installation.root().join(UNINSTALLER).exists());
    assert!(folder.shortcuts.exists(Place::StartMenu, &installation));
    // The version itself was all right.
    assert_eq!(installation.state().unwrap(), State::new("1.0.0".into()));

    fs::write(installation.version("1.0.0").join(PAGE), "changed").unwrap();
    setup.install(folder, &installation);
    let state = installation.state().unwrap();
    assert_eq!(state.next.as_deref(), Some("1.0.0+2"));
    let page = installation.version("1.0.0+2").join(PAGE);
    assert_eq!(read(page), "page 1.0.0");
    assert_eq!(installed(&installation), "1.0.0");

    // Nothing is left that could start, so nothing has to be tried.
    fs::remove_dir_all(installation.versions()).unwrap();
    fs::create_dir(installation.versions()).unwrap();
    setup.install(folder, &installation);
    assert_eq!(installation.state().unwrap(), State::new("1.0.0".into()));
}

/// Also in the finished file, where everything else follows behind the program.
pub fn resources(folder: &Folder) {
    let setup = folder.path.join("setup.exe");
    write_setup(&setup, "1.0.0", &[(PROGRAM, &Content::new(b"program"))]);
    let path = HSTRING::from(setup.as_path());
    // SAFETY: The library stays open while its parts are read, and the sizes are theirs.
    unsafe {
        let flags = LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE;
        let library = LoadLibraryExW(&path, None, flags).unwrap();
        let resource = |kind| {
            let first = PCWSTR(std::ptr::without_provenance(1));
            let found = FindResourceW(Some(library), first, kind);
            assert!(
                !found.is_invalid(),
                "{}",
                windows::core::Error::from_thread()
            );
            let size = SizeofResource(Some(library), found) as usize;
            let data = LockResource(LoadResource(Some(library), found).unwrap());
            std::slice::from_raw_parts(data.cast::<u8>(), size)
        };
        let manifest = str::from_utf8(resource(RT_MANIFEST)).unwrap();
        for part in ["asInvoker", "PerMonitorV2", "longPathAware", ">UTF-8<"] {
            assert!(manifest.contains(part), "{part}");
        }
        // Every size that Windows shows at 100% to 400%.
        assert_eq!(resource(RT_GROUP_ICON)[4], 9);
        FreeLibrary(library).unwrap();

        let mut info = vec![0_u8; GetFileVersionInfoSizeW(&path, None) as usize];
        GetFileVersionInfoW(&path, None, info.len() as u32, info.as_mut_ptr().cast()).unwrap();
        for (language, expected) in [("0409", "GoodFiles Setup"), ("0804", "GoodFiles 安装程序")]
        {
            let name = format!(r"\StringFileInfo\{language}04B0\FileDescription");
            let (mut value, mut length) = (std::ptr::null_mut(), 0);
            let block = info.as_ptr().cast();
            let found = VerQueryValueW(block, &HSTRING::from(name), &mut value, &mut length);
            // Windows reads the version in one language, that of the user.
            if found.as_bool() {
                let text = std::slice::from_raw_parts(value.cast::<u16>(), length as usize - 1);
                assert_eq!(String::from_utf16(text).unwrap(), expected);
                return;
            }
        }
        panic!("no description");
    }
}

/// Runs the real setup program and uninstaller as winget does, with a launcher and an
/// application that only write down what starts.
pub struct Real<'a> {
    folder: &'a Folder,
    program: Content,
    /// Where a developer keeps the data, unless [`Real::of_developer`] is false.
    data: PathBuf,
    of_developer: Cell<bool>,
    log: PathBuf,
    _runtime: Runtime,
}

impl<'a> Real<'a> {
    /// `None` where these programs must not or cannot run.
    pub fn new(folder: &'a Folder) -> Option<Self> {
        let wanted = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        if !wanted("CI") && !wanted("GOODFILES_TEST_INSTALL") {
            println!("  skipped: changes the computer, needs CI=true or GOODFILES_TEST_INSTALL=1");
            return None;
        }
        if cfg!(not(debug_assertions)) {
            println!("  skipped: only a program for tests accepts a key at run time");
            return None;
        }
        if !is_supported().unwrap() {
            println!("  skipped: needs {MINIMUM_NAME}");
            return None;
        }
        let shortcuts = Shortcuts::of_user().unwrap();
        assert!(
            Registration::default().folder().is_none()
                && !shortcuts.start_menu.join("GoodFiles.lnk").exists()
                && !shortcuts.desktop.join("GoodFiles.lnk").exists(),
            "GoodFiles is installed on this computer"
        );
        let data = folder.path.join("data");
        fs::create_dir(&data).unwrap();
        fs::write(data.join("settings"), "mine").unwrap();
        Some(Self {
            folder,
            program: Content::new(&fs::read(std::env::current_exe().unwrap()).unwrap()),
            data,
            of_developer: Cell::new(true),
            log: folder.path.join("log"),
            _runtime: Runtime::pretend(),
        })
    }

    /// Writes a setup program, whose application does `what`.
    pub fn write(&self, version: &str, what: &str) -> PathBuf {
        let path = self.folder.path.join(format!("setup-{version}.exe"));
        let what = Content::new(what.as_bytes());
        let program = &self.program;
        let files = [(PROGRAM, program), (LAUNCHER, program), (WHAT, &what)];
        write_setup(&path, version, &files);
        path
    }

    /// Works in the folder of the test. Returns the exit code.
    pub fn run(&self, program: &Path, args: &[&str]) -> i32 {
        let since = Instant::now();
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(&self.folder.path)
            .env(LOG, &self.log)
            .env("GOODFILES_PUBLIC_KEY", PublicKey::of(&KEY).to_string());
        if self.of_developer.get() {
            command.env("GOODFILES_DATA", &self.data);
        } else {
            command.env_remove("GOODFILES_DATA");
        }
        let code = command.status().unwrap().code().unwrap();
        let name = program.file_name().unwrap().display();
        println!(
            "  {name} {args:?}: {code} ({} ms)",
            since.elapsed().as_millis()
        );
        code
    }
}

pub fn real(folder: &Folder) {
    let Some(programs) = Real::new(folder) else {
        return;
    };
    let registration = Registration::default();
    let shortcuts = Shortcuts::of_user().unwrap();
    let start_menu = shortcuts.start_menu.join("GoodFiles.lnk");
    let desktop = shortcuts.desktop.join("GoodFiles.lnk");
    let before = [&shortcuts.start_menu, &shortcuts.desktop].map(|folder| names(folder));
    let installation = Installation::at(folder.path.join("GoodFiles 应用"));
    let root = installation.root();
    let Real { data, log, .. } = &programs;
    let write = |version: &str, what: &str| programs.write(version, what);
    let run = |program: &Path, args: &[&str]| programs.run(program, args);
    let started = |expected: &[&str]| {
        let lines = || {
            let lines = fs::read_to_string(log).unwrap_or_default();
            lines.lines().map(str::to_owned).collect::<Vec<_>>()
        };
        // The launcher only waits for new versions.
        within_seconds(20, || lines().len() >= expected.len());
        assert_eq!(lines(), expected);
        fs::remove_file(log).unwrap();
    };
    let shown = |name: &str| {
        let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
        text(key, name).unwrap()
    };

    let first = write("1.0.0", WORKS);

    // A download that broke off, and one that somebody has changed.
    let broken = folder.path.join("broken.exe");
    let content = fs::read(&first).unwrap();
    fs::write(&broken, &content[..content.len() - 100_000]).unwrap();
    let to_folder = ["--silent", "--folder", root.to_str().unwrap()];
    assert_eq!(run(&broken, &to_folder), 12);
    let mut content = content;
    let middle = fs::metadata(SETUP).unwrap().len() as usize + 100_000;
    content[middle] ^= 1;
    fs::write(&broken, content).unwrap();
    assert_eq!(run(&broken, &to_folder), 12);
    assert!(!root.exists() && registration.folder().is_none() && !start_menu.exists());

    assert_eq!(run(&first, &to_folder), 0);
    assert!(registration.belongs_to(&installation));
    assert_eq!(shown("DisplayVersion"), "1.0.0");
    assert!(start_menu.exists() && desktop.exists());
    assert_eq!(run(&installation.launcher(), &["C:\\a b"]), 0);
    started(&[r"1.0.0 C:\a b"]);

    // Finds the installation by itself.
    let second = write("1.1.0", STAYS);
    assert_eq!(run(&second, &["--silent"]), 0);
    assert_eq!(installation.state().unwrap().current, "1.0.0");
    assert_eq!(run(&installation.launcher(), &[]), 0);
    started(&["1.1.0 "]);
    assert_eq!(installation.state().unwrap(), State::new("1.1.0".into()));
    assert!(installation.runs("1.1.0"));

    // Over the running application. Wine cannot ask it to close.
    let third = write("1.2.0", FAILS);
    if is_wine("closing the application") {
        assert_eq!(run(&third, &["--silent"]), 15);
        assert_eq!(installation.state().unwrap(), State::new("1.1.0".into()));
        end_application(&installation);
    }
    assert_eq!(run(&third, &["--silent"]), 0);
    assert!(!installation.runs("1.1.0"));
    assert_eq!(shown("DisplayVersion"), "1.2.0");
    assert_eq!(run(&installation.launcher(), &[]), 0);
    started(&["1.2.0 ", "1.1.0 "]);
    let state = installation.state().unwrap();
    assert_eq!(state.current, "1.1.0");
    assert_eq!(state.failed.unwrap().version, "1.2.0");
    if is_wine("closing the application") {
        end_application(&installation);
    }

    assert_eq!(run(&first, &["--silent"]), 17);
    assert_eq!(installation.state().unwrap().current, "1.1.0");

    fs::remove_file(installation.launcher()).unwrap();
    fs::remove_file(&start_menu).unwrap();
    fs::write(installation.version("1.1.0").join(WHAT), "changed").unwrap();
    assert_eq!(run(&second, &["--silent"]), 0);
    assert!(start_menu.exists());
    assert_eq!(run(&installation.launcher(), &[]), 0);
    started(&["1.1.0+2 "]);
    assert_eq!(shown("DisplayVersion"), "1.1.0");
    if is_wine("closing the application") {
        end_application(&installation);
    }

    // Data in a folder of a developer's choice stays, whatever is asked.
    let uninstaller = root.join(UNINSTALLER);
    assert_eq!(run(&uninstaller, &["--silent", "--delete-data"]), 0);
    within_seconds(10, || !root.exists());
    started(&[&format!("1.1.0+2 {REMOVE_INTEGRATION}")]);
    assert_eq!(read(data.join("settings")), "mine");
    assert!(registration.folder().is_none());

    let usual = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join(NAME);
    if usual.exists() {
        println!(
            "  skipped: deleting {}, which was there before",
            usual.display()
        );
    } else {
        programs.of_developer.set(false);
        fs::create_dir(&usual).unwrap();
        fs::write(usual.join("settings"), "mine").unwrap();
        for (args, stays) in [
            (&["--silent"][..], true),
            (&["--silent", "--delete-data"], false),
        ] {
            assert_eq!(run(&first, &to_folder), 0);
            assert_eq!(run(&uninstaller, args), 0);
            within_seconds(10, || !root.exists());
            assert_eq!(usual.exists(), stays);
        }
    }

    let after = [&shortcuts.start_menu, &shortcuts.desktop].map(|folder| names(folder));
    assert_eq!(after, before);
    clear_copies();
    let copies = names(&std::env::temp_dir());
    let copies: Vec<_> = copies
        .iter()
        .filter(|name| name.starts_with("goodfiles-uninstall"))
        .collect();
    assert!(copies.is_empty(), "{copies:?}");
}

/// Without the runtime, the installer would get it from the internet. Wine cannot run it, so
/// there the registry only says that it is installed.
struct Runtime(bool);

impl Runtime {
    const KEY: &str =
        r"HKCU\Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

    fn pretend() -> Self {
        let this = Self(runtime_version().is_none() && is_wine("WebView2"));
        if this.0 {
            this.change(&["add", Self::KEY, "/v", "pv", "/d", "1.0.0.0", "/f"]);
            assert!(runtime_version().is_some());
        }
        this
    }

    fn change(&self, args: &[&str]) {
        let status = Command::new("reg").args(args).status();
        assert!(status.unwrap().success());
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if self.0 {
            self.change(&["delete", Self::KEY, "/f"]);
        }
    }
}

pub fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten();
    let mut names: Vec<_> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

pub fn end_application(installation: &Installation) {
    for program in running(installation).unwrap() {
        let id = program.id.to_string();
        let ended = Command::new("taskkill").args(["/f", "/pid", &id]).status();
        assert!(ended.unwrap().success());
    }
    within_seconds(10, || running(installation).unwrap().is_empty());
}
