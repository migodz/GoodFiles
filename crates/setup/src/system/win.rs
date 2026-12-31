//! Small pieces that several calls to Windows need.

use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, RPC_E_CHANGED_MODE, WAIT_FAILED, WAIT_OBJECT_0};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};
use windows::Win32::UI::Shell::{KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath};
use windows::core::{GUID, PWSTR};

/// Where Windows keeps this folder. It may not exist.
pub fn known_folder(id: &GUID) -> io::Result<PathBuf> {
    // SAFETY: `id` lives until the call returns, and the text is taken over below.
    let text = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) }?;
    Ok(PathBuf::from(take_text(text)))
}

/// Copies a text that Windows has allocated for the caller, and frees it.
pub fn take_text(text: PWSTR) -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;
    // SAFETY: The callers pass a terminated text from a successful call, used nowhere else.
    unsafe {
        let copy = std::ffi::OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

/// Call it first of all. Windows otherwise looks for every library in the folder of the program,
/// and the one for downloads may have any. The build does the same for those that Windows loads
/// before the program begins.
pub fn only_system_libraries() -> io::Result<()> {
    // SAFETY: A plain call.
    Ok(unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) }?)
}

/// COM on this thread, until dropped. A thread that already uses it in another way keeps it.
pub struct Com(bool);

impl Com {
    pub fn new() -> io::Result<Self> {
        // SAFETY: Balanced in `drop`, on the same thread since the value cannot leave it.
        let result =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        result.ok()?;
        Ok(Self(true))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Ends what `new` began.
            unsafe { CoUninitialize() };
        }
    }
}

/// Closes the handle when dropped.
pub fn own(handle: HANDLE) -> OwnedHandle {
    // SAFETY: The callers pass a handle that a successful call has just given them.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

pub fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// Waits for one of the processes or events and returns its position, or `None` when the time
/// has passed.
pub fn wait(handles: &[BorrowedHandle], patience: Option<Duration>) -> io::Result<Option<usize>> {
    let handles: Vec<_> = handles
        .iter()
        .map(|handle| HANDLE(handle.as_raw_handle()))
        .collect();
    let time = patience.map_or(INFINITE, |time| {
        u32::try_from(time.as_millis()).unwrap_or(INFINITE)
    });
    // SAFETY: The handles are open as long as their owners, which are borrowed.
    let result = unsafe { WaitForMultipleObjects(&handles, false, time) };
    if result == WAIT_FAILED {
        return Err(io::Error::last_os_error());
    }
    let position = (result.0.wrapping_sub(WAIT_OBJECT_0.0)) as usize;
    Ok((position < handles.len()).then_some(position))
}

/// Tries again while the time lasts: programs that have just ended, and virus scanners, hold
/// files for a moment.
pub fn patiently<T>(
    patience: Duration,
    mut attempt: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    let since = Instant::now();
    loop {
        match attempt() {
            Err(error) if is_passing(&error) && since.elapsed() < patience => {
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

fn is_passing(error: &io::Error) -> bool {
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    const DIR_NOT_EMPTY: i32 = 145;
    const USER_MAPPED_FILE: i32 = 1224;
    // Calls through the `windows` crate give the same numbers as an HRESULT.
    let code = error.raw_os_error().map(|code| match code as u32 >> 16 {
        0x8007 => code & 0xffff,
        _ => code,
    });
    matches!(
        code,
        Some(ACCESS_DENIED | SHARING_VIOLATION | LOCK_VIOLATION | DIR_NOT_EMPTY | USER_MAPPED_FILE)
    )
}

/// A new, empty folder for temporary files. That it is new matters: Windows looks for the
/// libraries of a program in its folder first, and nobody can have put any there.
pub fn new_temporary_folder(prefix: &str) -> io::Result<PathBuf> {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let name = format!("{prefix}{}-{:x}", std::process::id(), time.as_nanos());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir(&folder)?;
    Ok(folder)
}
