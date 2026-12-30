//! Whether two programs come from the same publisher.
//!
//! The question that Windows asks the user names the publisher of the helper. When that is
//! GoodFiles, the helper must not work for anybody else: a stranger could copy it, put a program
//! of its own beside the copy under the name of the application, and have the user confirm what
//! looks like GoodFiles. So a signed program only deals with one that is validly signed by the
//! same publisher, in both directions.
//!
//! Without a signature, as in development and in the automatic checks, there is nothing to
//! compare, and paths and processes decide alone. The user then reads "unknown publisher", so a
//! stranger gains nothing from this helper that a program of its own would not give. The same
//! holds when somebody removes the signature from a copy. A release has to be signed; whoever
//! builds one checks that with [`is_signed`].
//!
//! The publisher is the subject of the certificate together with the root that vouches for it,
//! not the certificate itself: a renewed certificate keeps both, and some services issue a new
//! one every few days. The name alone would not do, because another authority may have
//! certified a namesake.

use super::process::{handle, own_program};
use crate::com::wide_path;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::OnceLock;
use windows::Win32::Foundation::{
    GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, TRUST_E_NOSIGNATURE,
    TRUST_E_PROVIDER_UNKNOWN, TRUST_E_SUBJECT_FORM_UNKNOWN,
};
use windows::Win32::Security::Cryptography::CERT_CONTEXT;
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvSignerFromChain,
    WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::core::PCWSTR;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signature {
    Missing,
    /// Changed after it was signed, or signed by someone whom Windows does not trust.
    Invalid,
    Valid(Publisher),
}

/// Both as they are encoded in the certificates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publisher {
    pub subject: Vec<u8>,
    pub root: Vec<u8>,
}

/// Whether a program with the signature `own` deals with one that has the signature `other`.
pub fn allows(own: &Signature, other: &Signature) -> bool {
    match own {
        Signature::Missing => true,
        Signature::Invalid => false,
        Signature::Valid(_) => own == other,
    }
}

/// Whether this program carries a valid signature. A release without one would not know its own
/// helper from a copy that works for others.
pub fn is_signed() -> bool {
    matches!(own(), Signature::Valid(_))
}

fn own() -> &'static Signature {
    static OWN: OnceLock<Signature> = OnceLock::new();
    OWN.get_or_init(|| {
        let own = own_program().and_then(|program| Ok(signature(&program, &open(&program)?)));
        own.unwrap_or(Signature::Invalid)
    })
}

/// Checks the file of the other program. As long as the result is kept, the file can neither be
/// changed nor get another name, and neither can the folders around it.
pub fn hold(program: &Path) -> io::Result<File> {
    let file = open(program)?;
    if allows(own(), &signature(program, &file)) {
        Ok(file)
    } else {
        Err(ErrorKind::PermissionDenied.into())
    }
}

fn open(program: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(program)
}

/// The signature inside of the open file; those that Windows keeps in catalogues do not count.
pub fn signature(path: &Path, file: &File) -> Signature {
    let name = wide_path(path);
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(name.as_ptr()),
        hFile: handle(file),
        ..WINTRUST_FILE_INFO::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        // Asking whether the certificate was withdrawn can take long, and an answer that does
        // not come decides nothing. Windows asks that itself before it asks the user.
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwProvFlags: WTD_REVOCATION_CHECK_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &raw mut info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..WINTRUST_DATA::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let nobody = HWND(INVALID_HANDLE_VALUE.0);
    // SAFETY: The structures and what they point to live until the second call has freed the
    // state of the first one. The last error is read before anything else can change it.
    unsafe {
        let result = WinVerifyTrust(nobody, &raw mut action, (&raw mut data).cast());
        let reason = GetLastError().0.cast_signed();
        let found = if result == 0 {
            publisher(data.hWVTStateData).map_or(Signature::Invalid, Signature::Valid)
        } else {
            let none = [
                TRUST_E_NOSIGNATURE,
                TRUST_E_SUBJECT_FORM_UNKNOWN,
                TRUST_E_PROVIDER_UNKNOWN,
            ];
            // The same result, with another reason, also means that the file cannot be read.
            let missing = result == TRUST_E_NOSIGNATURE.0 && none.iter().any(|e| e.0 == reason);
            if missing {
                Signature::Missing
            } else {
                Signature::Invalid
            }
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(nobody, &raw mut action, (&raw mut data).cast());
        found
    }
}

/// # Safety
///
/// `state` is that of a verification that succeeded and was not closed yet.
unsafe fn publisher(state: HANDLE) -> Option<Publisher> {
    let encoded = |start: *const u8, length: u32| {
        // SAFETY: Windows gives the start and the length of what belongs to `state`.
        (!start.is_null())
            .then(|| unsafe { std::slice::from_raw_parts(start, length as usize).to_vec() })
    };
    // SAFETY: Every pointer is checked and belongs to `state`.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0).as_ref()?;
        if signer.pasCertChain.is_null() {
            return None;
        }
        // From the certificate of the publisher up to the root.
        let chain = std::slice::from_raw_parts(signer.pasCertChain, signer.csCertChain as usize);
        let own: &CERT_CONTEXT = chain.first()?.pCert.as_ref()?;
        let root: &CERT_CONTEXT = chain.last()?.pCert.as_ref()?;
        let subject = own.pCertInfo.as_ref()?.Subject;
        Some(Publisher {
            subject: encoded(subject.pbData, subject.cbData)?,
            root: encoded(root.pbCertEncoded, root.cbCertEncoded)?,
        })
    }
}
