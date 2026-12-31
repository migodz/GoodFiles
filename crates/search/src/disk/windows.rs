use super::{Change, Changes, Work, exact};
use crate::store::flags;
use gf_contracts::path_text;
use std::ffi::OsString;
use std::fs::Metadata;
use std::io::{Error, Result};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Foundation::{ERROR_NOTIFY_ENUM_DIR, FILETIME, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, BusType1394, BusTypeMmc, BusTypeSd, BusTypeUsb, CreateFileW,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES,
    FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE, FILE_NOTIFY_CHANGE_ATTRIBUTES,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW,
    GetFileInformationByHandle, GetLogicalDrives, GetVolumeInformationW, OPEN_EXISTING,
    ReadDirectoryChangesW, STORAGE_BUS_TYPE,
};
use windows::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, GetCurrentThread, GetProcessTimes,
    GetSystemTimes, INFINITE, SetEvent, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
    THREAD_PRIORITY_BELOW_NORMAL, WaitForMultipleObjects,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::PCWSTR;

/// Reports the changes below a folder until it is dropped.
pub struct Watch {
    stop: Arc<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

fn handle(owned: &OwnedHandle) -> HANDLE {
    HANDLE(owned.as_raw_handle())
}

fn wide(text: &Path) -> Vec<u16> {
    text.as_os_str().encode_wide().chain([0]).collect()
}

fn open(path: &Path, access: u32, flags: FILE_FLAGS_AND_ATTRIBUTES) -> Result<OwnedHandle> {
    let path = wide(path);
    // SAFETY: the path ends with a zero and lives until the call returns; the handle is new
    // and belongs to nobody else.
    unsafe {
        let handle = CreateFileW(
            PCWSTR(path.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            flags,
            None,
        )?;
        Ok(OwnedHandle::from_raw_handle(handle.0))
    }
}

fn event() -> Result<OwnedHandle> {
    // SAFETY: the handle is new and belongs to nobody else.
    unsafe {
        let handle = CreateEventW(None, true, false, None)?;
        Ok(OwnedHandle::from_raw_handle(handle.0))
    }
}

impl Watch {
    /// Changes that happen after this returns are reported, from another thread.
    pub fn start(folder: &str, changed: impl FnMut(Change) + Send + 'static) -> Result<Self> {
        let folder = open(
            &exact(folder),
            FILE_LIST_DIRECTORY.0,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
        )?;
        let (done, stop) = (event()?, Arc::new(event()?));
        let (ready, started) = sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("search-watch".into())
            .spawn({
                let stop = stop.clone();
                move || watch(&folder, &done, &stop, &ready, changed)
            })?;
        let watch = Self {
            stop,
            thread: Some(thread),
        };
        started
            .recv()
            .unwrap_or_else(|_| Err(Error::other("the watch ended")))?;
        Ok(watch)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the event lives as long as `self`.
        let _ = unsafe { SetEvent(handle(&self.stop)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Runs until `stop` is set or the folder cannot be watched any more.
fn watch(
    folder: &OwnedHandle,
    done: &OwnedHandle,
    stop: &OwnedHandle,
    ready: &SyncSender<Result<()>>,
    mut changed: impl FnMut(Change),
) {
    const WHAT: FILE_NOTIFY_CHANGE = FILE_NOTIFY_CHANGE(
        FILE_NOTIFY_CHANGE_FILE_NAME.0
            | FILE_NOTIFY_CHANGE_DIR_NAME.0
            | FILE_NOTIFY_CHANGE_ATTRIBUTES.0
            | FILE_NOTIFY_CHANGE_SIZE.0
            | FILE_NOTIFY_CHANGE_LAST_WRITE.0,
    );
    // Windows keeps the changes between two calls in a buffer of the same size.
    let mut buffer = vec![0_u32; 1 << 16];
    let bytes = (buffer.len() * 4) as u32;
    let mut changes = Changes::default();
    let mut started = false;
    loop {
        let mut overlapped = OVERLAPPED {
            hEvent: handle(done),
            ..Default::default()
        };
        // SAFETY: the buffer and `overlapped` stay in place until the call has ended: below,
        // every way out waits for that first.
        let asked = unsafe {
            ReadDirectoryChangesW(
                handle(folder),
                buffer.as_mut_ptr().cast(),
                bytes,
                true,
                WHAT,
                None,
                Some(&mut overlapped),
                None,
            )
        };
        if !started {
            started = true;
            let failed = asked.is_err();
            let _ = ready.send(asked.map_err(Error::from));
            if failed {
                return;
            }
        } else if let Err(error) = asked {
            if error.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() {
                changed(Change::Lost);
                continue;
            }
            changed(Change::Ended);
            return;
        }
        // SAFETY: both events are open.
        let woken =
            unsafe { WaitForMultipleObjects(&[handle(stop), handle(done)], false, INFINITE) };
        let stopped = woken == WAIT_OBJECT_0;
        let mut length = 0;
        // SAFETY: `overlapped` belongs to the call that began above. Waiting ends, because the
        // call either has ended or is cancelled.
        let result = unsafe {
            if stopped {
                let _ = CancelIoEx(handle(folder), Some(&overlapped));
            }
            GetOverlappedResult(handle(folder), &overlapped, &mut length, true)
        };
        if stopped {
            return;
        }
        match result {
            Ok(()) if length > 0 => {
                // SAFETY: Windows has written this many bytes to the buffer, and the call has
                // ended.
                let bytes = unsafe {
                    std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), length as usize)
                };
                changes.read(bytes, &mut changed);
            }
            Ok(()) => changed(Change::Lost),
            Err(error) if error.code() == ERROR_NOTIFY_ENUM_DIR.to_hresult() => {
                changed(Change::Lost);
            }
            Err(_) => {
                changed(Change::Ended);
                return;
            }
        }
    }
}

/// Whether changes are reported without disadvantages. Watching a drive that can be removed
/// would keep the user from doing so, and not every server reports changes.
pub fn can_watch(path: &str) -> bool {
    const FIXED: u32 = 3;
    drive_type(path) == Some(FIXED) && !path.get(..2).is_some_and(is_external)
}

/// Whether a folder is on another computer.
pub fn is_remote(path: &str) -> bool {
    const REMOTE: u32 = 4;
    path.starts_with(r"\\") || drive_type(path) == Some(REMOTE)
}

/// Windows knows it without asking the drive. `None` for a path without a letter.
fn drive_type(path: &str) -> Option<u32> {
    let root = path.get(..2).filter(|root| root.ends_with(':'))?;
    let wide = wide(Path::new(&format!("{root}\\")));
    // SAFETY: the path ends with a zero and lives until the call returns.
    Some(unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) })
}

/// Whether the drive is connected in a way that lets the user remove it.
fn is_external(drive: &str) -> bool {
    let Ok(device) = open(
        Path::new(&format!(r"\\.\{drive}")),
        0,
        FILE_FLAGS_AND_ATTRIBUTES(0),
    ) else {
        return false;
    };
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let mut found = STORAGE_DEVICE_DESCRIPTOR::default();
    let mut length = 0;
    // SAFETY: both structures live until the call returns and have the sizes given. The answer
    // may be longer; Windows cuts it off.
    let answered = unsafe {
        DeviceIoControl(
            handle(&device),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast()),
            size_of_val(&query) as u32,
            Some((&raw mut found).cast()),
            size_of_val(&found) as u32,
            Some(&mut length),
            None,
        )
    };
    const EXTERNAL: [STORAGE_BUS_TYPE; 4] = [BusTypeUsb, BusType1394, BusTypeSd, BusTypeMmc];
    answered.is_ok() && EXTERNAL.contains(&found.BusType)
}

/// The drives that are built in. Those that applications add for online storage have other file
/// systems, and reading them would load the list of all files.
pub fn default_folders() -> Vec<String> {
    // SAFETY: takes nothing.
    let drives = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| drives & 1 << bit != 0)
        .map(|(_, letter)| format!("{letter}:\\"))
        .filter(|drive| can_watch(drive))
        .filter(|drive| ["NTFS", "ReFS"].contains(&&*file_system(drive)))
        .collect()
}

