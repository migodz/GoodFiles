use super::location::{OWN_FILES, Programs, foreign_files, may_remove_from};
use super::path::{is_file, is_real_folder};
use super::running::wait_until_gone;
use super::turn::Turn;
use super::win::patiently;
use super::{
    DataError, Entries, Original, Program, REMOVE_INTEGRATION, Registration, Shortcuts,
    UNINSTALLER, UserData, end_helpers,
};
use gf_install::{Installation, Owner};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(5);
/// For an installation that goes on at the moment.
const TURN: Duration = Duration::from_secs(60);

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
    /// For the application to take back what it has registered with Windows, and before that for
    /// its helper with the rights of an administrator to finish its work.
    pub integration_time: Duration,
}

#[derive(Debug)]
pub enum UninstallError {
    /// The folder is not one of this application, or one that Windows or the user needs.
    /// Nothing was changed.
    Refused(PathBuf),
    /// Nothing was changed.
    Running(Vec<Program>),
    /// A helper of the application is still changing files. Nothing was changed.
    Busy,
    /// Somebody installs the application at the same time. Nothing was changed.
    Installing,
    /// Nothing was changed.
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
    /// Parts of the installation and shortcuts that are in use or protected, and versions whose
    /// release cannot be read or is damaged ([`ErrorKind::InvalidData`]). While parts of the
    /// installation remain, the uninstaller and its entry in Windows stay as well, so that the
    /// user can try again.
    pub left: Vec<(PathBuf, io::Error)>,
    /// Folders where versions are, but that nothing shows to be of the application. They stay,
    /// and the user should know.
    pub kept: Vec<PathBuf>,
    /// Whether the application is no longer installed.
    pub is_complete: bool,
    /// `None` also when the application is still installed: its data goes last.
    pub data: Option<Result<(), DataError>>,
}

