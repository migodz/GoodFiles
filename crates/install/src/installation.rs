use crate::{PROGRAM, State, Trial, version_of};
use semver::Version;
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
/// versions/~<name>/        one that is being prepared
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    root: PathBuf,
}

const STATE: &str = "state.json";
const VERSIONS: &str = "versions";
/// In the folder of a version that has worked after an update. Tells it from one that was only
/// prepared when the state is lost.
pub(crate) const CONFIRMED: &str = "confirmed";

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

    /// Whether the application runs in this version, for any user session.
    pub fn runs(&self, name: &str) -> bool {
        is_name(name) && in_use(&self.program(name))
    }

    /// The version in which the application runs, which does not have to be the current one.
    pub fn running(&self, except: &[String]) -> Option<String> {
        let state = self.state().unwrap_or_default();
        let runs = |name: &str| !except.iter().any(|other| other == name) && self.runs(name);
        if state.trial.is_none() && runs(&state.current) {
            return Some(state.current);
        }
        // A virus scanner looks like it for a moment, above all at a version that is still new.
        self.names().ok()?.into_iter().find(|name| {
            state.next.as_ref() != Some(name) && runs(name) && {
                std::thread::sleep(Duration::from_millis(500));
                runs(name)
            }
        })
    }

    /// The folders of versions, complete or damaged.
    fn names(&self) -> io::Result<Vec<String>> {
        let names = fs::read_dir(self.versions())?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| is_name(name));
        Ok(names.collect())
    }

    /// Without a usable file, this is what [`Installation::other`] finds.
    pub fn state(&self) -> io::Result<State> {
        match self.stored()? {
            Some(state) => Ok(state),
            None => self.other(&[]),
        }
    }

    /// The version that starts next, or runs already. A release may not be older, and an update
    /// has to be newer. `None` when nothing is installed.
    pub fn installed_version(&self) -> io::Result<Option<Version>> {
        let state = match self.state() {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            state => state?,
        };
        let next = state.next.filter(|next| self.has(next));
        let names = [Some(state.current), next];
        Ok(names
            .iter()
            .flatten()
            .filter_map(|name| version_of(name))
            .max())
    }

    /// `None` when the file is missing or damaged.
    pub fn stored(&self) -> io::Result<Option<State>> {
        let text = patiently(BRIEFLY, || match fs::read(self.root.join(STATE)) {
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
            None => self.other(&[])?,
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
        patiently(BRIEFLY, || fs::rename(&temporary, self.root.join(STATE)))
    }

    /// Waits for the other processes that hold it. Dropping the file gives the lock back, and so
    /// does the end of the process.
    fn lock(&self, name: &str) -> io::Result<File> {
        let file = patiently(BRIEFLY, || File::create(self.root.join(name)))?;
        file.lock()?;
        Ok(file)
    }

    /// Held by the launcher that installs an update, until the new version has answered.
    /// `None` while another launcher has it.
    pub fn turn(&self) -> io::Result<Option<File>> {
        let file = patiently(BRIEFLY, || File::create(self.root.join("start.lock")))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// What to start when the state is of no use: the newest version that has worked before.
    /// Without one the newest of all, on trial if there is one more to come back to.
    pub fn other(&self, except: &[&str]) -> io::Result<State> {
        let mut names: Vec<_> = self
            .names()?
            .into_iter()
            .filter(|name| self.has(name) && !except.contains(&name.as_str()))
            .filter_map(|name| Some((Version::parse(&name).ok()?, name)))
            .collect();
        names.sort();
        let confirmed = |(_, name): &&(_, String)| self.version(name).join(CONFIRMED).exists();
        if let Some((_, name)) = names.iter().rfind(confirmed) {
            return Ok(State::new(name.clone()));
        }
        let (_, current) = names.pop().ok_or(ErrorKind::NotFound)?;
        Ok(State {
            trial: names.pop().map(|(_, previous)| Trial {
                previous,
                starts: 0,
            }),
            ..State::new(current)
        })
    }

    /// Removes versions that nothing needs any more, and what an interrupted download left.
    /// What is still in use stays until the next time, and so does everything while a version
    /// is being prepared, which may copy from any of them.
    pub fn tidy(&self) -> io::Result<()> {
        let Some(_preparing) = self.preparing()? else {
            return Ok(());
        };
        let _lock = self.lock("state.lock")?;
        let state = self.state()?;
        for entry in fs::read_dir(self.versions())?.flatten() {
            let name = entry.file_name();
            // Anything else in there is not ours.
            let unused = name
                .to_str()
                .is_some_and(|name| is_name(name.trim_start_matches('~')) && !state.uses(name));
            if unused {
                let _ = remove_version(&entry.path());
            }
        }
        Ok(())
    }
}

/// For what the start of the application waits for.
const BRIEFLY: Duration = Duration::from_secs(1);

/// Virus scanners and backups open files for a moment and keep others from replacing them, or
/// the folder around them. Tries again until then, or until the time is over.
pub(crate) fn patiently<R>(limit: Duration, attempt: impl Fn() -> io::Result<R>) -> io::Result<R> {
    let since = Instant::now();
    loop {
        match attempt() {
            Err(error) if is_brief(&error) && since.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

/// Whether the reason is likely to pass by itself.
fn is_brief(error: &io::Error) -> bool {
    error.kind() == ErrorKind::PermissionDenied
        || (cfg!(windows)
            && (error.raw_os_error() == Some(SHARING_VIOLATION)
                // A file that was removed stays in its folder until the others close it.
                || error.kind() == ErrorKind::DirectoryNotEmpty))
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

/// A version number has no characters that lead out of the installation, so a damaged state
/// never does.
pub(crate) fn is_name(name: &str) -> bool {
    name.len() <= 64 && semver::Version::parse(name).is_ok()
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
    std::env::current_exe().is_ok_and(|program| {
        Installation::of(&program).is_some_and(|installation| installation.is_on_trial(&program))
    })
}

/// The name of the version that a program belongs to.
fn name_of(program: &Path) -> Option<&str> {
    program.parent()?.file_name()?.to_str()
}

impl Installation {
    pub(crate) fn confirm(&self, program: &Path) -> io::Result<bool> {
        let own = name_of(program);
        // Reading takes no lock: nearly every start ends here.
        let state = self.state()?;
        if own != Some(state.current.as_str()) || state.trial.is_none() {
            return Ok(own == Some(state.current.as_str()));
        }
        let is_current = self.change(|state| {
            let is_current = own == Some(state.current.as_str());
            if is_current {
                state.confirm();
            }
            is_current
        })?;
        if is_current {
            // Only after the state, so that no version has it that was taken back. Without it,
            // a lost state leads to another trial.
            let _ = File::create(self.version(&state.current).join(CONFIRMED));
        }
        Ok(is_current)
    }

    pub(crate) fn is_on_trial(&self, program: &Path) -> bool {
        self.state().is_ok_and(|state| {
            state.trial.is_some() && name_of(program) == Some(state.current.as_str())
        })
    }
}
