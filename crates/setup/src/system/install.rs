use super::location::OWN_FILES;
use super::path::same_name;
use super::turn::Turn;
use super::win::patiently;
use super::{Place, Registration, ShortcutError, Shortcuts, UNINSTALLER, is_usable};
use gf_install::{Bundle, Installation, LAUNCHER, PackageError, Progress, Release, version_of};
use semver::Version;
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
    /// The folder has files of others, or Windows or the user needs it. Nothing was changed.
    Taken,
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

/// The version that starts next. `None` when none is installed, or its installation was
/// interrupted. An error says nothing about that.
pub fn installed_version(installation: &Installation) -> io::Result<Option<Version>> {
    if !installation.exists()? || installation.stored()?.is_none() {
        return Ok(None);
    }
    installation.installed_version()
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
        // Everything below relies on what was there before, so it has to stay like that.
        let Some(_turn) = Turn::wait(|| progress(Progress::default()).is_continue())? else {
            return Err(PackageError::Cancelled.into());
        };
        if !is_usable(self.installation.root(), self.registration) {
            return Err(InstallError::Taken);
        }
        let installed = installed_version(self.installation)?;
        if let Some(newer) = &installed
            && *newer > self.release.manifest().version
        {
            return Err(InstallError::Newer(newer.clone()));
        }
        let before = Before::new(self);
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

        // Without the folder itself.
        let made = before.missing.iter();
        let made = made.filter(|made| installation.root().starts_with(made));
        let made = made.count().saturating_sub(1);
        let claim = || registration.claim(installation, made);
        if installed.is_none() && registration.folder().is_none() {
            claim()?;
        }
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
            if !registration.belongs_to(installation) {
                claim()?;
            }
            register()?;
            match shortcuts.create(Place::StartMenu, installation) {
                // The user already has something else called GoodFiles there.
                Ok(()) | Err(ShortcutError::Taken) => {}
                Err(ShortcutError::Failed(error)) => return Err(error.into()),
            }
            if self.desktop_shortcut {
                // Not worth giving up for. The desktop may be on a drive that is not there.
                let _ = shortcuts.create(Place::Desktop, installation);
            }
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
        if installed.is_some() {
            let _ = register();
        }
        if installed == Some(version) {
            let _ = shortcuts.create(Place::StartMenu, installation);
        }
        let _ = installation.tidy();
        Ok(())
    }

    /// Removes only what was not there before. The application may have prepared another version
    /// in the meantime, which stays.
    fn undo(&self, before: &Before, is_first: bool) {
        let root = self.installation.root();
        let version = &self.release.manifest().version;
        for (name, _) in self.installation.folders() {
            let is_new = !before.versions.contains(&name);
            if is_new && version_of(name.trim_start_matches('~')).as_ref() == Some(version) {
                let _ = patiently(PATIENCE, || self.installation.remove(&name));
            }
        }
        if !is_first {
            return;
        }
        for place in [Place::StartMenu, Place::Desktop] {
            if !before.shortcuts.contains(&place) {
                self.shortcuts.take_back(place, self.installation);
            }
        }
        // Compares folders, which works only while they are there.
        if !before.is_registered && self.registration.belongs_to(self.installation) {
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
    files: Vec<OsString>,
    versions: Vec<String>,
    /// Folders that it has to create, the innermost first.
    missing: Vec<PathBuf>,
    /// An interrupted installation, or one that has lost its state, may have these.
    is_registered: bool,
    shortcuts: Vec<Place>,
}

impl Before {
    fn new(install: &Install) -> Self {
        let installation = install.installation;
        let files = fs::read_dir(installation.root()).into_iter().flatten();
        let versions = installation.folders().into_iter();
        let missing = installation.versions();
        let missing = missing.ancestors().take_while(|folder| !folder.exists());
        let mut shortcuts = vec![Place::StartMenu, Place::Desktop];
        shortcuts.retain(|place| install.shortcuts.exists(*place, installation));
        Self {
            files: files.flatten().map(|entry| entry.file_name()).collect(),
            versions: versions.map(|(name, _)| name).collect(),
            missing: missing.map(Path::to_owned).collect(),
            is_registered: install.registration.belongs_to(installation),
            shortcuts,
        }
    }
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
