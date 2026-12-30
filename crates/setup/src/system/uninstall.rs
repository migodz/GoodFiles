use super::location::{OWN_FILES, may_remove_from};
use super::path::is_real_folder;
use super::running::wait_until_gone;
use super::win::patiently;
use super::{
    DataError, Entries, Original, Program, REMOVE_INTEGRATION, Registration, Shortcuts,
    UNINSTALLER, UserData, end_helpers,
};
use gf_install::Installation;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(5);

/// What to remove. [`super::close_application`] comes first.
#[derive(Debug)]
pub struct Uninstall<'a> {
    pub installation: &'a Installation,
    pub registration: &'a Registration,
    pub shortcuts: &'a Shortcuts,
    pub entries: &'a Entries,
    /// Settings and saved passwords as well, if the user wants that.
    pub data: Option<&'a UserData>,
    /// `None` when this program does not lie in the installation and was not started from it.
    pub original: Option<&'a Original>,
    /// For the application to take back what it has registered with Windows.
    pub integration_time: Duration,
}

#[derive(Debug)]
pub enum UninstallError {
    /// The folder is not one of this application, or one that Windows or the user needs.
    /// Nothing was changed.
    Refused(PathBuf),
    /// Nothing was changed.
    Running(Vec<Program>),
    /// The uninstaller is still there, so the user can try again.
    Failed(io::Error),
}

/// What the application did with [`REMOVE_INTEGRATION`].
#[derive(Debug)]
pub enum Integration {
    Removed,
    /// The application is gone, so there was nothing to start. The same goes for its entries.
    Missing,
    /// It could not start, took too long or failed. [`Entries`] has removed what it left.
    Failed(io::Error),
}

#[derive(Debug)]
pub struct Removal {
    pub integration: Integration,
    /// Parts of the installation and shortcuts that are in use or protected. While parts of the
    /// installation remain, the uninstaller and its entry in Windows stay as well, so that the
    /// user can try again.
    pub left: Vec<(PathBuf, io::Error)>,
    /// Whether the application is no longer installed.
    pub is_complete: bool,
    pub data: Option<Result<(), DataError>>,
}

impl Uninstall<'_> {
    /// Removes the application and what it has changed in Windows. Files that others have put
    /// into its folder stay, and so does the folder then.
    pub fn run(&self) -> Result<Removal, UninstallError> {
        let root = self.installation.root();
        may_remove_from(root).map_err(|_| UninstallError::Refused(root.to_owned()))?;
        let running = wait_until_gone(self.installation, PATIENCE, Program::is_application)
            .map_err(UninstallError::Failed)?;
        if !running.is_empty() {
            return Err(UninstallError::Running(running));
        }

        // Compares folders, which works only while they are there.
        let is_registered = self.registration.belongs_to(self.installation);
        let integration = self.remove_integration();
        // Whatever it could not take back. What remains then leads nowhere, which is no reason
        // to keep the application.
        let _ = self.entries.remove(self.installation);
        let jump_list = is_registered.then(|| self.entries.remove_jump_list());
        // Those that cannot be ended show as files that are in use.
        let _ = end_helpers(self.installation, Duration::from_secs(2));
        let mut left = self.shortcuts.remove(self.installation);
        let shortcuts = left.len();
        left.extend(remove_files(self.installation));
        let data = self.data.map(UserData::remove);

        if let Some(jump_list) = jump_list {
            let _ = jump_list.forget();
        }

        let mut is_complete = left.len() == shortcuts;
        if is_complete {
            let mut made_folders = 0;
            if is_registered {
                made_folders = self.registration.made_folders();
                self.registration.remove().map_err(UninstallError::Failed)?;
            }
            // Last, because it may let `uninstall.exe` end, and others wait for that.
            if let Err(error) = self.remove_uninstaller() {
                left.push((root.join(UNINSTALLER), error));
                is_complete = false;
            }
            // Fails when the user has put something there, which is the intention.
            let _ = patiently(Duration::from_secs(1), || fs::remove_dir(root));
            let around = root.ancestors().skip(1).take(made_folders);
            around.map(fs::remove_dir).take_while(Result::is_ok).count();
        }
        Ok(Removal {
            integration,
            left,
            is_complete,
            data,
        })
    }

    fn remove_integration(&self) -> Integration {
        let program = self
            .installation
            .state()
            .map(|state| self.installation.program(&state.current));
        let Some(program) = program.ok().filter(|program| program.is_file()) else {
            return Integration::Missing;
        };
        match run(&program, self.integration_time) {
            Ok(()) => Integration::Removed,
            Err(error) => Integration::Failed(error),
        }
    }

    fn remove_uninstaller(&self) -> io::Result<()> {
        let file = self.installation.root().join(UNINSTALLER);
        if !is_file(&file) {
            return Ok(());
        }
        match self.original {
            Some(original) => original.remove(),
            None => patiently(PATIENCE, || fs::remove_file(&file)),
        }
    }
}

fn run(program: &Path, patience: Duration) -> io::Result<()> {
    let mut child = Command::new(program)
        .arg(REMOVE_INTEGRATION)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let since = Instant::now();
    loop {
        match child.try_wait()? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(io::Error::other(status.to_string())),
            None if since.elapsed() >= patience => {
                child.kill()?;
                child.wait()?;
                return Err(ErrorKind::TimedOut.into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Everything that belongs to the installation except the uninstaller. Goes by fixed names, and
/// only the folders of versions are removed with all that they contain.
fn remove_files(installation: &Installation) -> Vec<(PathBuf, io::Error)> {
    let mut left = Vec::new();
    let mut remove = |path: PathBuf, how: fn(&Path) -> io::Result<()>| match patiently(
        PATIENCE,
        || how(&path),
    ) {
        Err(error) if error.kind() != ErrorKind::NotFound => left.push((path, error)),
        _ => {}
    };
    let versions = installation.versions();
    // A link would lead to folders that somebody else has made.
    if is_real_folder(&versions) {
        for entry in fs::read_dir(&versions).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_name().to_str().is_some_and(is_version) && is_real_folder(&path) {
                // Removes links in it, not what they lead to.
                remove(path, |path| fs::remove_dir_all(path));
            }
        }
        // Windows refuses this while there is anything in it.
        let _ = fs::remove_dir(&versions);
    }
    for name in OWN_FILES.into_iter().filter(|name| *name != UNINSTALLER) {
        let path = installation.root().join(name);
        if is_file(&path) {
            remove(path, |path| fs::remove_file(path));
        }
    }
    left
}

/// Also those that are not complete, whose name begins with `~`.
pub(super) fn is_version(name: &str) -> bool {
    semver::Version::parse(name.strip_prefix('~').unwrap_or(name)).is_ok()
}

fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.is_file())
}
