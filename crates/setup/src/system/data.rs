use super::path::{is_link, is_real_folder, real, within};
use super::win::{known_folder, patiently};
use super::{NAME, is_installation, location};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::Security::Credentials::{
    CRED_TYPE, CREDENTIALW, CredDeleteW, CredEnumerateW, CredFree,
};
use windows::Win32::UI::Shell::FOLDERID_LocalAppData;
use windows::core::HSTRING;

/// Names of the entries in the Windows Credential Manager begin like this.
const CREDENTIALS: &str = "GoodFiles/";

/// What `gf_runtime::data_folder` returns unless [`REPLACEMENT`] is set.
pub(super) fn folder() -> io::Result<PathBuf> {
    Ok(known_folder(&FOLDERID_LocalAppData)?.join(NAME))
}

/// Set by developers and tests, whose data is not ours to remove.
const REPLACEMENT: &str = "GOODFILES_DATA";

/// Settings, indexes, caches and saved passwords of the current user.
#[derive(Debug, Clone)]
pub struct UserData {
    folder: PathBuf,
    credentials: String,
}

#[derive(Debug)]
pub enum DataError {
    /// The folder is a link, holds an installation or is not the expected one. Nothing was
    /// removed.
    Refused(PathBuf),
    /// The application is still installed in this folder. Nothing was removed.
    Needed(PathBuf),
    /// Some of it may be gone.
    Failed(io::Error),
}

impl UserData {
    /// `None` when `GOODFILES_DATA` leads to the usual folder, which is not removed then.
    pub fn of_user() -> io::Result<Option<Self>> {
        let folder = folder()?;
        if let Some(replacement) = std::env::var_os(REPLACEMENT) {
            let (replacement, usual) = (real(replacement.as_ref()), real(&folder));
            if within(&replacement, &usual) || within(&usual, &replacement) {
                return Ok(None);
            }
        }
        Ok(Some(Self {
            folder,
            credentials: CREDENTIALS.into(),
        }))
    }

    /// Data in another folder, with credentials that begin with `GoodFiles/` and this name.
    /// For tests.
    pub fn inside(parent: &Path, credentials: &str) -> Self {
        Self {
            folder: parent.join(NAME),
            credentials: format!("{CREDENTIALS}{credentials}"),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// In bytes. Reads every folder in it, so call it in the background.
    pub fn size(&self) -> u64 {
        if is_real_folder(&self.folder) {
            size(&self.folder)
        } else {
            0
        }
    }

    /// Removes all of it for good. Close the application first.
    pub fn remove(&self) -> Result<(), DataError> {
        match fs::symlink_metadata(&self.folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(DataError::Failed(error)),
            Ok(_) => {
                if !self.is_expected() {
                    return Err(DataError::Refused(self.folder.clone()));
                }
                // Removes links in it, not what they lead to. The processes of WebView2 end
                // some seconds after the application.
                patiently(Duration::from_secs(10), || {
                    match fs::remove_dir_all(&self.folder) {
                        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                        result => result,
                    }
                })
                .map_err(DataError::Failed)?;
            }
        }
        remove_credentials(&self.credentials).map_err(DataError::Failed)
    }

    fn is_expected(&self) -> bool {
        self.folder.is_absolute()
            && self.folder.file_name().is_some_and(|name| name == NAME)
            && is_real_folder(&self.folder)
            && !location::is_shared(&self.folder)
            && !location::is_system(&self.folder)
            && !is_installation(&self.folder)
    }
}

fn size(folder: &Path) -> u64 {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?)))
        .map(|(path, found)| match found.is_dir() {
            _ if is_link(&found) => 0,
            true => size(&path),
            false => found.len(),
        })
        .sum()
}

/// Of any type, but only those of the current user whose name begins with `prefix`.
fn remove_credentials(prefix: &str) -> io::Result<()> {
    let mut count = 0;
    let mut list: *mut *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: The filter and the results live until the call returns.
    let found = unsafe {
        CredEnumerateW(
            &HSTRING::from(format!("{prefix}*")),
            None,
            &mut count,
            &mut list,
        )
    };
    match found {
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => return Ok(()),
        result => result?,
    }
    // SAFETY: The call has returned `count` pointers to credentials with terminated names. They
    // are copied before the list is freed and not used afterwards.
    let names: Vec<(HSTRING, CRED_TYPE)> = unsafe {
        let names = std::slice::from_raw_parts(list, count as usize)
            .iter()
            .map(|entry| {
                let name = HSTRING::from_wide((**entry).TargetName.as_wide());
                (name, (**entry).Type)
            })
            .collect();
        CredFree(list.cast());
        names
    };
    let mut result = Ok(());
    for (name, kind) in names {
        // The filter ignores case, and a wrong one must not cost the user other passwords.
        if !name.to_string_lossy().starts_with(prefix) {
            continue;
        }
        // SAFETY: The name lives until the call returns.
        if let Err(error) = unsafe { CredDeleteW(&name, kind, None) } {
            result = Err(error.into());
        }
    }
    result
}
