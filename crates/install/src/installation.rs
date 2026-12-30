use crate::{PROGRAM, State};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

/// A folder with the launcher, the state and every installed version:
///
/// ```text
/// goodfiles.exe            the launcher, whose path never changes
/// state.json               which version runs
/// versions/<name>/         one version, complete as soon as it has this name
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    root: PathBuf,
}

const STATE: &str = "state.json";
const VERSIONS: &str = "versions";

impl Installation {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The installation that the running program belongs to: as one of its versions or as a
    /// program beside them. `None` in development builds.
    pub fn current() -> Option<Self> {
        Self::of(&std::env::current_exe().ok()?)
    }

    pub(crate) fn of(program: &Path) -> Option<Self> {
        let folder = program.parent()?;
        let beside = Some(folder);
        let inside = folder
            .parent()
            .filter(|versions| versions.file_name().is_some_and(|name| name == VERSIONS))
            .and_then(Path::parent);
        [inside, beside]
            .into_iter()
            .flatten()
            .find(|root| root.join(STATE).is_file())
            .map(Self::at)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// What everything outside of the installation starts: shortcuts, Windows, other programs.
    pub fn launcher(&self) -> PathBuf {
        self.root.join(PROGRAM)
    }

    pub fn versions(&self) -> PathBuf {
        self.root.join(VERSIONS)
    }

    pub fn version(&self, name: &str) -> PathBuf {
        self.versions().join(name)
    }

    pub fn program(&self, name: &str) -> PathBuf {
        self.version(name).join(PROGRAM)
    }

    /// Whether the folder can be started. Versions get their name only when they are complete.
    pub fn has(&self, name: &str) -> bool {
        is_name(name) && self.program(name).is_file()
    }

    /// Whether the version runs, for any user session.
    pub fn runs(&self, name: &str) -> bool {
        is_name(name) && in_use(&self.program(name))
    }

    pub fn state(&self) -> io::Result<State> {
        match fs::read(self.root.join(STATE)) {
            Ok(text) => match serde_json::from_slice::<State>(&text) {
                Ok(state) if is_name(&state.current) => Ok(state),
                // Never written like this; something else damaged it. The versions are intact.
                _ => self.newest(),
            },
            Err(error) if error.kind() == ErrorKind::NotFound => self.newest(),
            Err(error) => Err(error),
        }
    }

    /// Keeps other processes from changing the state until the lock is dropped.
    pub fn lock(&self) -> io::Result<Lock<'_>> {
        let file = File::create(self.root.join("state.lock"))?;
        file.lock()?;
        Ok(Lock {
            installation: self,
            _file: file,
        })
    }

    /// Reads, changes and stores the state in one step.
    pub fn change<R>(&self, edit: impl FnOnce(&mut State) -> R) -> io::Result<R> {
        let lock = self.lock()?;
        let before = self.state()?;
        let mut state = before.clone();
        let result = edit(&mut state);
        if state != before {
            lock.store(&state)?;
        }
        Ok(result)
    }

    /// The best choice when nothing says which version runs.
    pub fn newest(&self) -> io::Result<State> {
        let mut names: Vec<_> = fs::read_dir(self.versions())?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| self.has(name))
            .filter_map(|name| Some((semver::Version::parse(&name).ok()?, name)))
            .collect();
        names.sort();
        match names.pop() {
            Some((_, name)) => Ok(State::new(name)),
            None => Err(ErrorKind::NotFound.into()),
        }
    }

    /// Removes versions that nothing needs any more, and what an interrupted download left.
    /// What is still in use stays until the next time.
    pub fn tidy(&self) -> io::Result<()> {
        let _lock = self.lock()?;
        let state = self.state()?;
        for entry in fs::read_dir(self.versions())?.flatten() {
            let name = entry.file_name();
            if name.to_str().is_some_and(|name| state.uses(name)) {
                continue;
            }
            let _ = remove_version(&entry.path());
        }
        Ok(())
    }
}

/// See [`Installation::lock`].
pub struct Lock<'a> {
    installation: &'a Installation,
    /// Closing it gives the lock back, also when the process ends.
    _file: File,
}

impl Lock<'_> {
    /// The file is complete at any time, also when the computer loses power.
    pub fn store(&self, state: &State) -> io::Result<()> {
        let root = &self.installation.root;
        let temporary = root.join("state.new");
        let mut file = File::create(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(state)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temporary, root.join(STATE))
    }
}

/// Removes the folder as a whole or not at all: other programs may still run from it, such as
/// the one that serves an assistant.
fn remove_version(folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|kind| kind == "exe") && in_use(&path) {
            return Err(ErrorKind::ResourceBusy.into());
        }
    }
    // Without it, nothing takes the folder for a version when removing stops halfway.
    match fs::remove_file(folder.join(PROGRAM)) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    fs::remove_dir_all(folder)
}

/// The system refuses to open a program for writing while it runs. Nothing is written.
fn in_use(program: &Path) -> bool {
    OpenOptions::new()
        .write(true)
        .open(program)
        .is_err_and(|error| {
            matches!(
                error.kind(),
                ErrorKind::ExecutableFileBusy | ErrorKind::ResourceBusy
            ) || (cfg!(windows) && error.raw_os_error() == Some(SHARING_VIOLATION))
        })
}

const SHARING_VIOLATION: i32 = 32;

/// Only what a version number consists of, so that a damaged state never leads out of the
/// installation.
fn is_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c))
}

/// Tells the launcher that this version works. Call it as soon as the application can be used;
/// after an update, the launcher takes the version back when it ends or two minutes pass
/// without this. Does nothing in development builds and when there was no update.
pub fn confirm_start() -> io::Result<()> {
    match Installation::current() {
        Some(installation) => installation.confirm(&std::env::current_exe()?),
        None => Ok(()),
    }
}

/// Whether the launcher still waits for [`confirm_start`]. When the start fails now, the version
/// before it starts instead; end with a failure and leave out the message to the user.
pub fn is_first_start() -> bool {
    Installation::current()
        .and_then(|installation| installation.state().ok())
        .is_some_and(|state| state.trial.is_some())
}

impl Installation {
    pub(crate) fn confirm(&self, program: &Path) -> io::Result<()> {
        // Reading takes no lock: nearly every start ends here.
        if self.state()?.trial.is_none() {
            return Ok(());
        }
        let own = program
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str());
        self.change(|state| {
            // Taken back in the meantime: another version is current now.
            if own == Some(state.current.as_str()) {
                state.confirm();
            }
        })
    }
}