fn file_system(drive: &str) -> String {
    let drive = wide(Path::new(drive));
    let mut name = [0; 32];
    // SAFETY: the path ends with a zero; it and the buffer live until the call returns.
    let _ = unsafe {
        GetVolumeInformationW(
            PCWSTR(drive.as_ptr()),
            None,
            None,
            None,
            None,
            Some(&mut name),
        )
    };
    let end = name.iter().position(|&unit| unit == 0).unwrap_or(0);
    String::from_utf16_lossy(&name[..end])
}

/// Another folder with the same path has another one.
pub fn identity(path: &str) -> Option<(u64, u64)> {
    let folder = open(&exact(path), 0, FILE_FLAG_BACKUP_SEMANTICS).ok()?;
    let mut found = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open, and the structure lives until the call returns.
    unsafe { GetFileInformationByHandle(handle(&folder), &mut found) }.ok()?;
    let index = u64::from(found.nFileIndexHigh) << 32 | u64::from(found.nFileIndexLow);
    Some((u64::from(found.dwVolumeSerialNumber), index))
}

/// For how long there was no key and no movement of the mouse, if a window of the application is
/// in front.
pub fn idle_in_front() -> Option<Duration> {
    let mut process = 0;
    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `process` and the structure, which tells its size, live until the calls return. No
    // window in front is an invalid handle, which the second call allows.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
        if process != GetCurrentProcessId() || !GetLastInputInfo(&mut last).as_bool() {
            return None;
        }
        // Both start again at zero after 49 days. Input that a program makes can have a time that
        // is still to come.
        let idle = GetTickCount().wrapping_sub(last.dwTime);
        let idle = if idle > i32::MAX as u32 { 0 } else { idle };
        Some(Duration::from_millis(idle.into()))
    }
}

