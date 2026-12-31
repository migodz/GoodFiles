//! Installs and removes the application for the window and for `--silent`: decides what this
//! program is, runs the steps in their order, and says what went wrong in words that the
//! window knows. The steps themselves are in `gf_setup::system`.

use crate::ui::work::{Choice, Installed, Problem, Progress, Start, Step, Task, Unsuitable, Work};
use gf_install::{Bundle, Installation, PackageError, PublicKey, Release, version_of};
use gf_setup::system::{self, *};
use std::io::{self, ErrorKind};
use std::ops::ControlFlow;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Those that releases are signed with, separated by commas: two while one replaces the other.
/// Without any, this program installs nothing.
const KEYS: Option<&str> = option_env!("GOODFILES_PUBLIC_KEY");

/// For the application to take back what it has registered with Windows. It does so without a
/// window, but may have to wait for the disk.
const INTEGRATION: Duration = Duration::from_secs(20);

pub struct Installer {
    role: Role,
    /// What `open` starts.
    installation: Mutex<Installation>,
}

enum Role {
    /// With a package behind the program, once it was looked for.
    Setup(Mutex<Option<Bundle>>),
    /// The copy of `uninstall.exe` that does its work.
    Uninstaller(Original),
    /// An `uninstall.exe` that could not make its copy.
    Stuck(Problem),
}

impl Installer {
    pub fn setup() -> Self {
        Self {
            role: Role::Setup(Mutex::default()),
            installation: Mutex::new(Installation::at(PathBuf::new())),
        }
    }

    pub fn uninstaller(original: Original) -> Self {
        Self {
            installation: Mutex::new(original.installation().clone()),
            role: Role::Uninstaller(original),
        }
    }

    pub fn stuck(installation: Installation, error: &io::Error) -> Self {
        Self {
            role: Role::Stuck(other(error)),
            installation: Mutex::new(installation),
        }
    }

    fn start_setup(&self, bundle: &mut Bundle) -> Result<Start, Problem> {
        clear_copies();
        if !is_supported().map_err(|error| other(&error))? {
            return Err(Problem::Windows {
                required: MINIMUM_NAME.to_owned(),
            });
        }
        let release = release(bundle)?;
        let version = &release.manifest().version;
        let folder = self.usual_folder().map_err(|error| other(&error))?;
        let installation = Installation::at(&folder);
        let installed =
            installed_version(&installation).map_err(|error| write_problem(&error, &folder, 0))?;
        let start = Start {
            version: version.to_string(),
            running: is_running(&installation),
            folder,
            task: Task::Install {
                installed: match installed {
                    None => Installed::No,
                    Some(installed) if installed < *version => {
                        Installed::Older(installed.to_string())
                    }
                    Some(installed) if installed > *version => {
                        Installed::Newer(installed.to_string())
                    }
                    Some(_) => Installed::Same,
                },
                size: installed_size(&release, bundle),
            },
        };
        *lock(&self.installation) = installation;
        Ok(start)
    }

    /// Where the application is, or was, or goes by itself.
    fn usual_folder(&self) -> io::Result<PathBuf> {
        let registration = Registration::default();
        // The user may have removed it by hand, and may have something else there since then.
        let is_still_there = |folder: &PathBuf| folder.is_dir() && is_usable(folder, &registration);
        match registration.folder().filter(is_still_there) {
            Some(folder) => Ok(folder),
            None => Ok(folder_for(&default_folder()?, &registration)),
        }
    }

    fn start_uninstaller(&self) -> Start {
        let installation = lock(&self.installation);
        // The one that runs, also when an update waits for the next start.
        let state = installation.state().ok();
        let version = state.and_then(|state| version_of(&state.current));
        Start {
            version: version
                .map(|version| version.to_string())
                .unwrap_or_default(),
            folder: installation.root().to_owned(),
            running: is_running(&installation),
            task: Task::Uninstall,
        }
    }

