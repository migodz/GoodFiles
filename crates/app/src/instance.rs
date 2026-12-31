//! One copy of the application runs for each data folder. Later starts hand over what they
//! were asked for and end.

use crate::args::Request;
use crate::window::DISPATCHER_CLASS;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM,
    WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COPYDATA,
};
use windows::core::HSTRING;

/// Marks our data in `WM_COPYDATA`; other applications send that message as well.
const FORMAT: usize = 0x4746_0001;
/// Longer than any command line.
const MAX_BYTES: u32 = 256 * 1024;
/// A copy that is starting or ending answers within this time.
const PATIENCE: Duration = Duration::from_secs(10);

/// Held by the copy that runs.
pub struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: our own handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The same for all copies that use this data folder, and only for them.
pub fn name() -> String {
    let folder = gf_runtime::data_folder();
    let folder = std::path::absolute(&folder).unwrap_or(folder);
    format!(
        "GoodFiles.{:016x}",
        hash(&folder.to_string_lossy().to_lowercase())
    )
}

/// FNV-1a. All versions must find each other, and the one of the standard library may change.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// `None` when another copy has taken the request over. `Some(None)` when that one does not
/// answer: this one can run beside it, but must leave `windows.json` alone. After `--quit` the
/// other copy has ended, so that its files can be replaced, or it is `Some(None)`.
pub fn claim(request: &Request) -> Option<Option<Instance>> {
    let name = HSTRING::from(name());
    let start = Instant::now();
    let mut told = false;
    loop {
        if let Some(instance) = take(&name) {
            return Some(Some(instance));
        }
        // SAFETY: both texts live until the call returns.
        let other = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, DISPATCHER_CLASS, &name) };
        if !told && other.is_ok_and(|other| hand_over(other, request)) {
            if !request.quit {
                return None;
            }
            told = true;
        }
        if start.elapsed() > PATIENCE {
            return Some(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn take(name: &HSTRING) -> Option<Instance> {
    // SAFETY: the name lives until the call returns; the error is read right after it.
    let (created, error) = unsafe { (CreateMutexW(None, false, name), GetLastError()) };
    // Dropping the handle lets go of it, so that a copy which waits does not count as one.
    let instance = Instance(created.ok()?);
    // Access is denied when the other copy runs as administrator.
    (error != ERROR_ALREADY_EXISTS && error != ERROR_ACCESS_DENIED).then_some(instance)
}

fn hand_over(other: HWND, request: &Request) -> bool {
    let Ok(bytes) = serde_json::to_vec(request) else {
        return false;
    };
    let data = COPYDATASTRUCT {
        dwData: FORMAT,
        cbData: bytes.len() as u32,
        lpData: bytes.as_ptr().cast_mut().cast(),
    };
    let mut accepted = 0;
    // SAFETY: the data lives until the call returns, and the receiver only reads it.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(other, Some(&mut process));
        // The person started this process, so it may let the other one come to the front.
        let _ = AllowSetForegroundWindow(process);
        SendMessageTimeoutW(
            other,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&raw const data) as isize),
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut accepted),
        );
    }
    accepted == 1
}

/// Reads a request from another copy. Answer the message with 1 when there is one.
///
/// # Safety
/// `l` must be the parameter of a `WM_COPYDATA` message that is being handled.
pub unsafe fn received(l: LPARAM) -> Option<Request> {
    // SAFETY: the parameter points at this structure for this message.
    let data = unsafe { (l.0 as *const COPYDATASTRUCT).as_ref() }?;
    if data.dwData != FORMAT || data.lpData.is_null() || data.cbData > MAX_BYTES {
        return None;
    }
    // SAFETY: Windows has copied that many bytes into this process.
    let bytes = unsafe { std::slice::from_raw_parts(data.lpData.cast(), data.cbData as usize) };
    serde_json::from_slice(bytes).ok()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::args::Location;

    /// The parameter of a message that hands over this request.
    pub fn handing_over<T>(request: &Request, handle: impl FnOnce(LPARAM) -> T) -> T {
        let mut bytes = serde_json::to_vec(request).unwrap();
        let data = COPYDATASTRUCT {
            dwData: FORMAT,
            cbData: bytes.len() as u32,
            lpData: bytes.as_mut_ptr().cast(),
        };
        handle(LPARAM((&raw const data) as isize))
    }

    /// As when another copy runs.
    pub fn held() -> Instance {
        take(&HSTRING::from(name())).unwrap()
    }

    #[test]
    fn the_name_stays_the_same_in_later_versions() {
        // Known values of FNV-1a.
        assert_eq!(hash(""), 0xCBF2_9CE4_8422_2325);
        assert_eq!(hash("a"), 0xAF63_DC4C_8601_EC8C);
    }

    #[test]
    fn only_one_copy_holds_the_name() {
        let name = HSTRING::from(format!("GoodFiles.Test.{}", std::process::id()));
        let first = take(&name).unwrap();
        assert!(take(&name).is_none());
        // Asking does not keep the name in use.
        drop(first);
        assert!(take(&name).is_some());
    }

    #[test]
    fn data_of_other_applications_is_ignored() {
        let request = Request {
            locations: vec![Location {
                path: Some("D:\\工作".into()),
                select: Vec::new(),
            }],
            ..Request::default()
        };
        let mut bytes = serde_json::to_vec(&request).unwrap();
        let read = |format: usize, bytes: &mut [u8]| {
            let data = COPYDATASTRUCT {
                dwData: format,
                cbData: bytes.len() as u32,
                lpData: bytes.as_mut_ptr().cast(),
            };
            // SAFETY: the data is live and has the size it says.
            unsafe { received(LPARAM((&raw const data) as isize)) }
        };
        assert_eq!(read(FORMAT, &mut bytes), Some(request));
        assert_eq!(read(1, &mut bytes), None);
        assert_eq!(read(FORMAT, &mut b"{".to_vec()), None);
        // Longer than any request.
        let mut request = bytes.clone();
        request.resize(MAX_BYTES as usize, b' ');
        assert!(read(FORMAT, &mut request).is_some());
        request.push(b' ');
        assert_eq!(read(FORMAT, &mut request), None);
    }
}