/// What the processors have done.
pub fn work() -> Option<Work> {
    let mut times = [FILETIME::default(); 7];
    let [idle, kernel, user, own_kernel, own_user, created, ended] = &mut times;
    // SAFETY: the structures live until the calls return, and the handle needs no closing.
    unsafe {
        GetSystemTimes(Some(idle), Some(kernel), Some(user)).ok()?;
        GetProcessTimes(GetCurrentProcess(), created, ended, own_kernel, own_user).ok()?;
    }
    let steps =
        times.map(|time| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime));
    let [idle, kernel, user, own_kernel, own_user, ..] = steps;
    // The time without work counts as work of the system.
    let possible = kernel + user;
    let others = possible.saturating_sub(idle + own_kernel + own_user);
    // In steps of 100 ns.
    let time = |steps: u64| Duration::from_micros(steps / 10);
    Some(Work {
        possible: time(possible),
        others: time(others),
    })
}

pub fn on_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the structure lives until the call returns.
    let known = unsafe { GetSystemPowerStatus(&mut status) };
    known.is_ok() && status.ACLineStatus == 0
}

/// Lets everything else go first. In the background also the disk is left to others.
pub fn work_quietly(background: bool) {
    let priority = if background {
        THREAD_MODE_BACKGROUND_BEGIN
    } else {
        THREAD_PRIORITY_BELOW_NORMAL
    };
    // SAFETY: changes only the thread that asks.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), priority) };
}

/// Whether it is a folder, and its `store::flags`.
pub fn properties(metadata: &Metadata, _name: &str) -> (bool, u8) {
    const DIRECTORY: u32 = 0x10;
    let attributes = metadata.file_attributes();
    let flag = |bit: u32, flag: u8| if attributes & bit != 0 { flag } else { 0 };
    let own = flag(0x2, flags::HIDDEN) | flag(0x4, flags::SYSTEM);
    (attributes & DIRECTORY != 0, own)
}

pub fn text(units: &[u16]) -> String {
    path_text(OsString::from_wide(units))
}
