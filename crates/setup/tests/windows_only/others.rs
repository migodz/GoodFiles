//! What belongs to the user and to other programs: nothing of it is replaced or removed, not
//! even when it has the names that the application uses.

use super::install::{Real, Small, end_application, names};
use super::stand_ins::Behaviour;
use super::{Folder, Running, copy_self, entries, is_wine, junction, mark, within_seconds};
use gf_install::{Installation, PROGRAM, PackageError, State};
use gf_setup::system::*;
use std::fs::{self, OpenOptions};
use std::ops::ControlFlow;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A program of somebody else, which keeps itself in the same way.
struct Other(Vec<(PathBuf, &'static str)>);

impl Other {
    fn in_folder(folder: &Path) -> Self {
        let files = [
            (UNINSTALLER, "uninstalls something else"),
            ("state.json", r#"{"volume": 3}"#),
            ("versions/3.11.4/python.exe", "python"),
            ("versions/~3.12.0/python.exe", "unfinished"),
            // Its name and its content only look like ours.
            ("versions/0.5.0/goodfiles.exe", ""),
            ("versions/0.5.0/release.json", "{}"),
        ];
        let this = Self(files.map(|(name, text)| (folder.join(name), text)).into());
        for (file, content) in &this.0 {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        this
    }

    fn is_intact(&self) {
        for (file, content) in &self.0 {
            assert_eq!(
                fs::read_to_string(file).ok().as_deref(),
                Some(*content),
                "{file:?}"
            );
        }
    }
}

pub fn chosen_folders(folder: &Folder) {
    for name in ["", UNINSTALLER, "versions/3.11.4/python.exe"] {
        let chosen = folder.path.join(format!("chosen-{}", name.len()));
        fs::create_dir(&chosen).unwrap();
        if name.is_empty() {
            assert_eq!(folder_for(&chosen, &folder.registration()), chosen);
            continue;
        }
        fs::create_dir_all(chosen.join(name).parent().unwrap()).unwrap();
        fs::write(chosen.join(name), "mine").unwrap();
        assert_eq!(
            folder_for(&chosen, &folder.registration()),
            chosen.join(NAME),
            "{name}"
        );
    }
    // Written into the registry, where it has to mean the same for every program.
    let here = std::env::current_dir().unwrap();
    assert_eq!(
        folder_for(Path::new("not there"), &folder.registration()),
        here.join("not there")
    );
    let new = folder.path.join("new");
    let long_way = folder.path.join("x").join("..").join("new").join("");
    assert_eq!(folder_for(&long_way, &folder.registration()), new);
    // `join` would only add the last part.
    let mut slash = new.clone().into_os_string();
    slash.push("\\");
    assert_eq!(
        folder_for(slash.as_ref(), &folder.registration()).as_os_str(),
        new.as_os_str()
    );
    let mut verbatim = std::ffi::OsString::from(r"\\?\");
    verbatim.push(&new);
    assert_eq!(folder_for(verbatim.as_ref(), &folder.registration()), new);

    let user = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
    for shared in [
        "Contacts",
        "Desktop",
        "Documents",
        "Downloads",
        "Favorites",
        "Links",
        "Music",
        "Pictures",
        "Saved Games",
        "Searches",
        "Videos",
    ] {
        let shared = user.join(shared);
        assert_eq!(
            folder_for(&shared, &folder.registration()),
            shared.join(NAME)
        );
        // Most of them are empty, or not there, on a computer for tests.
        assert!(!is_usable(&shared, &folder.registration()), "{shared:?}");
    }
}

pub fn occupied(folder: &Folder) {
    let root = folder.path.join("Tools");
    let other = Other::in_folder(&root);
    let installation = Installation::at(&root);
    let result = Small::new(folder, "1.0.0").install_until(folder, &installation, usize::MAX);
    assert!(result.is_err(), "{result:?}");
    other.is_intact();
    assert_eq!(names(&root), ["state.json", UNINSTALLER, "versions"]);
    assert!(folder.registration().folder().is_none());
}

/// Somebody has put them there after the installation.
pub fn versions(folder: &Folder) {
    let installation = Installation::at(folder.path.join("app"));
    Small::new(folder, "1.0.0").install(folder, &installation);
    let mine = ["3.1.4", "~3.2.0", "9.9.9"].map(|name| installation.version(name).join("mine.txt"));
    for file in &mine {
        fs::create_dir(file.parent().unwrap()).unwrap();
        fs::write(file, "mine").unwrap();
    }
    let intact = |when: &str| {
        for file in &mine {
            assert!(file.exists(), "{when}: {file:?}");
        }
    };
    Small::new(folder, "1.1.0").install(folder, &installation);
    intact("update");
    let removal = folder.uninstall(&installation).unwrap();
    intact("removal");
    assert!(removal.is_complete, "{removal:?}");
    let mut kept = removal.kept;
    kept.sort();
    let mut mine = mine.map(|file| file.parent().unwrap().to_owned());
    mine.sort();
    assert_eq!(kept, mine);
    assert_eq!(names(installation.root()), ["versions"]);
    assert_eq!(
        names(&installation.versions()),
        ["3.1.4", "9.9.9", "~3.2.0"]
    );
}

/// The uninstaller goes by the folder that it lies in, and somebody may have copied it.
pub fn copied_uninstaller(folder: &Folder) {
    let root = folder.path.join("Tools");
    let other = Other::in_folder(&root);
    let result = folder.uninstall(&Installation::at(&root));
    assert!(
        matches!(result, Err(UninstallError::Refused(_))),
        "{result:?}"
    );
    other.is_intact();
}

/// Somebody keeps a copy of a version, such as from a backup, where another program is.
pub fn beside_a_copy(folder: &Folder) {
    let own = [
        (UNINSTALLER, "uninstalls something else"),
        (PROGRAM, "another program"),
        ("state.json", r#"{"volume": 3}"#),
        ("state.lock", "locked by another program"),
    ];
    for (index, (name, content)) in own.into_iter().enumerate() {
        let installation = Installation::at(folder.path.join(format!("Tools-{index}")));
        let root = installation.root();
        mark(&installation.version("1.0.0"), "1.0.0");
        fs::write(root.join(name), content).unwrap();
        let intact = || assert_eq!(fs::read_to_string(root.join(name)).unwrap(), content);

        assert_eq!(
            folder_for(root, &folder.registration()),
            root.join(NAME),
            "{name}"
        );
        let result = Small::new(folder, "1.0.0").install_until(folder, &installation, usize::MAX);
        assert!(matches!(result, Err(InstallError::Taken)), "{name}");
        intact();
        let removal = folder.uninstall(&installation).unwrap();
        assert!(removal.is_complete, "{removal:?}");
        assert!(!installation.versions().exists());
        intact();
    }
}

/// Whether it is ours cannot be told, so nobody may say that everything is gone.
pub fn unknown_version(folder: &Folder) {
    let data = UserData::inside(&folder.path, "test-unknown/");
    let settings = data.folder().join("settings.json");
    fs::create_dir(data.folder()).unwrap();
    fs::write(&settings, "mine").unwrap();
    let installation = folder.install("one", Behaviour::Closes);
    let version = installation.version("1.0.0");
    let release = version.join("release.json");
    let content = fs::read(&release).unwrap();
    let stays = |when: &str| {
        let removal = folder.uninstall_with(&installation, Some(&data)).unwrap();
        assert!(!removal.is_complete, "{when}: {removal:?}");
        let left: Vec<_> = removal.left.iter().map(|(path, _)| path).collect();
        assert_eq!(left, [&version], "{when}");
        assert!(removal.kept.is_empty() && removal.data.is_none(), "{when}");
        assert!(folder.registration().belongs_to(&installation));
        assert_eq!(folder.text("DisplayName").as_deref(), Some(NAME));
        assert!(installation.root().join(UNINSTALLER).exists());
        assert!(settings.exists() && version.join("ui/index.html").exists());
    };
    let open = open_alone(&release, 0);
    stays("in use");
    drop(open);
    for (when, damaged) in [
        ("empty", &[][..]),
        ("zeros", &[0; 100]),
        ("cut", &content[..content.len() / 2]),
    ] {
        fs::write(&release, damaged).unwrap();
        stays(when);
    }
    fs::write(&release, content).unwrap();
    let removal = folder.uninstall_with(&installation, Some(&data)).unwrap();
    assert!(removal.is_complete, "{removal:?}");
    assert!(!installation.root().exists() && !settings.exists());
}

/// What the uninstaller could not remove, or a loss of power has left, is no reason to install
/// into a folder in it.
pub fn leftovers(folder: &Folder) {
    let again = |installation: &Installation, when: &str| {
        let root = installation.root();
        assert_eq!(folder_for(root, &folder.registration()), root, "{when}");
        assert!(is_usable(root, &folder.registration()), "{when}");
        Small::new(folder, "1.0.0").install(folder, installation);
        assert_eq!(names(&installation.versions()), ["1.0.0"], "{when}");
        let removal = folder.uninstall(installation).unwrap();
        assert!(removal.is_complete, "{when}: {removal:?}");
        assert!(!root.exists(), "{when}");
    };
    let without_uninstaller = |installation: &Installation| {
        let open = open_alone(&installation.root().join(UNINSTALLER), 1);
        let removal = folder.uninstall(installation).unwrap();
        assert!(!removal.is_complete, "{removal:?}");
        assert_eq!(names(installation.root()), [UNINSTALLER]);
        drop(open);
    };
    let installation = folder.install("one", Behaviour::Closes);
    without_uninstaller(&installation);
    again(&installation, "only the uninstaller");

    // Also of a copy that Windows does not know of.
    let copy = folder.install("copy", Behaviour::Closes);
    let other = folder.install("other", Behaviour::Closes);
    without_uninstaller(&copy);
    assert!(folder.uninstall(&copy).unwrap().is_complete);
    assert!(!copy.root().exists());
    assert!(folder.registration().belongs_to(&other));

    let installation = Installation::at(folder.path.join("app"));
    let unfinished = installation.version("~1.0.0");
    let release = unfinished.join("release.json");
    mark(&unfinished, "1.0.0");
    let whole = fs::read(&release).unwrap();
    for (when, content) in [
        ("no release", None),
        ("empty", Some(&[][..])),
        ("zeros", Some(&[0; 100])),
        ("cut", Some(&whole[..whole.len() / 2])),
        ("whole", Some(&whole)),
    ] {
        fs::create_dir_all(&unfinished).unwrap();
        fs::write(installation.root().join("prepare.lock"), "").unwrap();
        match content {
            Some(content) => fs::write(&release, content).unwrap(),
            None => fs::remove_file(&release).unwrap(),
        }
        again(&installation, when);
    }
}

/// Another program in the same folder, with a shortcut and a command that opens folders.
pub fn neighbours(folder: &Folder) {
    let installation = Installation::at(folder.path.join("Apps"));
    let other = Installation::at(installation.root().join("Other"));
    let command = format!(
        r"HKCU\{}\user\Software\Classes\Directory\shell\open\command",
        folder.key
    );
    let program = format!("\"{}\" \"%1\"", other.launcher().display());
    let args = ["add", &command, "/f", "/ve", "/d", &program];
    assert!(
        Command::new("reg")
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    );
    let link = folder.shortcuts.start_menu.join("Other.lnk");
    folder.shortcuts.create(Place::StartMenu, &other).unwrap();
    fs::rename(link.with_file_name("GoodFiles.lnk"), &link).unwrap();
    let intact = |when: &str| {
        assert!(link.exists(), "{when}");
        let found = Command::new("reg")
            .args(["query", &command, "/ve"])
            .output();
        assert!(found.unwrap().status.success(), "{when}");
    };

    let result = Small::new(folder, "1.0.0").install_until(folder, &installation, 2);
    assert!(result.is_err());
    intact("canceled");
    folder.install("Apps", Behaviour::Closes);
    fs::create_dir(other.root()).unwrap();
    fs::write(other.launcher(), "other").unwrap();
    let removal = folder.uninstall(&installation).unwrap();
    assert!(removal.is_complete, "{removal:?}");
    intact("removal");
    assert!(other.launcher().exists());
}

/// The second one begins before the first is done, and is canceled afterwards.
pub fn two_installers(folder: &Folder) {
    let installation = Installation::at(folder.path.join("app"));
    let mut first = Small::new(folder, "1.0.0");
    let mut second = Some(Small::new(folder, "1.0.0"));
    let (waits, done) = (AtomicBool::new(false), AtomicBool::new(false));
    std::thread::scope(|scope| {
        let (installation, waits, done) = (&installation, &waits, &done);
        let mut other = None;
        first
            .install_with(folder, installation, &mut |_| {
                other.get_or_insert_with(|| {
                    let mut second = second.take().unwrap();
                    let started = scope.spawn(move || {
                        second.install_with(folder, installation, &mut |_| {
                            waits.store(true, Ordering::Relaxed);
                            within_seconds(20, || done.load(Ordering::Relaxed));
                            ControlFlow::Break(())
                        })
                    });
                    within_seconds(20, || waits.load(Ordering::Relaxed));
                    started
                });
                ControlFlow::Continue(())
            })
            .unwrap();
        done.store(true, Ordering::Relaxed);
        let _ = other.unwrap().join().unwrap();
    });
    assert!(installation.launcher().exists());
    assert!(installation.root().join(UNINSTALLER).exists());
    assert_eq!(installation.state().unwrap().current, "1.0.0");
    assert!(installation.has("1.0.0"));
    assert!(folder.registration().belongs_to(&installation));
    for place in [Place::StartMenu, Place::Desktop] {
        assert!(folder.shortcuts.exists(place, &installation));
    }
}

/// While somebody installs, the other installer can be canceled, and the uninstaller waits.
pub fn waiting(folder: &Folder) {
    let installation = Installation::at(folder.path.join("app"));
    Small::new(folder, "1.0.0").install(folder, &installation);
    let mut first = Small::new(folder, "1.1.0");
    let mut second = Some(Small::new(folder, "1.1.0"));
    let start_menu = folder.shortcuts.start_menu.join("GoodFiles.lnk");
    std::thread::scope(|scope| {
        let installation = &installation;
        let mut removal = None;
        first
            .install_with(folder, installation, &mut |_| {
                if let Some(mut second) = second.take() {
                    let canceled =
                        scope.spawn(move || second.install_until(folder, installation, 0));
                    within_seconds(20, || canceled.is_finished());
                    let canceled = canceled.join().unwrap();
                    assert!(
                        matches!(
                            canceled,
                            Err(InstallError::Package(PackageError::Cancelled))
                        ),
                        "{canceled:?}"
                    );

                    let started = scope.spawn(|| folder.uninstall(installation));
                    std::thread::sleep(Duration::from_secs(2));
                    assert!(!started.is_finished());
                    assert!(start_menu.exists() && installation.launcher().exists());
                    removal = Some(started);
                }
                ControlFlow::Continue(())
            })
            .unwrap();
        let removal = removal.unwrap().join().unwrap().unwrap();
        assert!(removal.is_complete, "{removal:?}");
    });
    assert!(!installation.root().exists() && !start_menu.exists());
    assert!(folder.registration().folder().is_none());

    // The other way round, the installer begins in an empty folder, and nothing of what it has
    // installed is removed afterwards.
    let installation = folder.install("app", Behaviour::Hangs);
    std::thread::scope(|scope| {
        let removal = scope.spawn(|| folder.uninstall(&installation));
        within_seconds(20, || !running(&installation).unwrap().is_empty());
        first.install(folder, &installation);
        let removal = removal.join().unwrap().unwrap();
        assert!(removal.is_complete, "{removal:?}");
    });
    assert_eq!(names(&installation.versions()), ["1.1.0"]);
    assert_eq!(installation.state().unwrap(), State::new("1.1.0".into()));
    assert!(installation.launcher().exists() && start_menu.exists());
    assert!(folder.registration().belongs_to(&installation));
}

/// The application prepares an update by itself while the installer is open.
pub fn update_meanwhile(folder: &Folder) {
    let installation = Installation::at(folder.path.join("app"));
    Small::new(folder, "1.0.0").install(folder, &installation);
    let result = Small::new(folder, "1.2.0").install_with(folder, &installation, &mut |_| {
        if !installation.has("1.2.0") {
            return ControlFlow::Continue(());
        }
        mark(&installation.version("1.1.0"), "1.1.0");
        fs::write(installation.program("1.1.0"), "program").unwrap();
        ControlFlow::Break(())
    });
    assert!(result.is_err(), "{result:?}");
    assert_eq!(names(&installation.versions()), ["1.0.0", "1.1.0"]);
}

/// Something else has the file open for longer than a moment.
pub fn unreadable_state(folder: &Folder) {
    let installation = Installation::at(folder.path.join("app"));
    let mut setup = Small::new(folder, "1.0.0");
    setup.install(folder, &installation);
    let release = installation.version("1.0.0").join("release.json");
    for file in [release, installation.root().join("state.json")] {
        let _open = open_alone(&file, 0);
        assert!(installed_version(&installation).is_err(), "{file:?}");
        let result = setup.install_until(folder, &installation, usize::MAX);
        assert!(matches!(result, Err(InstallError::Failed(_))), "{result:?}");
    }
    assert!(folder.registration().belongs_to(&installation));
    for place in [Place::StartMenu, Place::Desktop] {
        assert!(folder.shortcuts.exists(place, &installation));
    }
    assert_eq!(installation.state().unwrap().current, "1.0.0");
}

/// The computer has lost power before the end of the first installation, or the state is gone.
pub fn interrupted(folder: &Folder) {
    let installation = Installation::at(folder.path.join("app"));
    let mut setup = Small::new(folder, "1.0.0");
    // From its beginning, the next installation can find the folder, and Windows does not show
    // it, whatever was there before.
    let key = format!(r"HKCU\{}\{NAME}", folder.key);
    let args = ["add", &key, "/f", "/v", "DisplayName", "/d", "old"];
    assert!(
        Command::new("reg")
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    );
    let check = &mut |_| {
        assert!(folder.registration().belongs_to(&installation));
        assert_eq!(folder.text("DisplayName"), None);
        ControlFlow::Continue(())
    };
    setup.install_with(folder, &installation, check).unwrap();
    fs::remove_file(installation.root().join("state.json")).unwrap();
    assert!(installed_version(&installation).unwrap().is_none());
    assert!(is_usable(installation.root(), &folder.registration()));

    // Canceling takes back only what is new.
    assert!(setup.install_until(folder, &installation, 1).is_err());
    assert!(installation.launcher().exists() && installation.has("1.0.0"));
    assert_eq!(folder.text("DisplayName").as_deref(), Some(NAME));
    assert!(folder.shortcuts.exists(Place::Desktop, &installation));

    fs::remove_file(folder.shortcuts.desktop.join("GoodFiles.lnk")).unwrap();
    setup.install(folder, &installation);
    assert!(folder.shortcuts.exists(Place::Desktop, &installation));
    assert_eq!(installation.state().unwrap(), State::new("1.0.0".into()));

    // The user has removed the application by hand, and has something else there now.
    fs::remove_dir_all(installation.root()).unwrap();
    let other = Other::in_folder(installation.root());
    assert!(!is_usable(installation.root(), &folder.registration()));
    assert!(
        setup
            .install_until(folder, &installation, usize::MAX)
            .is_err()
    );
    other.is_intact();
}

/// On Windows, tests run as an administrator, so this goes through the Explorer.
pub fn opened(folder: &Folder) {
    // The Explorer takes a comma for the end of a path unless there are quotes around it.
    for name in ["有 空格, 与逗号", "无空格,有逗号"] {
        let installation = folder.install(name, Behaviour::Closes);
        start(&installation).unwrap();
        within_seconds(30, || !running(&installation).unwrap().is_empty());
        end_application(&installation);
        fs::remove_file(installation.launcher()).unwrap();
        assert!(start(&installation).is_err());
    }
}

fn open_alone(path: &Path, share: u32) -> fs::File {
    let mut options = OpenOptions::new();
    options.read(true).share_mode(share).open(path).unwrap()
}

/// Whatever keeps a file, Windows still lists the application, so the user can try again. Data
/// goes only with the application.
pub fn retry(folder: &Folder) {
    let data = UserData::inside(&folder.path, "test-retry/");
    let settings = data.folder().join("settings.json");
    fs::create_dir(data.folder()).unwrap();
    fs::write(&settings, "mine").unwrap();
    let installation = Installation::at(folder.path.join("one"));
    let held = [
        installation.version("1.0.0").join("ui/index.html"),
        installation.launcher(),
        installation.root().join(UNINSTALLER),
    ];
    for file in &held {
        folder.install("one", Behaviour::Closes);
        let open = open_alone(file, 1);
        let removal = folder.uninstall_with(&installation, Some(&data)).unwrap();
        drop(open);
        assert!(!removal.is_complete, "{file:?}: {removal:?}");
        // Tells whose the folder is until nothing else is left.
        let release = installation.version("1.0.0").join("release.json");
        assert_eq!(release.exists(), !file.ends_with(UNINSTALLER), "{file:?}");
        assert_eq!(
            folder.text("DisplayName").as_deref(),
            Some(NAME),
            "{file:?}"
        );
        assert!(folder.registration().belongs_to(&installation));
        assert!(installation.root().join(UNINSTALLER).exists());
        assert!(settings.exists(), "{file:?}");
        assert!(removal.data.is_none());
    }
    let removal = folder.uninstall_with(&installation, Some(&data)).unwrap();
    assert!(removal.is_complete, "{removal:?}");
    assert!(!installation.root().exists() && !data.folder().exists());
    assert!(folder.registration().folder().is_none());
}

/// All installations use the same settings and passwords.
pub fn shared_data(folder: &Folder) {
    let data = UserData::inside(&folder.path, "test-shared/");
    fs::create_dir(data.folder()).unwrap();
    let one = folder.install("one", Behaviour::Closes);
    let other = folder.install("other", Behaviour::Closes);
    let removal = folder.uninstall_with(&one, Some(&data)).unwrap();
    assert!(removal.is_complete, "{removal:?}");
    assert!(!one.root().exists());
    assert!(data.folder().exists());
    assert!(
        matches!(&removal.data, Some(Err(DataError::Needed(by))) if by == other.root()),
        "{removal:?}"
    );
    folder.uninstall_with(&other, Some(&data)).unwrap();
    assert!(!data.folder().exists());
}

/// It changes files with the rights of an administrator, and ends by itself.
pub fn elevated(folder: &Folder) {
    let installation = folder.install("one", Behaviour::Closes);
    let program = installation.version("1.1.0").join("goodfiles-elevated.exe");
    super::copy_self(&program);
    let mut helper = Running::start(&program);
    let before = entries(installation.root());
    let result = folder.uninstall(&installation);
    assert!(matches!(result, Err(UninstallError::Busy)), "{result:?}");
    assert!(helper.is_open());
    assert_eq!(entries(installation.root()), before);
    assert!(folder.shortcuts.exists(Place::Desktop, &installation));
    assert!(folder.text("DisplayName").is_some());

    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_secs(1));
            drop(helper);
        });
        assert!(folder.uninstall(&installation).unwrap().is_complete);
    });
}

/// Of the folders around the installation only those go that it has made: not a link that has
/// taken the place of one.
pub fn moved_parent(folder: &Folder) {
    let installation = Installation::at(folder.path.join(r"made\GoodFiles"));
    let made = folder.path.join("made");
    Small::new(folder, "1.0.0").install(folder, &installation);
    let elsewhere = folder.path.join("elsewhere");
    fs::rename(&made, &elsewhere).unwrap();
    if !junction(&made, &elsewhere) {
        return;
    }
    let removal = folder.uninstall(&installation).unwrap();
    assert!(removal.is_complete, "{removal:?}");
    assert!(!installation.root().exists());
    assert!(fs::symlink_metadata(&made).is_ok());
    assert!(elsewhere.exists());
}

/// An update of a copy that Windows did not know of takes over the entry, but not what the entry
/// says about the folders around the other installation.
pub fn made_folders(folder: &Folder) {
    let mine = folder.path.join("mine");
    let copy = Installation::at(mine.join("copy"));
    fs::create_dir(&mine).unwrap();
    Small::new(folder, "1.0.0").install(folder, &copy);
    let installation = Installation::at(folder.path.join(r"made\app"));
    Small::new(folder, "1.0.0").install(folder, &installation);
    // Without the entry, only a real program shows whose it is.
    copy_self(&copy.launcher());
    Small::new(folder, "1.1.0").install(folder, &copy);
    assert!(folder.registration().belongs_to(&copy));
    assert!(folder.uninstall(&copy).unwrap().is_complete);
    assert!(!copy.root().exists());
    assert!(mine.exists());
}

/// `--folder` with the real programs, as a script gives it.
pub fn real(folder: &Folder) {
    let Some(real) = Real::new(folder) else {
        return;
    };
    let setup = real.write("1.0.0", super::stand_ins::WORKS);
    let tools = folder.path.join("Tools");
    let other = Other::in_folder(&tools);
    let silent = ["--silent", "--no-desktop-shortcut", "--folder"];
    for (given, expected) in [
        ("Tools", tools.join(NAME)),
        (r"New\..\New\App", folder.path.join(r"New\App")),
    ] {
        let args = [&silent[..], &[given]].concat();
        assert_eq!(real.run(&setup, &args), 0);
        let installation = Installation::at(&expected);
        assert!(installation.launcher().exists());
        assert_eq!(Registration::default().folder(), Some(expected.clone()));
        let uninstaller = expected.join(UNINSTALLER);
        let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
        let command = super::text(key, "QuietUninstallString").unwrap();
        assert_eq!(command, format!("\"{}\" --silent", uninstaller.display()));
        assert_eq!(real.run(&uninstaller, &["--silent"]), 0);
        within_seconds(10, || !expected.exists());
        assert!(Registration::default().folder().is_none());
        other.is_intact();
    }
    assert!(!folder.path.join("New").exists());
    // Both the folder and the one in it that would be used instead.
    let more = Other::in_folder(&tools.join(NAME));
    let args = [&silent[..], &["Tools"]].concat();
    assert_eq!(real.run(&setup, &args), 11);
    other.is_intact();
    more.is_intact();
    assert!(Registration::default().folder().is_none());
}

/// Windows looks for the libraries of a program in its folder first, and the folder for
/// downloads may have any. Everything here has the name of a library of Windows and is none, so
/// a program does not start, or fails, as soon as it takes one.
pub fn libraries(folder: &Folder) {
    let setup = folder.path.join("setup.exe");
    fs::copy(super::install::SETUP, &setup).unwrap();
    if is_wine("the search for libraries") {
        return;
    }
    let pictures = folder.path.join("pictures");
    let mut render = Command::new(&setup);
    render.args(["--simulate", "install", "--language", "en", "--render"]);
    render.arg(&pictures);
    render.args(["--theme", "light", "--scale", "1"]);
    // This program does not protect itself, which shows that the libraries are in the way.
    let unprotected = folder.path.join("unprotected.exe");
    copy_self(&unprotected);
    let mut unprotected = Command::new(unprotected);
    unprotected.arg("the name of no test");
    assert_eq!(code(&mut unprotected), Some(0));

    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    let mut libraries = names(&system);
    libraries.retain(|name| name.to_ascii_lowercase().ends_with(".dll"));
    assert!(libraries.len() > 1000, "{}", libraries.len());
    let libraries: Vec<_> = libraries
        .iter()
        .map(|name| folder.path.join(name))
        .collect();
    for library in &libraries {
        fs::write(library, "not a library").unwrap();
    }
    assert_ne!(code(&mut unprotected), Some(0));
    for (command, expected) in [(Command::new(&setup).arg("--unknown"), 2), (&mut render, 0)] {
        if code(command) != Some(expected) {
            for library in &libraries {
                fs::remove_file(library).unwrap();
            }
            // One by one, which takes some minutes.
            let mut is_taken = |library: &PathBuf| {
                fs::write(library, "not a library").unwrap();
                let code = code(command);
                fs::remove_file(library).unwrap();
                code != Some(expected)
            };
            let taken: Vec<_> = libraries
                .iter()
                .filter(|library| is_taken(library))
                .map(|library| library.file_name())
                .collect();
            panic!("{command:?} takes {taken:?}");
        }
    }
}

/// `None` when it does not end, such as while Windows shows a message about it.
fn code(command: &mut Command) -> Option<i32> {
    let mut running = Running(command.spawn().unwrap());
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(20) {
        if let Some(status) = running.0.try_wait().unwrap() {
            return status.code();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}
