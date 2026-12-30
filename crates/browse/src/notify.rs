//! Reports of Windows about changes in folders.

use crate::changes::Changes;

#[cfg(windows)]
pub use system::watch;

#[cfg(windows)]
mod system {
    use crate::lock;
    use crate::read::os_error;
    use crate::watch::Listener;
    use std::ffi::c_void;
    use std::fs::File;
    use std::io::{ErrorKind, Result};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::Path;
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEQUERYREMOVE,
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED, CM_NOTIFY_ACTION_DEVICEREMOVECOMPLETE,
        CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_0, CM_NOTIFY_FILTER_0_1,
        CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE, CM_Register_Notification, CM_Unregister_Notification,
        CR_SUCCESS, HCMNOTIFICATION,
    };
    use windows::Win32::Foundation::{
        ERROR_NOTIFY_ENUM_DIR, ERROR_SUCCESS, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
        FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_CREATION, FILE_NOTIFY_CHANGE_DIR_NAME,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        ReadDirectoryChangesW,
    };
    use windows::Win32::System::IO::{
        CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED,
    };

    /// Units of four bytes, 64 KB in all; network drives do not take more.
    const BUFFER: usize = 16 * 1024;
    /// Time that a drive has for its removal after everybody has agreed to it.
    const REMOVAL: Duration = Duration::from_secs(3);

    struct Watched {
        /// Closed when the reports are no longer wanted or the drive is to be removed.
        folder: Mutex<Option<File>>,
        listener: Listener,
    }

    /// What Windows works on until it has something to report.
    #[repr(C)]
    struct Request {
        /// First, so that its address is the one of the request.
        overlapped: OVERLAPPED,
        buffer: Vec<u32>,
        /// See [`super::records`].
        old: Option<Vec<u16>>,
        watched: Arc<Watched>,
    }

    struct Watch {
        watched: Arc<Watched>,
        /// Tells when the drive is to be ejected.
        removal: Option<HCMNOTIFICATION>,
    }

    // SAFETY: the notification is only passed to `CM_Unregister_Notification`, which can be
    // called on any thread.
    unsafe impl Send for Watch {}

    impl Drop for Watch {
        fn drop(&mut self) {
            if let Some(removal) = self.removal.take() {
                // Waits for `on_removal`, which therefore finds `watched`.
                // SAFETY: registered in `watch` and not used again.
                let _ = unsafe { CM_Unregister_Notification(removal) };
            }
            self.watched.close();
        }
    }

    impl Watched {
        /// The request that Windows works on ends then.
        fn close(&self) {
            let folder = lock(&self.folder).take();
            drop(folder);
        }

        fn lost(&self) {
            self.close();
            self.listener.tell(|changes| changes.lost = true);
        }
    }

    pub fn watch(path: &Path, listener: Listener) -> Result<Box<dyn Send>> {
        let port = port().ok_or(ErrorKind::OutOfMemory)?;
        // Others can rename and delete the folder meanwhile, like with every file that
        // `OpenOptions` opens.
        let folder = std::fs::OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OVERLAPPED.0)
            .open(path)?;
        let handle = HANDLE(folder.as_raw_handle());
        // SAFETY: both handles are open; the port stays so until the process ends.
        unsafe { CreateIoCompletionPort(handle, Some(port), 0, 0) }.map_err(|e| os_error(&e))?;
        let watched = Arc::new(Watched {
            folder: Mutex::new(Some(folder)),
            listener,
        });
        let mut watch = Watch {
            watched: watched.clone(),
            removal: None,
        };
        ask(Box::new(Request {
            overlapped: OVERLAPPED::default(),
            buffer: vec![0; BUFFER],
            old: None,
            watched: watched.clone(),
        }))?;
        let filter = CM_NOTIFY_FILTER {
            cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE,
            u: CM_NOTIFY_FILTER_0 {
                DeviceHandle: CM_NOTIFY_FILTER_0_1 { hTarget: handle },
            },
            ..CM_NOTIFY_FILTER::default()
        };
        let mut removal = HCMNOTIFICATION::default();
        let context = Arc::as_ptr(&watched).cast();
        // SAFETY: `watch` keeps what the context points to until it has ended the
        // notification. A handle that was closed meanwhile is refused.
        let result = unsafe {
            CM_Register_Notification(&filter, Some(context), Some(on_removal), &mut removal)
        };
        // Network drives have nothing like it.
        watch.removal = (result == CR_SUCCESS).then_some(removal);
        Ok(Box::new(watch))
    }

    /// Asks for the next reports.
    fn ask(mut request: Box<Request>) -> Result<()> {
        const WHAT: u32 = FILE_NOTIFY_CHANGE_FILE_NAME.0
            | FILE_NOTIFY_CHANGE_DIR_NAME.0
            | FILE_NOTIFY_CHANGE_ATTRIBUTES.0
            | FILE_NOTIFY_CHANGE_SIZE.0
            | FILE_NOTIFY_CHANGE_LAST_WRITE.0
            | FILE_NOTIFY_CHANGE_CREATION.0;
        let watched = request.watched.clone();
        // Locked until Windows has the request, so that the handle is not closed before.
        let folder = lock(&watched.folder);
        let Some(folder) = &*folder else {
            return Ok(());
        };
        request.overlapped = OVERLAPPED::default();
        let buffer = request.buffer.as_mut_ptr();
        let request = Box::into_raw(request);
        // SAFETY: the handle is open. The buffer is as long as said, and like the request it
        // is not touched before Windows gives the request back through the port, see `serve`.
        let asked = unsafe {
            ReadDirectoryChangesW(
                HANDLE(folder.as_raw_handle()),
                buffer.cast(),
                (BUFFER * 4) as u32,
                false,
                windows::Win32::Storage::FileSystem::FILE_NOTIFY_CHANGE(WHAT),
                None,
                Some(request.cast()),
                None,
            )
        };
        asked.map_err(|error| {
            // SAFETY: from `Box::into_raw` above, and Windows has not taken it.
            drop(unsafe { Box::from_raw(request) });
            os_error(&error)
        })
    }

    /// Where Windows returns requests. One thread for all folders waits there, from the first
    /// folder until the process ends.
    fn port() -> Option<HANDLE> {
        static PORT: OnceLock<Option<usize>> = OnceLock::new();
        let port = PORT.get_or_init(|| {
            // SAFETY: makes a new port that belongs to no file.
            let port = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) };
            let port = port.ok()?.0 as usize;
            let thread = std::thread::Builder::new().name("browse-watch".into());
            thread.spawn(move || serve(HANDLE(port as _))).ok()?;
            Some(port)
        });
        port.map(|port| HANDLE(port as _))
    }

    fn serve(port: HANDLE) {
        loop {
            let (mut bytes, mut key) = (0, 0);
            let mut overlapped: *mut OVERLAPPED = std::ptr::null_mut();
            // SAFETY: the port is open, and all pointers are valid during the call.
            let result = unsafe {
                GetQueuedCompletionStatus(port, &mut bytes, &mut key, &mut overlapped, u32::MAX)
            };
            if overlapped.is_null() {
                // Only when the port itself does not work.
                return;
            }
            // SAFETY: only `ask` gives requests to Windows, made by `Box::into_raw`, and each
            // comes back once.
            let request = unsafe { Box::from_raw(overlapped.cast::<Request>()) };
            // Too many changes at once is no reason to end.
            let result = result.or_else(|error| {
                let too_many = error == ERROR_NOTIFY_ENUM_DIR.into();
                bytes = 0;
                if too_many { Ok(()) } else { Err(error) }
            });
            let _ = catch_unwind(AssertUnwindSafe(|| {
                returned(request, bytes as usize, result.is_ok());
            }));
        }
    }

    /// Passes on what a request brought, and asks for more.
    fn returned(mut request: Box<Request>, bytes: usize, good: bool) {
        let watched = request.watched.clone();
        if lock(&watched.folder).is_none() {
            return;
        }
        if !good {
            watched.lost();
            return;
        }
        let Request { buffer, old, .. } = &mut *request;
        // SAFETY: plain numbers inside the buffer, all of them initialised.
        let reports = unsafe {
            std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), bytes.min(BUFFER * 4))
        };
        watched.listener.tell(|changes| {
            if reports.is_empty() {
                // There was more than the buffer holds.
                *old = None;
                changes.read_all();
            } else {
                super::records(reports, old, changes);
            }
        });
        if ask(request).is_err() {
            watched.lost();
        }
    }

    /// Lets go of the folder when its drive is to be ejected; an open folder would prevent
    /// that.
    unsafe extern "system" fn on_removal(
        _: HCMNOTIFICATION,
        context: *const c_void,
        action: CM_NOTIFY_ACTION,
        _: *const CM_NOTIFY_EVENT_DATA,
        _: u32,
    ) -> u32 {
        // SAFETY: the context from `watch`, which outlives the notification, see there.
        let watched = unsafe { &*context.cast::<Watched>() };
        let not_before = match action {
            CM_NOTIFY_ACTION_DEVICEQUERYREMOVE => {
                watched.close();
                Some(Instant::now() + REMOVAL)
            }
            CM_NOTIFY_ACTION_DEVICEQUERYREMOVEFAILED | CM_NOTIFY_ACTION_DEVICEREMOVECOMPLETE => {
                None
            }
            _ => return ERROR_SUCCESS.0,
        };
        watched.listener.tell(|changes| {
            changes.lost = true;
            changes.not_before = not_before;
        });
        ERROR_SUCCESS.0
    }
}

