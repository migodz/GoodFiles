use super::path::same;
use super::registry::{Key, delete_key, delete_value, read_text};
use super::{NAME, SILENT, UNINSTALLER};
use gf_install::Installation;
use std::io;
use std::path::PathBuf;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::SystemInformation::GetLocalTime;

/// See [`Registration::claim`].
const MADE_FOLDERS: &str = "MadeFolders";

const LOCATION: &str = "InstallLocation";
/// See [`Registration::hide`].
const SHOWN: &str = "DisplayName";

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The entry in the list of installed programs, for the current user.
#[derive(Debug, Clone)]
pub struct Registration {
    key: String,
}

impl Default for Registration {
    fn default() -> Self {
        Self::under(r"Software\Microsoft\Windows\CurrentVersion\Uninstall")
    }
}

impl Registration {
    /// In another key of `HKEY_CURRENT_USER`, for tests.
    pub fn under(parent: &str) -> Self {
        Self {
            key: format!(r"{parent}\{NAME}"),
        }
    }

    /// Adds the entry or replaces it. `size` is that of the installed files in bytes.
    pub fn write(&self, installation: &Installation, version: &str, size: u64) -> io::Result<()> {
        let root = installation.root();
        let launcher = installation.launcher();
        let uninstaller = root.join(UNINSTALLER);
        let uninstaller = uninstaller.display();
        let key = Key::create(&self.key)?;
        if !self.belongs_to(installation) {
            // The number is that of the other one.
            key.set_text(MADE_FOLDERS, "0")?;
        }
        key.set_text(LOCATION, root)?;
        key.set_text("DisplayIcon", &launcher)?;
        key.set_text("Publisher", NAME)?;
        key.set_text("UninstallString", format!("\"{uninstaller}\""))?;
        key.set_text(
            "QuietUninstallString",
            format!("\"{uninstaller}\" {SILENT}"),
        )?;
        key.set_text("URLInfoAbout", REPOSITORY)?;
        key.set_text("HelpLink", format!("{REPOSITORY}/issues"))?;
        key.set_text("URLUpdateInfo", format!("{REPOSITORY}/releases"))?;
        key.set_number("NoModify", 1)?;
        key.set_number("NoRepair", 1)?;
        set_version(&key, version, size)?;
        // Last, so that an interrupted one never shows.
        self.show()
    }

    /// Call it when another version has become current. Does nothing when this installation is
    /// not the registered one.
    pub fn set_version(
        &self,
        installation: &Installation,
        version: &str,
        size: u64,
    ) -> io::Result<()> {
        if self.belongs_to(installation) {
            set_version(&Key::open(&self.key)?, version, size)?;
        }
        Ok(())
    }

    /// Before a first installation writes any file: if it is interrupted, the next one finds the
    /// folder. Windows shows the entry only after [`Registration::write`].
    ///
    /// `made_folders` is how many folders around that of the installation were not there before,
    /// such as `%LOCALAPPDATA%\Programs` for the first program of a user. They go with it if they
    /// are empty then. Later updates leave the number as it is.
    pub(super) fn claim(&self, installation: &Installation, made_folders: usize) -> io::Result<()> {
        self.hide()?;
        let key = Key::create(&self.key)?;
        key.set_text(MADE_FOLDERS, made_folders.to_string())?;
        key.set_text(LOCATION, installation.root())
    }

    /// Windows leaves out entries without a name.
    pub(super) fn hide(&self) -> io::Result<()> {
        delete_value(&self.key, SHOWN)
    }

    /// Takes [`Registration::hide`] back.
    pub(super) fn show(&self) -> io::Result<()> {
        Key::open(&self.key)?.set_text(SHOWN, NAME)
    }

    pub(super) fn made_folders(&self) -> usize {
        read_text(HKEY_CURRENT_USER, &self.key, MADE_FOLDERS)
            .and_then(|text| text.to_str()?.parse().ok())
            .unwrap_or(0)
    }

    /// The installation that Windows knows of, if it is still there.
    pub fn installation(&self) -> Option<Installation> {
        self.folder()
            .filter(|folder| super::is_installation(folder))
            .map(Installation::at)
    }

    /// Whether the entry is that of this installation and not of a later one elsewhere.
    pub fn belongs_to(&self, installation: &Installation) -> bool {
        self.folder()
            .is_some_and(|folder| same(&folder, installation.root()))
    }

    /// Removes the entry, whoever it belongs to.
    pub(super) fn remove(&self) -> io::Result<()> {
        delete_key(&self.key)
    }

    /// Where the application is or was: it may be damaged or gone.
    pub fn folder(&self) -> Option<PathBuf> {
        read_text(HKEY_CURRENT_USER, &self.key, LOCATION)
            .filter(|text| !text.is_empty())
            .map(PathBuf::from)
    }
}

fn set_version(key: &Key, version: &str, size: u64) -> io::Result<()> {
    // SAFETY: Returns a plain value.
    let today = unsafe { GetLocalTime() };
    let today = format!("{:04}{:02}{:02}", today.wYear, today.wMonth, today.wDay);
    key.set_text("DisplayVersion", version)?;
    key.set_text("InstallDate", today)?;
    let size = u32::try_from(size.div_ceil(1024)).unwrap_or(u32::MAX);
    key.set_number("EstimatedSize", size)
}
