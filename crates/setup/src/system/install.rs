use super::location::OWN_FILES;
use super::path::{is_real_folder, same_name};
use super::uninstall::is_version;
use super::win::patiently;
use super::{Place, Registration, ShortcutError, Shortcuts, UNINSTALLER};
use gf_install::{Bundle, Installation, LAUNCHER, PackageError, Progress, Release, State};
use semver::Version;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(5);

/// What to install and where. [`super::check`] and [`super::close_application`] come first.
#[derive(Debug)]
pub struct Install<'a> {
    pub installation: &'a Installation,
    pub registration: &'a Registration,
    pub shortcuts: &'a Shortcuts,
    pub release: &'a Release,
    /// Has the package, and the program that becomes the uninstaller.
    pub bundle: &'a mut Bundle,
    /// Only for a first installation; afterwards it is up to the user what is there.
    pub desktop_shortcut: bool,
}

#[derive(Debug)]
pub enum InstallError {
    /// This version is installed, and newer than the release.
    Newer(Version),
    /// Never [`PackageError::Older`], which is the same.
    Package(PackageError),
    Failed(io::Error),
}

impl From<PackageError> for InstallError {
    fn from(error: PackageError) -> Self {
        match error {
            PackageError::Older(installed) => Self::Newer(installed),
            error => Self::Package(error),
        }
    }
}

impl From<io::Error> for InstallError {
    fn from(error: io::Error) -> Self {
        Self::Failed(error)
    }
}

/// The version that starts next. `None` when none is installed.
pub fn installed_version(installation: &Installation) -> Option<Version> {
    if !super::is_installation(installation.root()) {
        return None;
    }
    installation.installed_version().ok()?
}

/// Bytes that a release takes on the disk.
pub fn installed_size(release: &Release, bundle: &Bundle) -> u64 {
    let files = &release.manifest().files;
    let launcher = files.iter().filter(|file| file.path == LAUNCHER);
    files
        .iter()
        .chain(launcher)
        .map(|file| file.size)
        .sum::<u64>()
        + bundle.program_size()
}

impl Install<'_> {
    /// Installs, updates or repairs. After an error or when `progress` stops it, a first
    /// installation leaves nothing behind, and an existing one works as before.
    ///
    /// An update only becomes current with the next start, when the launcher watches it and
    /// can take it back.
    pub fn run(
        &mut self,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<(), InstallError> {
        let installed = installed_version(self.installation);
        if let Some(newer) = &installed
            && *newer > self.release.manifest().version
        {
            return Err(InstallError::Newer(newer.clone()));
        }
        let before = Before::new(self.installation);
        let result = self.place(installed.as_ref(), &before, progress);
        if result.is_err() {
            self.undo(&before, installed.is_none());
        }
        result
    }

    fn place(
        &mut self,
        installed: Option<&Version>,
        before: &Before,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<(), InstallError> {
        let Self {
            installation,
            registration,
            shortcuts,
            release,
            ..
        } = *self;
        let version = &release.manifest().version;
        let size = installed_size(release, self.bundle);

        let name = installation.prepare(release, self.bundle, progress)?;
        // The launcher and the uninstaller work with every version, so they can come first:
        // the state decides at the very end what starts.
        let launcher = fs::read(installation.version(&name).join(LAUNCHER))?;
        replace(&installation.launcher(), &launcher)?;
        let uninstaller = self.bundle.program()?;
        replace(&installation.root().join(UNINSTALLER), &uninstaller)?;
        if progress(Progress::default()).is_break() {
            return Err(PackageError::Cancelled.into());
        }

        let register = || registration.write(installation, &version.to_string(), size);
        if installed.is_none() {
            register()?;
            let root = installation.root();
            let made = before.missing.iter().filter(|made| root.starts_with(made));
            registration.set_made_folders(made.count().saturating_sub(1))?;
            match shortcuts.create(Place::StartMenu, installation) {
                // The user already has something else called GoodFiles there.
                Ok(()) | Err(ShortcutError::Taken) => {}
                Err(ShortcutError::Failed(error)) => return Err(error.into()),
            }
            if self.desktop_shortcut {
                // Not worth giving up for. The desktop may be on a drive that is not there.
                let _ = shortcuts.create(Place::Desktop, installation);
            }
            installation.set(&State::new(name))?;
            return Ok(());
        }

        installation.change(|state| {
            if state.current == name || !installation.has(&state.current) {
                state.next = None;
                state.current = name;
            } else {
                state.next = Some(name);
            }
            // The user wants it, whatever happened to it before.
            state.failed = None;
        })?;
        // The new version is installed; what is left can be done again by a repair.
        let _ = register();
        if installed == Some(version) {
            let _ = shortcuts.create(Place::StartMenu, installation);
        }
        let _ = installation.tidy();
        Ok(())
    }

    /// Removes only what was not there before.
    fn undo(&self, before: &Before, is_first: bool) {
        let root = self.installation.root();
        for name in names(&self.installation.versions()).difference(&before.versions) {
            let folder = self.installation.versions().join(name);
            if name.to_str().is_some_and(is_version) && is_real_folder(&folder) {
                let _ = patiently(PATIENCE, || fs::remove_dir_all(&folder));
            }
        }
        if !is_first {
            return;
        }
        // Compare folders, which works only while they are there.
        self.shortcuts.remove(self.installation);
        if self.registration.belongs_to(self.installation) {
            let _ = self.registration.remove();
        }
        for name in OWN_FILES {
            if !before
                .files
                .iter()
                .any(|file| same_name(file, name.as_ref()))
            {
                let _ = patiently(PATIENCE, || fs::remove_file(root.join(name)));
            }
        }
        for folder in &before.missing {
            // Fails when something else has come into it, which stays.
            let _ = patiently(Duration::from_secs(1), || fs::remove_dir(folder));
        }
    }
}

/// What was there before an installation.
struct Before {
    files: HashSet<OsString>,
    versions: HashSet<OsString>,
    /// Folders that it has to create, the innermost first.
    missing: Vec<PathBuf>,
}

impl Before {
    fn new(installation: &Installation) -> Self {
        let versions = installation.versions();
        Self {
            files: names(installation.root()),
            missing: versions
                .ancestors()
                .take_while(|folder| !folder.exists())
                .map(Path::to_owned)
                .collect(),
            versions: names(&versions),
        }
    }
}

fn names(folder: &Path) -> HashSet<OsString> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.file_name()).collect()
}

/// Puts a program in the place of another one, which may be running: Windows then keeps its
/// file, but allows to give it another name.
fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    if path.is_dir() {
        // Not from an installation, so it stays.
        return Err(io::ErrorKind::IsADirectory.into());
    }
    if fs::read(path).is_ok_and(|now| now == content) {
        return Ok(());
    }
    let (new, old) = (path.with_extension("new"), path.with_extension("old"));
    let mut file = File::create(&new)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    let _ = fs::remove_file(&old);
    let replaced = fs::rename(&new, path).or_else(|_| {
        patiently(PATIENCE, || fs::rename(path, &old))?;
        patiently(PATIENCE, || fs::rename(&new, path)).inspect_err(|_| {
            let _ = fs::rename(&old, path);
        })
    });
    if replaced.is_err() {
        let _ = fs::remove_file(&new);
    }
    // While it still runs, this fails; the next update or the uninstaller removes it.
    let _ = fs::remove_file(&old);
    replaced
}
