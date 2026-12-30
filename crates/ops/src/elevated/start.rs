//! Starts the helper.

use super::pipe::{NAME, beside, listen};
use super::process::handle;
use super::{CONNECTIONS, Elevated, Link};
use crate::com::{self, wide, wide_path};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, HWND};
use windows::Win32::System::Threading::{GetProcessId, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{GUID, PCWSTR, w};

const PROGRAM: &str = "goodfiles-elevated.exe";

/// Time for the helper to connect, once the user agreed.
const PATIENCE: Duration = Duration::from_secs(30);

pub fn start(window: Option<isize>) -> Result<Elevated> {
    let program = beside(PROGRAM).map_err(|e| ErrorInfo::from_io(&e))?;
    connect(move |name| launch(program, name, window))
}

/// `launch` starts the helper with the name of the pipe.
pub fn connect(launch: impl FnOnce(String) -> Result<OwnedHandle>) -> Result<Elevated> {
    let info = |e: io::Error| ErrorInfo::from_io(&e);
    let user = crate::recycle::user().ok_or(ErrorCode::Internal)?;
    let number = GUID::new().map_err(|e| com::failed(&e))?.to_u128();
    let name = format!("{NAME}{number:032x}");
    let listening = listen(&name, user, CONNECTIONS).map_err(info)?;
    let helper = launch(name)?;
    // SAFETY: The handle is open, so the number belongs to this process until it is closed.
    let id = unsafe { GetProcessId(handle(&helper)) };
    let until = Instant::now() + PATIENCE;
    let links = listening
        .into_iter()
        .map(|instance| Ok(Box::new(instance.accept(&helper, id, until)?) as Box<dyn Link>))
        .collect::<io::Result<Vec<_>>>()
        .map_err(|_| ErrorCode::Unavailable)?;
    let ended = move || {
        // SAFETY: The handle is open. A flush can take long on a slow drive.
        unsafe { WaitForSingleObject(handle(&helper), 60_000) };
    };
    Elevated::new(links, user, ended).map_err(|_| ErrorCode::Unavailable.into())
}

/// Returns when the user has answered.
fn launch(program: PathBuf, name: String, window: Option<isize>) -> Result<OwnedHandle> {
    let process = com::run(move || {
        let (program, name) = (wide_path(&program), wide(&name));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: HWND(window.unwrap_or_default() as *mut _),
            lpVerb: w!("runas"),
            lpFile: PCWSTR(program.as_ptr()),
            lpParameters: PCWSTR(name.as_ptr()),
            nShow: SW_HIDE.0,
            ..SHELLEXECUTEINFOW::default()
        };
        // SAFETY: All texts end with a zero and live until the call returns.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|e| match e.code() {
            code if code == ERROR_CANCELLED.to_hresult() => ErrorCode::Cancelled.into(),
            code if code == ERROR_FILE_NOT_FOUND.to_hresult() => ErrorCode::Unavailable.into(),
            _ => com::failed(&e),
        })?;
        Ok(info.hProcess.0 as isize)
    })?;
    if process == 0 {
        return Err(ErrorCode::Unavailable.into());
    }
    // SAFETY: The call above handed the open handle over.
    Ok(unsafe { OwnedHandle::from_raw_handle(process as *mut _) })
}
