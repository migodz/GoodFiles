//! Questions about processes and their rights.

use crate::com::wide;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use windows::Win32::Foundation::{
    ERROR_NOT_ALL_ASSIGNED, FILETIME, GetLastError, HANDLE, LUID, WAIT_TIMEOUT, WIN32_ERROR,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_PRIVILEGES_ATTRIBUTES,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, INFINITE, OpenProcess, OpenProcessToken,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

pub fn handle(owned: &impl AsRawHandle) -> HANDLE {
    HANDLE(owned.as_raw_handle())
}

/// The plain number of a Win32 error, which `std` can classify.
pub fn error(error: windows::core::Error) -> io::Error {
    let code =
        WIN32_ERROR::from_error(&error).map_or(error.code().0, |win32| win32.0.cast_signed());
    io::Error::from_raw_os_error(code)
}

/// The program that this process runs, by its real path and not by a letter made with `subst`.
pub fn own_program() -> io::Result<PathBuf> {
    // SAFETY: The handle of the own process needs no closing.
    program(unsafe { GetCurrentProcess() })
}

/// Another process. Its number belongs to it as long as this is kept, even after its end.
pub struct Peer(OwnedHandle);

impl Peer {
    pub fn open(process: u32) -> io::Result<Self> {
        let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        // SAFETY: Ordinary call; the new handle has one owner.
        let open = || unsafe {
            OpenProcess(rights, false, process)
                .map(|handle| OwnedHandle::from_raw_handle(handle.0))
                .map_err(error)
        };
        let process = open().or_else(|refused| {
            // It may belong to another user, when the user entered the account of an
            // administrator.
            let _allowed = Privilege::enable("SeDebugPrivilege").map_err(|_| refused)?;
            open()
        })?;
        Ok(Self(process))
    }

    /// The file from which it runs, under the name that the file has now.
    pub fn program(&self) -> io::Result<PathBuf> {
        program(handle(&self.0))
    }

    pub fn is_running(&self) -> bool {
        // SAFETY: The handle is open.
        unsafe { WaitForSingleObject(handle(&self.0), 0) == WAIT_TIMEOUT }
    }

    /// Returns when it has ended.
    pub fn wait(&self) {
        // SAFETY: The handle is open.
        unsafe { WaitForSingleObject(handle(&self.0), INFINITE) };
    }

    /// Whether it began before this process. A process that began later cannot have started this
    /// one, and only has the number of the one that did.
    pub fn is_older(&self) -> io::Result<bool> {
        // SAFETY: The handle of the own process needs no closing.
        Ok(began(handle(&self.0))? <= began(unsafe { GetCurrentProcess() })?)
    }
}

fn began(process: HANDLE) -> io::Result<u64> {
    let [mut began, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: The four times live until the call returns.
    unsafe { GetProcessTimes(process, &mut began, &mut ended, &mut kernel, &mut user) }
        .map_err(error)?;
    Ok(u64::from(began.dwHighDateTime) << 32 | u64::from(began.dwLowDateTime))
}

fn program(process: HANDLE) -> io::Result<PathBuf> {
    let mut buffer = vec![0; 0x8000];
    let mut length = buffer.len() as u32;
    // SAFETY: The buffer is passed with its length, which then tells how much was filled.
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .map_err(error)?;
    buffer.truncate(length as usize);
    Ok(crate::names::from_wide(&buffer).into())
}

/// A right that administrators have, but that is off until it is asked for. Off again when
/// this is dropped.
pub struct Privilege(OwnedHandle, LUID);

impl Privilege {
    pub fn enable(name: &str) -> io::Result<Self> {
        let name = wide(name);
        let mut id = LUID::default();
        let mut token = HANDLE::default();
        // SAFETY: `name` ends with a zero; the token gets one owner.
        let token = unsafe {
            LookupPrivilegeValueW(None, PCWSTR(name.as_ptr()), &mut id).map_err(error)?;
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token)
                .map_err(error)?;
            OwnedHandle::from_raw_handle(token.0)
        };
        let privilege = Self(token, id);
        privilege.set(SE_PRIVILEGE_ENABLED)?;
        Ok(privilege)
    }

    fn set(&self, attributes: TOKEN_PRIVILEGES_ATTRIBUTES) -> io::Result<()> {
        let state = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: self.1,
                Attributes: attributes,
            }],
        };
        // SAFETY: `state` lives until the call returns, which reports missing rights only
        // through the last error.
        unsafe {
            AdjustTokenPrivileges(handle(&self.0), false, Some(&state), 0, None, None)
                .map_err(error)?;
            if GetLastError() == ERROR_NOT_ALL_ASSIGNED {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        Ok(())
    }
}

impl Drop for Privilege {
    fn drop(&mut self) {
        let _ = self.set(TOKEN_PRIVILEGES_ATTRIBUTES(0));
    }
}