impl Uninstall<'_> {
    /// Removes the application and what it has changed in Windows. Files that others have put
    /// into its folder stay, and so does the folder then.
    pub fn run(&self) -> Result<Removal, UninstallError> {
        let root = self.installation.root();
        let since = Instant::now();
        let turn = Turn::wait(|| since.elapsed() < TURN).map_err(UninstallError::Failed)?;
        let Some(_turn) = turn else {
            return Err(UninstallError::Installing);
        };
        // Compares folders, which works only while they are there.
        let is_registered = self.registration.belongs_to(self.installation);
        if !may_remove_from(self.installation, is_registered) {
            return Err(UninstallError::Refused(root.to_owned()));
        }
        let wait = |patience, concerned: fn(&Program) -> bool| {
            wait_until_gone(self.installation, patience, concerned).map_err(UninstallError::Failed)
        };
        let running = wait(PATIENCE, Program::is_application)?;
        if !running.is_empty() {
            return Err(UninstallError::Running(running));
        }
        if !wait(self.integration_time, Program::is_elevated_helper)?.is_empty() {
            return Err(UninstallError::Busy);
        }

        // Both go by what is there now.
        let foreign = foreign_files(self.installation, self.registration);
        let foreign = foreign.map_err(UninstallError::Failed)?;
        let programs = Programs::of(self.installation);
        let integration = self.remove_integration();
        // Whatever it could not take back. What remains then leads nowhere, which is no reason
        // to keep the application.
        let _ = self.entries.remove(&programs);
        let jump_list = is_registered.then(|| self.entries.remove_jump_list());
        // Those that cannot be ended show as files that are in use.
        let _ = end_helpers(self.installation, Duration::from_secs(2));
        let mut left = self.shortcuts.remove(&programs);
        let shortcuts = left.len();
        let (files, kept) = remove_files(self.installation, &foreign);
        left.extend(files);
        if let Some(jump_list) = jump_list {
            let _ = jump_list.forget();
        }

        let mut data = None;
        let mut is_complete = left.len() == shortcuts;
        if is_complete {
            let made_folders = self.registration.made_folders();
            match self.finish(is_registered, !foreign.contains(&UNINSTALLER)) {
                Ok(removed) => data = removed,
                Err(error) => {
                    left.push((root.join(UNINSTALLER), error));
                    is_complete = false;
                }
            }
            let around = if is_registered { made_folders } else { 0 };
            for folder in root.ancestors().take(around + 1) {
                // Fails when the user has put something there, which is the intention. Removing
                // a link would do the same as removing what it leads to, but for all of it.
                if !is_real_folder(folder)
                    || patiently(Duration::from_secs(1), || fs::remove_dir(folder)).is_err()
                {
                    break;
                }
            }
        }
        Ok(Removal {
            integration,
            left,
            kept,
            is_complete,
            data,
        })
    }

    /// The last steps, when only the uninstaller is left. If they fail, Windows still lists the
    /// application, so that the user can try again.
    fn finish(
        &self,
        is_registered: bool,
        has_uninstaller: bool,
    ) -> io::Result<Option<Result<(), DataError>>> {
        // Before the uninstaller ends, because others wait for that and then look at the list.
        if is_registered {
            self.registration.hide()?;
        }
        let file = match has_uninstaller {
            true => self.take_out_uninstaller(),
            false => Ok(None),
        };
        let finished = file.and_then(|file| {
            let data = self.data.map(|data| self.remove_data(data, is_registered));
            if let (Some(original), Some(file)) = (self.original, file) {
                original.remove(&file, matches!(data, Some(Err(_))))?;
            }
            Ok(data)
        });
        if is_registered {
            // Without the uninstaller there is nothing to try again, and nothing shows.
            let _ = match finished {
                Ok(_) => self.registration.remove(),
                Err(_) => self.registration.show(),
            };
        }
        finished
    }

    fn remove_data(&self, data: &UserData, is_registered: bool) -> Result<(), DataError> {
        // All installations use the same.
        match self.registration.installation() {
            Some(other) if !is_registered => Err(DataError::Needed(other.root().to_owned())),
            _ => data.remove(),
        }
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

    /// See [`Original::take_out`].
    fn take_out_uninstaller(&self) -> io::Result<Option<File>> {
        let file = self.installation.root().join(UNINSTALLER);
        if !is_file(&file) {
            return Ok(None);
        }
        match self.original {
            Some(original) => original.take_out(),
            None => patiently(PATIENCE, || fs::remove_file(&file)).map(|()| None),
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

/// Everything that belongs to the installation except the uninstaller. Returns what could not be
/// removed, and the versions that belong to others.
fn remove_files(
    installation: &Installation,
    foreign: &[&str],
) -> (Vec<(PathBuf, io::Error)>, Vec<PathBuf>) {
    let (mut left, mut kept) = (Vec::new(), Vec::new());
    for name in OWN_FILES.into_iter().filter(|name| *name != UNINSTALLER) {
        let path = installation.root().join(name);
        if is_file(&path)
            && !foreign.contains(&name)
            && let Err(error) = patiently(PATIENCE, || fs::remove_file(&path))
        {
            left.push((path, error));
        }
    }
    // The versions show whose the folder is, so they stay until nothing else is left.
    if !left.is_empty() {
        return (left, kept);
    }
    let versions = installation.versions();
    // A link would lead to folders that somebody else has made.
    if !is_real_folder(&versions) {
        kept.extend(fs::symlink_metadata(&versions).is_ok().then_some(versions));
        return (left, kept);
    }
    for (name, owner) in installation.folders() {
        let path = installation.version(&name);
        match owner {
            Owner::Others => kept.push(path),
            Owner::Unknown(error) => left.push((path, error)),
            Owner::Ours | Owner::Nobody => {
                if let Err(error) = patiently(PATIENCE, || installation.remove(&name)) {
                    left.push((path, error));
                }
            }
        }
    }
    // Windows refuses this while there is anything in it.
    let _ = fs::remove_dir(&versions);
    (left, kept)
}
