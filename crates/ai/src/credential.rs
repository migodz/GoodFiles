//! Where the setup of the cloud model with its key is stored: Windows Credential Manager, and
//! nowhere else.

use gf_contracts::ErrorCode;
use gf_contracts::ai::CloudSetup;
use gf_runtime::Result;

/// Longest value that Windows stores, in bytes.
pub const LONGEST: usize = 5 * 512;

pub trait Vault: Send + Sync {
    /// `None` also when the stored value cannot be read, so that it can be entered again.
    fn load(&self) -> Result<Option<CloudSetup>>;
    fn save(&self, setup: &CloudSetup) -> Result<()>;
    fn remove(&self) -> Result<()>;
}

pub fn write(setup: &CloudSetup) -> Result<Vec<u8>> {
    serde_json::to_vec(setup).map_err(|_| ErrorCode::Internal.into())
}

/// For tests.
#[derive(Default)]
pub struct Memory(std::sync::Mutex<Option<CloudSetup>>);

impl Memory {
    fn value(&self) -> std::sync::MutexGuard<'_, Option<CloudSetup>> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl Vault for Memory {
    fn load(&self) -> Result<Option<CloudSetup>> {
        Ok(self.value().clone())
    }

    fn save(&self, setup: &CloudSetup) -> Result<()> {
        *self.value() = Some(setup.clone());
        Ok(())
    }

    fn remove(&self) -> Result<()> {
        *self.value() = None;
        Ok(())
    }
}

#[cfg(windows)]
pub use system::CredentialManager;

#[cfg(windows)]
mod system {
    use super::*;
    use gf_contracts::ErrorInfo;
    use windows::Win32::Foundation::ERROR_NOT_FOUND;
    use windows::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };
    use windows::core::{Error, HSTRING, PWSTR};

    /// One entry, which the user also finds in Control Panel.
    pub struct CredentialManager {
        target: HSTRING,
    }

    impl Default for CredentialManager {
        fn default() -> Self {
            Self::named("GoodFiles/ai")
        }
    }

    impl CredentialManager {
        pub fn named(target: &str) -> Self {
            Self {
                target: target.into(),
            }
        }
    }

    impl Vault for CredentialManager {
        fn load(&self) -> Result<Option<CloudSetup>> {
            let mut found: *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: `found` is only used after the call succeeded.
            let read = unsafe { CredReadW(&self.target, CRED_TYPE_GENERIC, None, &mut found) };
            if let Err(error) = read {
                return missing(&error).then_some(None).ok_or_else(|| info(&error));
            }
            // SAFETY: The call returned a credential that belongs to us until it is freed, and
            // its blob has the given size. It is null only when that size is 0.
            unsafe {
                let size = (*found).CredentialBlobSize as usize;
                let setup = if size == 0 {
                    None
                } else {
                    let blob = std::slice::from_raw_parts_mut((*found).CredentialBlob, size);
                    let setup = serde_json::from_slice(blob).ok();
                    wipe(blob);
                    setup
                };
                CredFree(found.cast());
                Ok(setup)
            }
        }

        fn save(&self, setup: &CloudSetup) -> Result<()> {
            let mut blob = write(setup)?;
            let mut user: Vec<u16> = "GoodFiles\0".encode_utf16().collect();
            let credential = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: PWSTR(self.target.as_ptr().cast_mut()),
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                // Stays on this computer, unlike roaming credentials.
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                UserName: PWSTR(user.as_mut_ptr()),
                ..CREDENTIALW::default()
            };
            // SAFETY: All pointers are valid during the call, which only reads.
            let saved = unsafe { CredWriteW(&credential, 0) };
            wipe(&mut blob);
            saved.map_err(|error| info(&error))
        }

        fn remove(&self) -> Result<()> {
            // SAFETY: A plain call.
            match unsafe { CredDeleteW(&self.target, CRED_TYPE_GENERIC, None) } {
                Err(error) if !missing(&error) => Err(info(&error)),
                _ => Ok(()),
            }
        }
    }

    fn missing(error: &Error) -> bool {
        error.code() == ERROR_NOT_FOUND.to_hresult()
    }

    fn info(error: &Error) -> ErrorInfo {
        ErrorInfo {
            os_code: Some(error.code().0.cast_unsigned()),
            ..ErrorCode::Internal.into()
        }
    }

    fn wipe(bytes: &mut [u8]) {
        bytes.fill(0);
        std::hint::black_box(bytes);
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use gf_contracts::Secret;

        struct Removed(CredentialManager);

        impl Drop for Removed {
            fn drop(&mut self) {
                let _ = self.0.remove();
            }
        }

        #[test]
        fn a_setup_is_stored_replaced_and_removed() {
            let name = format!("GoodFiles/test/{}", std::process::id());
            let vault = Removed(CredentialManager::named(&name));
            let vault = &vault.0;
            assert!(vault.load().unwrap().is_none());
            vault.remove().unwrap();
            for key in ["one", "密钥"] {
                let setup = CloudSetup {
                    provider: "other".into(),
                    base_url: "https://api.example.com".into(),
                    model: "m".into(),
                    api_key: Some(Secret(key.into())),
                };
                vault.save(&setup).unwrap();
                assert_eq!(vault.load().unwrap().unwrap().api_key, setup.api_key);
            }
            vault.remove().unwrap();
            assert!(vault.load().unwrap().is_none());
        }
    }
}
