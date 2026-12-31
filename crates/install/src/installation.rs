use crate::manifest::{RELEASE, Release};
use crate::{PROGRAM, State, Trial, version_of};
use semver::Version;
use serde::de::IgnoredAny;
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

/// Whose a folder in `versions` is.
#[derive(Debug)]
pub enum Owner {
    /// Has the release that its name tells.
    Ours,
    /// Empty but for the beginning of a release: interrupted at its first or last step. May be
    /// removed, but says nothing about what is around it.
    Nobody,
    Others,
    /// The release cannot be read, or is damaged ([`ErrorKind::InvalidData`]).
    Unknown(io::Error),
}

impl Owner {
    /// Whether [`Installation::remove`] accepts it.
    pub fn is_removable(&self) -> bool {
        matches!(self, Self::Ours | Self::Nobody)
    }
}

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

    fn is_in_use(&self, name: &str) -> bool {
        let files = fs::read_dir(self.version(name)).into_iter().flatten();
        files.flatten().any(|file| in_use(&file.path()))
    }

    /// The folders of versions, complete or damaged.
    fn names(&self) -> io::Result<Vec<String>> {
        let names = fs::read_dir(self.versions())?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| is_name(name));
        Ok(names.collect())
    }

    /// Goes by the release, because names prove nothing: other programs and users keep versions
    /// in such folders too.
    pub(crate) fn owner(&self, name: &str) -> Owner {
        let folder = self.version(name);
        // Never a link: whoever has made it, what it leads to is not ours.
        if !fs::symlink_metadata(&folder).is_ok_and(|found| found.is_dir()) {
            return Owner::Others;
        }
        let has_only = |own: Option<&str>| {
            fs::read_dir(&folder).is_ok_and(|mut files| {
                files.all(|file| {
                    file.is_ok_and(|file| own.is_some_and(|own| file.file_name() == own))
                })
            })
        };
        let release = match patiently(BRIEFLY, || fs::read(folder.join(RELEASE))) {
            Ok(release) => release,
            Err(error) if error.kind() != ErrorKind::NotFound => return Owner::Unknown(error),
            Err(_) if has_only(None) => return Owner::Nobody,
            Err(_) => return Owner::Others,
        };
        let version = version_of(name.strip_prefix('~').unwrap_or(name));
        match Release::unverified(&release) {
            Ok(manifest) if version.as_ref() == Some(&manifest.version) => Owner::Ours,
            // Complete, but of something else.
            _ if serde_json::from_slice::<IgnoredAny>(&release).is_ok() => Owner::Others,
            // It is written before any other file.
            _ if has_only(Some(RELEASE)) => Owner::Nobody,
            _ => Owner::Unknown(ErrorKind::InvalidData.into()),
        }
    }

    /// Whether the application was installed here, or an installation began. It may be damaged.
    /// An error when something keeps this from being read.
    pub fn exists(&self) -> io::Result<bool> {
        let mut result = Ok(false);
        for (_, owner) in self.folders() {
            match owner {
                Owner::Ours => return Ok(true),
                // Does not get better by trying again.
                Owner::Unknown(error) if error.kind() != ErrorKind::InvalidData => {
                    result = Err(error);
                }
                _ => {}
            }
        }
        result
    }

    /// What has the name of a version, complete or not.
    pub fn folders(&self) -> Vec<(String, Owner)> {
        fs::read_dir(self.versions())
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| is_name(name.strip_prefix('~').unwrap_or(name)))
            .map(|name| {
                let owner = self.owner(&name);
                (name, owner)
            })
            .collect()
    }

    /// Removes the folder of a version, but never one of others. When that stops halfway, nothing
    /// takes the rest for a complete version any more, and it can still be removed later.
    pub fn remove(&self, name: &str) -> io::Result<()> {
        if !self.owner(name).is_removable() {
            return Err(ErrorKind::InvalidInput.into());
        }
        let folder = self.version(name);
        let gone = |result: io::Result<()>| match result {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
        gone(fs::remove_file(folder.join(PROGRAM)))?;
        for entry in fs::read_dir(&folder)? {
            let (path, kind) = entry.and_then(|entry| Ok((entry.path(), entry.file_type()?)))?;
            gone(match kind {
                // Tells whose the folder is, so it goes last.
                _ if path.ends_with(RELEASE) => Ok(()),
                kind if kind.is_dir() => fs::remove_dir_all(path),
                // Windows removes links to folders in another way than links to files.
                kind if kind.is_symlink() => {
                    fs::remove_dir(&path).or_else(|_| fs::remove_file(&path))
                }
                _ => fs::remove_file(path),
            })?;
        }
        gone(fs::remove_file(folder.join(RELEASE)))?;
        patiently(BRIEFLY, || fs::remove_dir(&folder))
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
        Ok(State::read(&text))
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

    /// Removes versions that nothing needs any more, and what an interrupted download left, but
    /// only what [`Installation::remove`] accepts.
    /// What is still in use stays until the next time, and so does everything while a version
    /// is being prepared, which may copy from any of them.
    pub fn tidy(&self) -> io::Result<()> {
        let Some(_preparing) = self.preparing()? else {
            return Ok(());
        };
        let _lock = self.lock("state.lock")?;
        let state = self.state()?;
        for (name, owner) in self.folders() {
            // As a whole or not at all: other programs may still run from it, such as the one
            // that serves an assistant.
            if owner.is_removable() && !state.uses(&name) && !self.is_in_use(&name) {
                let _ = self.remove(&name);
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
