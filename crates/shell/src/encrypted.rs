//! Files that Windows keeps encrypted for the person (EFS). It does so for each file by itself,
//! so a new file beside an encrypted one is not.

use crate::items::is_long;
use crate::native::verbatim;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::Storage::FileSystem::{
    EncryptFileW, FILE_ATTRIBUTE_ENCRYPTED, FreeEncryptionCertificateHashList,
    QueryUsersOnEncryptedFile,
};
use windows::core::HSTRING;

pub fn is(attributes: u32) -> bool {
    attributes & FILE_ATTRIBUTE_ENCRYPTED.0 != 0
}

/// Encrypts a file or, for all files that are made in it later, a folder. Nobody may have it
/// open. Afterwards it is encrypted, or this fails.
pub fn encrypt(path: &Path) -> Result<()> {
    let encrypted = || Ok(is(std::fs::symlink_metadata(path)?.file_attributes()));
    let failed = |cause: io::Error| match ErrorInfo::from_io(&cause) {
        // Without a certificate, or where the rules of a company forbid it.
        error if error.code == ErrorCode::Internal => ErrorCode::Unsupported.into(),
        error => error,
    };
    if encrypted().map_err(failed)? {
        return Ok(());
    }
    // SAFETY: the text lives until the call returns.
    unsafe { EncryptFileW(&name(path)) }.map_err(|cause| failed(cause.into()))?;
    if encrypted().map_err(failed)? {
        Ok(())
    } else {
        Err(ErrorCode::Unsupported.into())
    }
}

/// Whether others can read the encrypted file as well. A new file is encrypted for the person
/// alone.
pub fn is_shared(path: &Path) -> Result<bool> {
    let mut users = std::ptr::null_mut();
    // SAFETY: the text and `users` live until the calls return. On success the list is allocated
    // for the caller, and freed once.
    unsafe {
        let result = WIN32_ERROR(QueryUsersOnEncryptedFile(&name(path), &mut users));
        if result != ERROR_SUCCESS || users.is_null() {
            return Err(ErrorCode::Unsupported.into());
        }
        let count = (*users).nCert_Hash;
        FreeEncryptionCertificateHashList(users);
        Ok(count > 1)
    }
}

fn name(path: &Path) -> HSTRING {
    if is_long(path) {
        verbatim(path)
    } else {
        HSTRING::from(path.as_os_str())
    }
}
