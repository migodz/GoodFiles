use super::path::same;
use super::{NAME, SILENT, UNINSTALLER};
use gf_install::Installation;
use std::io;
use std::path::PathBuf;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegGetValueW,
    RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::HSTRING;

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
        key.set_text("InstallLocation", root)?;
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
        key.set_version(version, size)?;
        // Windows leaves out entries without a name, so an interrupted one never shows.
        key.set_text("DisplayName", NAME)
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
            Key::open(&self.key)?.set_version(version, size)?;
        }
        Ok(())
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
        // SAFETY: The text lives until the call returns. This function never removes a key that
        // has others in it.
        let result = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(&self.key)) };
        match result {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(()),
            result => check(result),
        }
    }

    /// Where the application is or was: it may be damaged or gone.
    pub fn folder(&self) -> Option<PathBuf> {
        read_text(HKEY_CURRENT_USER, &self.key, "InstallLocation")
            .filter(|text| !text.is_empty())
            .map(PathBuf::from)
    }
}

/// An open key, closed when dropped.
struct Key(HKEY);

impl Key {
    fn create(path: &str) -> io::Result<Self> {
        let mut key = HKEY::default();
        // SAFETY: The text and the handle live until the call returns.
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut key,
                None,
            )
        })?;
        Ok(Self(key))
    }

    fn open(path: &str) -> io::Result<Self> {
        let mut key = HKEY::default();
        // SAFETY: As in `create`.
        check(unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                None,
                KEY_SET_VALUE,
                &mut key,
            )
        })?;
        Ok(Self(key))
    }

    fn set_version(&self, version: &str, size: u64) -> io::Result<()> {
        // SAFETY: Returns a plain value.
        let today = unsafe { GetLocalTime() };
        let today = format!("{:04}{:02}{:02}", today.wYear, today.wMonth, today.wDay);
        self.set_text("DisplayVersion", version)?;
        self.set_text("InstallDate", today)?;
        let size = u32::try_from(size.div_ceil(1024)).unwrap_or(u32::MAX);
        self.set_number("EstimatedSize", size)
    }

    fn set_text(&self, name: &str, text: impl AsRef<std::ffi::OsStr>) -> io::Result<()> {
        use std::os::windows::ffi::OsStrExt;
        let text: Vec<u8> = text
            .as_ref()
            .encode_wide()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        self.set(name, REG_SZ, &text)
    }

    fn set_number(&self, name: &str, number: u32) -> io::Result<()> {
        self.set(name, REG_DWORD, &number.to_le_bytes())
    }

    fn set(&self, name: &str, kind: REG_VALUE_TYPE, value: &[u8]) -> io::Result<()> {
        // SAFETY: The key is open, and the texts live until the call returns.
        check(unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, kind, Some(value)) })
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: The key is open and not used again.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// `None` when the value is missing or not a text.
pub(super) fn read_text(root: HKEY, key: &str, name: &str) -> Option<std::ffi::OsString> {
    use std::os::windows::ffi::OsStringExt;
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut size = 0;
    // SAFETY: The texts live until the calls return, and `size` is that of the buffer in bytes.
    unsafe {
        let ask = |buffer: Option<*mut _>, size: &mut u32| {
            RegGetValueW(root, &key, &name, RRF_RT_REG_SZ, None, buffer, Some(size))
        };
        check(ask(None, &mut size)).ok()?;
        let mut text = vec![0_u16; (size as usize).div_ceil(2)];
        check(ask(Some(text.as_mut_ptr().cast()), &mut size)).ok()?;
        let end = text.iter().position(|unit| *unit == 0)?;
        Some(std::ffi::OsString::from_wide(&text[..end]))
    }
}

fn check(result: WIN32_ERROR) -> io::Result<()> {
    Ok(result.ok()?)
}