    fn install(
        &self,
        bundle: &mut Bundle,
        choice: &Choice,
        progress: &Progress,
    ) -> Result<(), Problem> {
        let release = release(bundle)?;
        let installation = Installation::at(&choice.folder);
        *lock(&self.installation) = installation.clone();
        let needed = installed_size(&release, bundle);
        let is_first = installed_version(&installation)
            .map_err(|error| write_problem(&error, &choice.folder, needed))?
            .is_none();
        check(&choice.folder, needed)
            .map(drop)
            .or_else(|problem| match problem {
                // It is there already, so it works there.
                system::Problem::Full { .. } | system::Problem::ReadOnly => Err(problem),
                _ if is_first => Err(problem),
                _ => Ok(()),
            })
            .map_err(|problem| unsuitable(problem, &choice.folder))?;
        // The installation checks it again. This is before anything else happens.
        if !is_usable(&choice.folder, &Registration::default()) {
            return Err(Problem::Folder(Unsuitable::Taken));
        }
        close(&installation)?;

        let go_on = || match progress.canceled() {
            true => ControlFlow::Break(()),
            false => ControlFlow::Continue(()),
        };
        if runtime_version().is_none() {
            progress.report(Step::WebView, None);
            install_runtime(&mut |_| go_on()).map_err(|error| match error {
                RuntimeError::Cancelled => Problem::Canceled,
                _ => Problem::WebView,
            })?;
        }

        progress.report(Step::Files, None);
        Install {
            installation: &installation,
            registration: &Registration::default(),
            shortcuts: &Shortcuts::of_user().map_err(|error| other(&error))?,
            release: &release,
            bundle,
            desktop_shortcut: choice.desktop_shortcut,
        }
        .run(&mut |at| {
            if at.total > 0 {
                progress.report(Step::Files, Some(at.done as f32 / at.total as f32));
            }
            go_on()
        })
        .map_err(|error| match error {
            InstallError::Taken => Problem::Folder(Unsuitable::Taken),
            InstallError::Newer(installed)
            | InstallError::Package(PackageError::Older(installed)) => Problem::Newer {
                installed: installed.to_string(),
            },
            InstallError::Package(PackageError::Cancelled) => Problem::Canceled,
            InstallError::Package(PackageError::Signature | PackageError::Damaged(_)) => {
                Problem::Damaged
            }
            InstallError::Package(PackageError::Source(error)) => other(&error),
            InstallError::Package(PackageError::Write(error)) | InstallError::Failed(error) => {
                write_problem(&error, &choice.folder, needed)
            }
        })
    }

    fn uninstall(
        &self,
        original: &Original,
        delete_data: bool,
        progress: &Progress,
    ) -> Result<(), Problem> {
        let installation = original.installation();
        close(installation)?;
        progress.report(Step::Remove, None);
        let data = match delete_data {
            true => UserData::of_user().map_err(|error| other(&error))?,
            false => None,
        };
        let removal = Uninstall {
            installation,
            registration: &Registration::default(),
            shortcuts: &Shortcuts::of_user().map_err(|error| other(&error))?,
            entries: &Entries::default(),
            data: data.as_ref(),
            original: Some(original),
            integration_time: INTEGRATION,
        }
        .run()
        .map_err(|error| match error {
            UninstallError::Refused(folder) => Problem::AccessDenied { folder },
            UninstallError::Running(programs) => in_use(&programs),
            UninstallError::Busy => Problem::Busy,
            UninstallError::Installing => in_use(&[]),
            UninstallError::Failed(error) => other(&error),
        })?;
        if !removal.is_complete {
            // Trying again does not help until the user has removed it.
            let damaged = removal.left.into_iter();
            let damaged = damaged.filter(|(_, error)| error.kind() == ErrorKind::InvalidData);
            if let Some((folder, _)) = damaged.into_iter().next() {
                return Err(Problem::AccessDenied { folder });
            }
            return Err(in_use(&running(installation).unwrap_or_default()));
        }
        match removal.data {
            Some(Err(DataError::Refused(folder))) => Err(Problem::Data { folder }),
            Some(Err(DataError::Needed(by))) => Err(Problem::DataNeeded { by }),
            Some(Err(DataError::Failed(_))) => Err(Problem::Data {
                folder: data
                    .map(|data| data.folder().to_owned())
                    .unwrap_or_default(),
            }),
            // Without `data` a developer keeps theirs in the usual folder.
            Some(Ok(())) | None => match removal.kept.into_iter().next() {
                Some(folder) => Err(Problem::Kept { folder }),
                None => Ok(()),
            },
        }
    }
}

impl Work for Installer {
    fn uninstalls(&self) -> bool {
        !matches!(self.role, Role::Setup(_))
    }

    fn start(&self) -> Result<Start, Problem> {
        match &self.role {
            Role::Setup(bundle) => self.start_setup(lock(bundle).insert(open_bundle()?)),
            Role::Uninstaller(_) | Role::Stuck(_) => Ok(self.start_uninstaller()),
        }
    }

    fn folder_in(&self, chosen: &Path) -> PathBuf {
        folder_for(chosen, &Registration::default())
    }

