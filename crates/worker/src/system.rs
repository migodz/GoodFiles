//! Windows: the rights of the separate process, its pipes and window messages.

use crate::Profile;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::mpsc::{Receiver, TryRecvError};
use windows::Win32::Foundation::{HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, CreateWellKnownSid, GetLengthSid, GetTokenInformation,
    LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, PSID, SE_CHANGE_NOTIFY_NAME, SE_PRIVILEGE_REMOVED,
    SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, SetTokenInformation, TOKEN_ADJUST_DEFAULT,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_MANDATORY_LABEL, TOKEN_PRIVILEGES, TOKEN_QUERY,
    TokenIntegrityLevel, TokenPrivileges, WinLowLabelSid,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Console::{
    GetStdHandle, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
};
use windows::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcessToken, PROCESS_MITIGATION_POLICY,
    ProcessChildProcessPolicy, ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy,
    SetEvent, SetProcessMitigationPolicy, TerminateProcess,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, TranslateMessage,
};

const MOST_MEMORY: usize = 2 << 30;

/// Prepares the process for its work. When this fails, it must not handle any call.
pub fn enter(profile: Profile) -> io::Result<()> {
    // SAFETY: Plain values. A crash then ends the process at once, without a dialog or a report
    // that would delay the answer to the user.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
    }
    match profile {
        Profile::Files => {
            limit_memory()?;
            give_up_rights()?;
            // SAFETY: First use of COM on this thread, which keeps it until the process ends.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        }
        Profile::Extensions => {
            // SAFETY: As above; no window exists yet. The first call fails only when a manifest
            // already sets the awareness.
            unsafe {
                let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                OleInitialize(None)?;
            }
        }
    }
    Ok(())
}

/// A small file can describe an enormous picture; then the decoder runs out of memory and not
/// the computer.
fn limit_memory() -> io::Result<()> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        ProcessMemoryLimit: MOST_MEMORY,
        ..Default::default()
    };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    // SAFETY: The structure lives through the call and its size is given. The job is not closed:
    // it belongs to the process until its end.
    unsafe {
        let job = CreateJobObjectW(None, None)?;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        AssignProcessToJobObject(job, GetCurrentProcess())?;
    }
    Ok(())
}

/// Low integrity: Windows refuses to let the process change files, settings and other
/// processes of the user. None of this can be taken back.
fn give_up_rights() -> io::Result<()> {
    // The bits are those of the policy structures in winnt.h.
    let no_child_processes = 1;
    let no_extension_points = 1;
    let no_remote_or_low_integrity_images = 0b11;
    set_policy(ProcessChildProcessPolicy, no_child_processes)?;
    set_policy(ProcessExtensionPointDisablePolicy, no_extension_points)?;
    set_policy(ProcessImageLoadPolicy, no_remote_or_low_integrity_images)?;

    let mut token = HANDLE::default();
    // SAFETY: `token` receives a handle that nothing else owns.
    let token = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_PRIVILEGES,
            &mut token,
        )?;
        OwnedHandle::from_raw_handle(token.0)
    };
    let token = HANDLE(token.as_raw_handle());
    remove_privileges(token)?;

    let mut sid = [0_u64; (SECURITY_MAX_SID_SIZE as usize).div_ceil(8)];
    let mut length = size_of_val(&sid) as u32;
    let psid = PSID(sid.as_mut_ptr().cast());
    // SAFETY: `sid` is large enough for every identifier, aligned, and outlives the label.
    unsafe {
        CreateWellKnownSid(WinLowLabelSid, None, Some(psid), &mut length)?;
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: psid,
                Attributes: SE_GROUP_INTEGRITY as u32,
            },
        };
        SetTokenInformation(
            token,
            TokenIntegrityLevel,
            (&raw const label).cast(),
            size_of_val(&label) as u32 + GetLengthSid(psid),
        )?;
    }
    Ok(())
}

fn set_policy(policy: PROCESS_MITIGATION_POLICY, flags: u32) -> io::Result<()> {
    // SAFETY: Each policy used here is a structure of 32 flags.
    unsafe {
        SetProcessMitigationPolicy(policy, (&raw const flags).cast(), size_of_val(&flags))?;
    }
    Ok(())
}

/// Matters when the application runs as an administrator. Keeps only the right to pass through
/// folders, which reading files needs.
fn remove_privileges(token: HANDLE) -> io::Result<()> {
    let mut keep = LUID::default();
    let mut length = 0;
    // SAFETY: The first call only asks for the length. `held` is at least that long and aligned
    // for the structure; its entries are read only as far as Windows reports them.
    unsafe {
        LookupPrivilegeValueW(None, SE_CHANGE_NOTIFY_NAME, &mut keep)?;
        let _ = GetTokenInformation(token, TokenPrivileges, None, 0, &mut length);
        let mut held = vec![0_u64; (length as usize).div_ceil(8).max(2)];
        let bytes = size_of_val(held.as_slice()) as u32;
        let list = held.as_mut_ptr().cast::<TOKEN_PRIVILEGES>();
        GetTokenInformation(
            token,
            TokenPrivileges,
            Some(list.cast()),
            bytes,
            &mut length,
        )?;
        let count = (*list).PrivilegeCount as usize;
        let first = (&raw mut (*list).Privileges).cast::<LUID_AND_ATTRIBUTES>();
        for entry in std::slice::from_raw_parts_mut(first, count) {
            if entry.Luid != keep {
                entry.Attributes = SE_PRIVILEGE_REMOVED;
            }
        }
        AdjustTokenPrivileges(token, false, Some(list), 0, None, None)?;
    }
    Ok(())
}

pub fn terminate() {
    // SAFETY: Ends this process; nothing runs after it.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 0) };
}

pub fn take_pipes() -> io::Result<(File, File)> {
    Ok((take(STD_INPUT_HANDLE)?, take(STD_OUTPUT_HANDLE)?))
}

fn take(which: STD_HANDLE) -> io::Result<File> {
    // SAFETY: Runs before anything else in the process, so nothing else uses the handle. It is
    // closed by its new owner; the copy cannot be inherited by programs that an extension
    // starts, which would keep the pipe open.
    unsafe {
        let handle = GetStdHandle(which)?;
        SetStdHandle(which, HANDLE::default())?;
        if handle.is_invalid() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let inherited = OwnedHandle::from_raw_handle(handle.0);
        Ok(inherited.try_clone()?.into())
    }
}

/// Wakes the main thread, which handles window messages while it waits.
pub struct Signal(OwnedHandle);

impl Signal {
    pub fn new() -> io::Result<Self> {
        // SAFETY: The new handle has no other owner.
        unsafe {
            let event = CreateEventW(None, false, false, None)?;
            Ok(Self(OwnedHandle::from_raw_handle(event.0)))
        }
    }

    pub fn set(&self) {
        // SAFETY: The handle is open as long as `self`.
        let _ = unsafe { SetEvent(HANDLE(self.0.as_raw_handle())) };
    }

    pub fn receive<T>(&self, from: &Receiver<T>) -> Option<T> {
        loop {
            match from.try_recv() {
                Ok(message) => return Some(message),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => {}
            }
            let mut message = MSG::default();
            // SAFETY: The handle is open as long as `self`; `message` lives through each call.
            unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&[HANDLE(self.0.as_raw_handle())]),
                    INFINITE,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}
