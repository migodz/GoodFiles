use std::path::Path;
use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_NAME_ATTR_TYPE, CertGetNameStringW, szOID_ORGANIZATION_NAME,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows::core::{HSTRING, PCWSTR};

/// Whether the program carries an intact signature that Windows trusts, from a certificate
/// issued to exactly this organization.
///
/// Does not ask whether the certificate was revoked: networks that block the servers for that
/// would then keep the application from being installed.
pub fn is_signed_by(program: &Path, organization: &str) -> bool {
    let path = HSTRING::from(program);
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let verify = |data: &mut WINTRUST_DATA| {
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // Without a window, nothing can ask the user.
        let window = windows::Win32::Foundation::HWND(INVALID_HANDLE_VALUE.0);
        // SAFETY: `data` and the file and path in it live until the call returns.
        unsafe { WinVerifyTrust(window, &mut action, (data as *mut WINTRUST_DATA).cast()) }
    };
    let trusted = verify(&mut data) == 0;
    // SAFETY: The state exists between the two calls to `verify`; every pointer that it
    // contains is checked before it is followed.
    let signer = trusted.then(|| unsafe {
        let state = WTHelperProvDataFromStateData(data.hWVTStateData);
        if state.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(state, 0, false, 0).as_ref()?;
        organization_of(signer.pasCertChain.as_ref()?.pCert)
    });
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    verify(&mut data);
    signer
        .flatten()
        .is_some_and(|signer| signer == organization)
}

/// # Safety
///
/// `certificate` must be null or point to one that is still open.
unsafe fn organization_of(certificate: *const CERT_CONTEXT) -> Option<String> {
    if certificate.is_null() {
        return None;
    }
    let mut name = [0; 256];
    // SAFETY: The caller answers for the certificate; the rest lives until the call returns.
    let length = unsafe {
        CertGetNameStringW(
            certificate,
            CERT_NAME_ATTR_TYPE,
            0,
            Some(szOID_ORGANIZATION_NAME.0.cast()),
            Some(&mut name),
        )
    };
    // Counts the zero at the end.
    let length = (length as usize).checked_sub(1)?;
    String::from_utf16(&name[..length]).ok()
}