/// Reads a chain of `FILE_NOTIFY_INFORMATION`. The two halves of a renaming can be in
/// different buffers; `old` keeps the first one until then.
fn records(buffer: &[u8], old: &mut Option<Vec<u16>>, changes: &mut Changes) {
    const NAME: usize = 12;
    const RENAMED_OLD_NAME: u32 = 4;
    const RENAMED_NEW_NAME: u32 = 5;
    let mut name: Vec<u16> = vec![];
    let mut rest = buffer;
    while rest.len() >= NAME {
        let u32_at = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| rest[at + i]));
        let end = NAME + u32_at(8) as usize;
        let (units, _) = rest.get(NAME..end).unwrap_or(&[]).as_chunks::<2>();
        name.clear();
        name.extend(units.iter().map(|unit| u16::from_le_bytes(*unit)));
        match (u32_at(4), old.take()) {
            (RENAMED_NEW_NAME, Some(from)) => changes.rename(&from, &name),
            (action, before) => {
                if let Some(before) = before {
                    changes.touch(&before);
                }
                if action == RENAMED_OLD_NAME {
                    *old = Some(name.clone());
                } else {
                    changes.touch(&name);
                }
            }
        }
        rest = match u32_at(0) as usize {
            0 => &[],
            next => rest.get(next..).unwrap_or(&[]),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// Actions: 1 added, 2 removed, 3 modified, 4 old name, 5 new name.
    fn buffer(records: &[(u32, &str)]) -> Vec<u8> {
        let mut bytes = vec![];
        for (i, (action, name)) in records.iter().enumerate() {
            let name: Vec<u8> = units(name).iter().flat_map(|u| u.to_le_bytes()).collect();
            let length = (12 + name.len()).next_multiple_of(4);
            let next = if i + 1 < records.len() { length } else { 0 };
            for word in [next as u32, *action, name.len() as u32] {
                bytes.extend(word.to_le_bytes());
            }
            bytes.extend(&name);
            bytes.resize(bytes.len().next_multiple_of(4), 0);
        }
        // Left over from an earlier report.
        bytes.resize(bytes.len() + 64, 1);
        bytes
    }

    #[test]
    fn reports_of_windows_are_merged_by_name() {
        let mut changes = Changes::default();
        let mut old = None;
        let first = [(1, "新建.txt"), (3, "新建.txt"), (2, "b"), (4, "旧")];
        records(&buffer(&first), &mut old, &mut changes);
        assert_eq!(changes.names, ["新建.txt", "b"].map(units).into());
        // The other half of the renaming, and one whose other half never comes.
        let second = [(5, "新"), (4, "x"), (3, "y")];
        records(&buffer(&second), &mut old, &mut changes);
        let renames: Vec<_> = changes.renames.iter().collect();
        assert_eq!(renames, [(&units("旧")[..], &units("新")[..])]);
        let expected = ["新建.txt", "b", "旧", "新", "x", "y"];
        assert_eq!(changes.names, expected.map(units).into());
        assert_eq!(old, None);
    }
}
