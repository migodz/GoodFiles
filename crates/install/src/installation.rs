use crate::{PROGRAM, State, Trial};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
const PAUSE: Duration = Duration::from_millis(50);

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
        if folder.join(VERSIONS).is_dir() {
            return Some(Self::at(folder));
        }
        let versions = folder.parent()?;
        let is_version =
            versions.file_name()? == VERSIONS && is_name(folder.file_name()?.to_str()?);
        Some(Self::at(versions.parent().filter(|_| is_version)?))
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

    /// Without a usable file, this is what [`Installation::other`] finds.
    pub fn state(&self) -> io::Result<State> {
        match self.stored()? {
            Some(state) => Ok(state),
            None => self.other(&State::default()),
        }
    }

    /// `None` when the file is missing or damaged.
    pub fn stored(&self) -> io::Result<Option<State>> {
        let text = patiently(|| match fs::read(self.root.join(STATE)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            result => result,
        })?;
        let state = serde_json::from_slice::<State>(&text).ok();
        Ok(state.filter(|state| state.names().all(is_name)))
    }

    /// Reads, changes and stores the state while no other process does.
    pub fn change<R>(&self, edit: impl FnOnce(&mut State) -> R) -> io::Result<R> {
        let _lock = self.lock("state.lock")?;
        let stored = self.stored()?;
        let mut state = match &stored {
            Some(state) => state.clone(),
            None => self.other(&State::default())?,
        };
        let result = edit(&mut state);
        if stored.as_ref() != Some(&state) {
            self.store(&state)?;
        }
        Ok(result)
    }

    /// Replaces the state, whatever it was.
    pub fn set(&self, state: &State) -> io::Result<()> {
        let _lock = self.lock("state.lock")?;
        self.store(state)
    }

    /// The file is complete at any time, also when the computer loses power.
    fn store(&self, state: &State) -> io::Result<()> {
        let temporary = self.root.join("state.new");
        let mut file = File::create(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(state)?)?;
        file.sync_all()?;
        drop(file);
        patiently(|| fs::rename(&temporary, self.root.join(STATE)))
    }

    /// Waits for the other processes that hold it. Dropping the file gives the lock back, and so
    /// does the end of the process.
    fn lock(&self, name: &str) -> io::Result<File> {
        let file = File::create(self.root.join(name))?;
        file.lock()?;
        Ok(file)
    }

    /// Held by the launcher that installs an update, until the new version has answered.
    /// `None` when another launcher does so for longer than `patience`.
    pub fn turn(&self, patience: Duration) -> io::Result<Option<File>> {
        let file = File::create(self.root.join("start.lock"))?;
        let since = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Some(file)),
                Err(TryLockError::WouldBlock) if since.elapsed() < patience => {
                    std::thread::sleep(PAUSE);
                }
                Err(TryLockError::WouldBlock) => return Ok(None),
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
    }

    /// What to start when `state` is of no use: the newest other version, on trial if there is
    /// one more to come back to.
    pub fn other(&self, state: &State) -> io::Result<State> {
        let failed = state.failed.as_ref().map(|failed| failed.version.as_str());
        let mut names: Vec<_> = fs::read_dir(self.versions())?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| *name != state.current && Some(name.as_str()) != failed)
            .filter(|name| self.has(name))
            .filter_map(|name| Some((semver::Version::parse(&name).ok()?, name)))
            .collect();
        names.sort();
        let (_, current) = names.pop().ok_or(ErrorKind::NotFound)?;
        Ok(State {
            trial: names.pop().map(|(_, previous)| Trial {
                previous,
                starts: 0,
            }),
            failed: state.failed.clone(),
            ..State::new(current)
        })
    }

    /// Removes versions that nothing needs any more, and what an interrupted download left.
    /// What is still in use stays until the next time.
    pub fn tidy(&self) -> io::Result<()> {
        let _lock = self.lock("state.lock")?;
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

/// Virus scanners and backups open files for a moment and keep others from replacing them.
fn patiently<R>(attempt: impl Fn() -> io::Result<R>) -> io::Result<R> {
    let since = Instant::now();
    loop {
        match attempt() {
            Err(error) if is_brief(&error) && since.elapsed() < Duration::from_secs(1) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

/// Whether the reason is likely to pass by itself.
fn is_brief(error: &io::Error) -> bool {
    error.kind() == ErrorKind::PermissionDenied
        || (cfg!(windows) && error.raw_os_error() == Some(SHARING_VIOLATION))
}

/// Removes the folder as a whole or not at all: other programs may still run from it, such as
/// the one that serves an assistant.
fn remove_version(folder: &Path) -> io::Result<()> {
    // Never one of ours, and what it leads to is not either.
    if fs::symlink_metadata(folder)?.is_symlink() {
        return Ok(());
    }
    for entry in fs::read_dir(folder)? {
        if in_use(&entry?.path()) {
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

/// Tells the launcher that this version works. Call it as soon as the application can be used,
/// also when it starts without a window, and not on the thread of a window: after an update it
/// writes to the disk. Until then the launcher takes the version back when it fails or does not
/// answer for two minutes, so try again later after an error.
///
/// `false` when another version has become current. Stored data must not be converted to a new
/// format then, nor before the answer is `true`.
pub fn confirm_start() -> io::Result<bool> {
    match Installation::current() {
        Some(installation) => installation.confirm(&std::env::current_exe()?),
        None => Ok(true),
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
    pub(crate) fn confirm(&self, program: &Path) -> io::Result<bool> {
        let own = program
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str());
        // Reading takes no lock: nearly every start ends here.
        let state = self.state()?;
        if own != Some(state.current.as_str()) || state.trial.is_none() {
            return Ok(own == Some(state.current.as_str()));
        }
        self.change(|state| {
            let is_current = own == Some(state.current.as_str());
            if is_current {
                state.confirm();
            }
            is_current
        })
    }
}