    fn install(&self, choice: &Choice, progress: &Progress) -> Result<(), Problem> {
        match &self.role {
            Role::Setup(bundle) => match &mut *lock(bundle) {
                Some(bundle) => self.install(bundle, choice, progress),
                None => Err(Problem::Damaged),
            },
            _ => Err(Problem::Damaged),
        }
    }

    fn uninstall(&self, delete_data: bool, progress: &Progress) -> Result<(), Problem> {
        match &self.role {
            Role::Uninstaller(original) => self.uninstall(original, delete_data, progress),
            Role::Stuck(problem) => Err(problem.clone()),
            _ => Err(Problem::Damaged),
        }
    }

    fn open(&self) -> io::Result<()> {
        start(&lock(&self.installation))
    }
}

/// The package behind this program.
fn open_bundle() -> Result<Bundle, Problem> {
    match std::env::current_exe().and_then(|program| Bundle::open(&program)) {
        Ok(Some(bundle)) => Ok(bundle),
        // Also when only the beginning was downloaded.
        Ok(None) => Err(Problem::Damaged),
        Err(error) if error.kind() == ErrorKind::InvalidData => Err(Problem::Damaged),
        Err(error) => Err(other(&error)),
    }
}

fn release(bundle: &mut Bundle) -> Result<Release, Problem> {
    let keys = keys().ok_or(Problem::NoKey)?;
    let envelope = bundle.release().map_err(|error| other(&error))?;
    Release::open(&envelope, &keys).map_err(|_| Problem::Damaged)
}

fn keys() -> Option<Vec<PublicKey>> {
    let keys = KEYS.map(str::to_owned);
    // For tests, which make a new key every time.
    #[cfg(debug_assertions)]
    let keys = keys.or_else(|| std::env::var("GOODFILES_PUBLIC_KEY").ok());
    let keys: Vec<_> = keys?
        .split(',')
        .filter_map(|key| key.parse().ok())
        .collect();
    (!keys.is_empty()).then_some(keys)
}

fn is_running(installation: &Installation) -> bool {
    running(installation).is_ok_and(|programs| programs.iter().any(Program::is_application))
}

fn close(installation: &Installation) -> Result<(), Problem> {
    close_application(installation).map_err(|error| match error {
        CloseError::Refused(_) => Problem::Busy,
        CloseError::NotResponding(programs) => in_use(&programs),
        CloseError::Failed(error) => other(&error),
    })
}

fn in_use(programs: &[Program]) -> Problem {
    let name = programs
        .first()
        .and_then(|program| program.path.file_name());
    Problem::InUse {
        program: name.map(|name| name.to_string_lossy().into_owned()),
    }
}

fn unsuitable(problem: system::Problem, folder: &Path) -> Problem {
    Problem::Folder(match problem {
        system::Problem::Full { needed, free } => {
            return Problem::DiskFull {
                needed,
                free,
                drive: drive(folder),
            };
        }
        system::Problem::ReadOnly => {
            return Problem::AccessDenied {
                folder: folder.to_owned(),
            };
        }
        system::Problem::Unavailable => Unsuitable::Unavailable,
        system::Problem::Network => Unsuitable::Network,
        system::Problem::Removable => Unsuitable::Removable,
        system::Problem::System => Unsuitable::System,
        system::Problem::Data => Unsuitable::Data,
        system::Problem::TooLong => Unsuitable::TooLong,
    })
}

fn write_problem(error: &io::Error, folder: &Path, needed: u64) -> Problem {
    const SHARING_VIOLATION: i32 = 32;
    match error.kind() {
        // What the check has not seen coming: something else has filled the disk since.
        ErrorKind::StorageFull => Problem::DiskFull {
            needed,
            free: check(folder, 0).unwrap_or_default(),
            drive: drive(folder),
        },
        ErrorKind::PermissionDenied => Problem::AccessDenied {
            folder: folder.to_owned(),
        },
        _ if error.raw_os_error() == Some(SHARING_VIOLATION) => Problem::InUse { program: None },
        _ => other(error),
    }
}

/// `C:` for a folder on it.
fn drive(folder: &Path) -> String {
    match folder.components().next() {
        Some(Component::Prefix(prefix)) => prefix.as_os_str().to_string_lossy().into_owned(),
        _ => String::new(),
    }
}

fn other(error: &io::Error) -> Problem {
    Problem::Other {
        code: match error.raw_os_error() {
            Some(code) => format!("0x{code:08X}"),
            None => error.kind().to_string(),
        },
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}
