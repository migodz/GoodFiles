//! Waits until Windows reports that places have changed. Nothing is asked for regularly.

use super::super::{Change, Changed};
use crate::win::Com;
use crate::win::registry::Key;
use std::cell::RefCell;
use std::rc::Rc;
use windows::Win32::Foundation::{
    HANDLE, HWND, LPARAM, LRESULT, NO_ERROR, WAIT_FAILED, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::NetworkManagement::IpHelper::{
    MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW, NotifyUnicastIpAddressChange,
};
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::{CreateEventW, INFINITE};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    SHCNE_CREATE, SHCNE_DELETE, SHCNE_DRIVEADD, SHCNE_DRIVEREMOVED, SHCNE_FREESPACE, SHCNE_ID,
    SHCNE_MEDIAINSERTED, SHCNE_MEDIAREMOVED, SHCNE_NETSHARE, SHCNE_NETUNSHARE, SHCNE_RENAMEFOLDER,
    SHCNE_RENAMEITEM, SHCNE_SERVERDISCONNECT, SHCNE_UPDATEDIR, SHCNRF_InterruptLevel,
    SHCNRF_NewDelivery, SHCNRF_ShellLevel, SHChangeDWORDAsIDList, SHChangeNotification_Lock,
    SHChangeNotification_Unlock, SHChangeNotifyEntry, SHChangeNotifyRegister, SHGetPathFromIDListW,
    SHSimpleIDListFromPath,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, HWND_MESSAGE, KillTimer, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW,
    QS_ALLINPUT, RegisterClassW, SetTimer, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_TIMER,
    WNDCLASSW,
};
use windows::core::{HSTRING, PCWSTR, w};

/// Windows writes here where the folders of the user are.
pub const USER_FOLDERS: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";

/// A message of the shell.
const WM_CHANGE: u32 = WM_APP + 1;
/// This computer has got or lost an address.
const WM_NETWORK: u32 = WM_APP + 2;

/// Changes come in groups, and while files are copied the free space changes all the time.
const COLLECT_MS: u32 = 1000;

const CLASS: PCWSTR = w!("GoodFiles.Locations");

struct Listener {
    changed: Rc<Changed>,
    places: bool,
    /// Drives that are different.
    drives: u32,
}

thread_local! {
    static LISTENER: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

/// Listens for as long as the process lives. `folders` is a key of the user in the registry,
/// `libraries` the folder that holds them.
pub fn listen(folders: &str, libraries: Option<&str>, changed: Changed) {
    let _com = Com::start();
    LISTENER.set(Some(Listener {
        changed: Rc::new(changed),
        places: false,
        drives: 0,
    }));
    // SAFETY: the class and its window belong to this thread, which handles their messages
    // until the process ends.
    let window = unsafe {
        let class = WNDCLASSW {
            lpszClassName: CLASS,
            lpfnWndProc: Some(handle),
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    };
    let Ok(window) = window else { return };
    // Each of these is missed alone when it cannot be had.
    watch_drives(window);
    if let Some(libraries) = libraries {
        watch_libraries(window, libraries);
    }
    watch_network(window, false);
    let folders = Key::open(HKEY_CURRENT_USER, folders);
    // SAFETY: no pointers.
    let moved = unsafe { CreateEventW(None, false, false, None) };
    let moved = folders.as_ref().zip(moved.ok());
    let moved = moved.filter(|(key, event)| key.signal(*event));
    let events: Vec<HANDLE> = moved.iter().map(|(_, event)| *event).collect();
    loop {
        // SAFETY: the event is never closed.
        let woken = unsafe {
            MsgWaitForMultipleObjectsEx(Some(&events), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if woken == WAIT_FAILED {
            return;
        }
        if let Some((key, event)) = &moved
            && woken == WAIT_OBJECT_0
        {
            // Before the folders are read, so that no change is missed.
            key.signal(*event);
            collect(window, true, 0);
        }
        let mut message = MSG::default();
        // SAFETY: `message` outlives the calls.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }
}

/// For everything below `item`, or in the whole shell when it is null.
fn register(window: HWND, item: *const ITEMIDLIST, events: &[SHCNE_ID]) {
    let entry = SHChangeNotifyEntry {
        pidl: item.cast_mut(),
        fRecursive: true.into(),
    };
    let events = events
        .iter()
        .fold(0, |all, event| all | event.0.cast_signed());
    // SAFETY: the shell copies the entry.
    unsafe {
        SHChangeNotifyRegister(
            window,
            SHCNRF_ShellLevel | SHCNRF_InterruptLevel | SHCNRF_NewDelivery,
            events,
            WM_CHANGE,
            1,
            &entry,
        );
    }
}

fn watch_drives(window: HWND) {
    let events = [
        SHCNE_DRIVEADD,
        SHCNE_DRIVEREMOVED,
        SHCNE_MEDIAINSERTED,
        SHCNE_MEDIAREMOVED,
        SHCNE_NETSHARE,
        SHCNE_NETUNSHARE,
        SHCNE_SERVERDISCONNECT,
        SHCNE_FREESPACE,
        SHCNE_RENAMEFOLDER,
    ];
    register(window, std::ptr::null(), &events);
}

fn watch_libraries(window: HWND, folder: &str) {
    let events = [
        SHCNE_CREATE,
        SHCNE_DELETE,
        SHCNE_RENAMEITEM,
        SHCNE_UPDATEDIR,
    ];
    // SAFETY: made from the text alone, without a look at the folder, and released once.
    unsafe {
        let item = SHSimpleIDListFromPath(&HSTRING::from(folder));
        if !item.is_null() {
            register(window, item, &events);
            CoTaskMemFree(Some(item.cast()));
        }
    }
}

/// The shell does not tell when a server can be reached again. An address comes with a cable, a
/// wireless network and a VPN. `now` also reports the state at the start.
fn watch_network(window: HWND, now: bool) -> bool {
    let mut registration = HANDLE::default();
    // SAFETY: the callback gets the window as a number. It lives as long as the process.
    unsafe {
        let window = Some(window.0.cast_const());
        NotifyUnicastIpAddressChange(AF_UNSPEC, Some(network), window, now, &mut registration)
            == NO_ERROR
    }
}

unsafe extern "system" fn network(
    window: *const std::ffi::c_void,
    _: *const MIB_UNICASTIPADDRESS_ROW,
    _: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: from any thread; the window is only a number.
    let _ = unsafe {
        PostMessageW(
            Some(HWND(window.cast_mut())),
            WM_NETWORK,
            WPARAM(0),
            LPARAM(0),
        )
    };
}

/// Reports it together with what else comes soon.
fn collect(window: HWND, places: bool, drives: u32) {
    LISTENER.with_borrow_mut(|listener| {
        if let Some(listener) = listener {
            let first = !listener.places && listener.drives == 0;
            listener.places |= places;
            listener.drives |= drives;
            if first && (places || drives != 0) {
                // SAFETY: a timer of this thread's own window.
                unsafe { SetTimer(Some(window), 1, COLLECT_MS, None) };
            }
        }
    });
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_CHANGE => {
            // SAFETY: the shell passes the number of its message and of the sending process.
            let (places, drives) = unsafe { read(HANDLE(w.0 as *mut _), l.0 as u32) };
            collect(window, places, drives);
            LRESULT(0)
        }
        WM_NETWORK => {
            collect(window, true, 0);
            LRESULT(0)
        }
        WM_TIMER => {
            // SAFETY: as above.
            let _ = unsafe { KillTimer(Some(window), 1) };
            let collected = LISTENER.with_borrow_mut(|listener| {
                let listener = listener.as_mut()?;
                let found = (listener.places, listener.drives);
                (listener.places, listener.drives) = (false, 0);
                Some((listener.changed.clone(), found))
            });
            // Without the borrow, because calls of the shell can handle further messages.
            if let Some((changed, (places, drives))) = collected {
                if places {
                    changed(Change::Places);
                }
                if drives != 0 {
                    changed(Change::Drives(drives));
                }
            }
            LRESULT(0)
        }
        // SAFETY: forwards the arguments Windows passed.
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

/// Whether places came or went, and the drives that are different.
///
/// # Safety
/// The arguments are those of a message of `SHChangeNotifyRegister`.
unsafe fn read(change: HANDLE, process: u32) -> (bool, u32) {
    let mut items = std::ptr::null_mut();
    let mut event = 0;
    // SAFETY: the lock keeps the message in memory until it is given back. Nobody promises that
    // the pointers in it are aligned.
    unsafe {
        let lock = SHChangeNotification_Lock(change, process, Some(&mut items), Some(&mut event));
        if lock.is_invalid() {
            return (false, 0);
        }
        let item = match items.is_null() {
            true => std::ptr::null(),
            false => items.read_unaligned().cast_const(),
        };
        let found = meaning(SHCNE_ID(event.cast_unsigned()), item);
        let _ = SHChangeNotification_Unlock(lock);
        found
    }
}

/// What an event about `item` says, see [`read`].
///
/// # Safety
/// `item` is null or a complete list of the shell.
unsafe fn meaning(event: SHCNE_ID, item: *const ITEMIDLIST) -> (bool, u32) {
    // SAFETY: as the caller promises.
    let (drives, whole) = unsafe { drives_in(item) };
    match event {
        SHCNE_FREESPACE => (false, drives),
        // Any folder; a drive has got another name.
        SHCNE_RENAMEFOLDER => (false, if whole { drives } else { 0 }),
        // The disk in the drive is another one, also when it looks like a fixed one.
        _ => (true, drives),
    }
}

/// The drives, bit 0 for `A:`, that a message names, and whether it means them as a whole. That
/// is the path of a drive or, for free space, also a number for several (`SHCNF_DWORD`).
///
/// # Safety
/// `item` is null or a complete list of the shell.
unsafe fn drives_in(item: *const ITEMIDLIST) -> (u32, bool) {
    const NUMBERS: usize = std::mem::offset_of!(SHChangeDWORDAsIDList, cbZero);
    if item.is_null() {
        return (0, false);
    }
    let mut path = [0; 260];
    // SAFETY: a list begins with its size, which is read before anything behind it.
    unsafe {
        if usize::from(item.cast::<u16>().read_unaligned()) == NUMBERS {
            let numbers = item.cast::<SHChangeDWORDAsIDList>().read_unaligned();
            return (numbers.dwItem1, true);
        }
        if !SHGetPathFromIDListW(item, &mut path).as_bool() {
            return (0, false);
        }
    }
    match path {
        [letter, colon, _, end, ..] if colon == u16::from(b':') => {
            let letter = u8::try_from(letter).unwrap_or(0).to_ascii_uppercase();
            let bit = letter.checked_sub(b'A').filter(|bit| *bit < 26);
            (bit.map_or(0, |bit| 1 << bit), end == 0)
        }
        _ => (0, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reach;
    use crate::win::registry::Scratch;
    use std::time::{Duration, Instant};
    use windows::Win32::Storage::FileSystem::GetLogicalDrives;
    use windows::Win32::UI::Shell::{
        SHCNF_DWORD, SHCNF_FLUSHNOWAIT, SHCNF_PATHW, SHChangeNotify, SHParseDisplayName,
    };
    use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;

    #[test]
    fn a_message_names_drives_by_number_or_by_path() {
        let numbers = SHChangeDWORDAsIDList {
            cb: 10,
            dwItem1: 0b1100,
            ..Default::default()
        };
        // SAFETY: null, and a list that outlives the call.
        unsafe {
            assert_eq!(drives_in(std::ptr::null()), (0, false));
            assert_eq!(drives_in((&raw const numbers).cast()), (0b1100, true));
        }
        let _com = Com::start();
        // The last one is `This PC`, which has no path.
        for (name, drives, whole) in [
            (w!("C:\\"), 1 << 2, true),
            (w!("C:\\windows"), 1 << 2, false),
            (w!("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"), 0, false),
        ] {
            let mut item = std::ptr::null_mut();
            // SAFETY: the list is released once, after its last use.
            unsafe {
                SHParseDisplayName(name, None, &mut item, 0, None).unwrap();
                assert_eq!(drives_in(item), (drives, whole));
                assert_eq!(meaning(SHCNE_FREESPACE, item), (false, drives));
                assert_eq!(meaning(SHCNE_DRIVEADD, item), (true, drives));
                let renamed = if whole { drives } else { 0 };
                assert_eq!(meaning(SHCNE_RENAMEFOLDER, item), (false, renamed));
                CoTaskMemFree(Some(item.cast()));
            }
        }
    }

    /// Repeats `notify` until a listener reports what `expected` accepts. Every listener hears
    /// every message of the shell, also those of other tests and of Windows.
    fn arrives(
        folders: &str,
        libraries: Option<&str>,
        notify: impl Fn(),
        expected: impl Fn(&Change) -> bool,
    ) {
        let (send, changes) = std::sync::mpsc::channel();
        let (folders, libraries) = (folders.to_owned(), libraries.map(str::to_owned));
        assert!(reach::start("test", move || {
            let changed = Box::new(move |change| {
                let _ = send.send(change);
            });
            listen(&folders, libraries.as_deref(), changed);
        }));
        let start = Instant::now();
        loop {
            notify();
            match changes.recv_timeout(Duration::from_millis(1500)) {
                Ok(change) if expected(&change) => break,
                // The window may not have been there yet, or a drive has really changed.
                other => assert!(start.elapsed().as_secs() < 20, "{other:x?}"),
            }
        }
    }

    fn places_changed(change: &Change) -> bool {
        matches!(change, Change::Places)
    }

    // `SHCNF_FLUSHNOWAIT`: another program that hangs does not hold up the tests.

    /// Tells the shell to look at a path again, nothing more. Only a new name needs the second
    /// path, which is the same for a drive.
    fn tell(event: SHCNE_ID, path: &str) {
        let path = HSTRING::from(path);
        let flags = SHCNF_PATHW | SHCNF_FLUSHNOWAIT;
        let first = path.as_ptr().cast();
        let second = (event == SHCNE_RENAMEFOLDER).then_some(first);
        // SAFETY: the text outlives the call.
        unsafe { SHChangeNotify(event, flags, Some(first), second) };
    }

    /// The documentation does not mention this form for free space. A letter that no drive has
    /// tells the message apart from others.
    #[test]
    fn a_change_of_free_space_arrives_with_the_number_of_its_drives() {
        // SAFETY: no arguments.
        let absent = !unsafe { GetLogicalDrives() };
        let free = 1_u32 << (0..26).rfind(|bit| absent & (1 << bit) != 0).unwrap();
        arrives(
            USER_FOLDERS,
            None,
            // SAFETY: tells the shell to look at these drives again, nothing more.
            || unsafe {
                let flags = SHCNF_DWORD | SHCNF_FLUSHNOWAIT;
                SHChangeNotify(SHCNE_FREESPACE, flags, Some((4 | free) as usize as _), None);
            },
            |change| match change {
                Change::Drives(drives) => drives & absent == free && drives & 4 != 0,
                _ => false,
            },
        );
    }

    #[test]
    fn drives_that_come_and_go_or_get_a_name_are_reported() {
        for (event, places) in [
            (SHCNE_DRIVEADD, true),
            (SHCNE_MEDIAREMOVED, true),
            (SHCNE_RENAMEFOLDER, false),
        ] {
            println!("{event:?}");
            arrives(
                USER_FOLDERS,
                None,
                || tell(event, "C:\\"),
                |change| match change {
                    Change::Places => places,
                    Change::Drives(drives) => !places && drives & 4 != 0,
                    Change::Connection(_) => false,
                },
            );
        }
    }

    #[test]
    fn a_new_library_is_reported() {
        let folder = std::env::temp_dir().join(format!("gf-libraries-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let folder = folder.to_str().unwrap();
        let created = || tell(SHCNE_CREATE, &format!("{folder}\\a.library-ms"));
        arrives("none", Some(folder), created, places_changed);
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn a_folder_of_the_user_that_was_moved_is_reported() {
        let scratch = Scratch::new("listen");
        scratch.set("folders", "Personal", "C:\\a");
        // The same value again would be no change.
        let count = std::cell::Cell::new(0);
        let moved = || {
            count.set(count.get() + 1);
            scratch.set("folders", "Personal", &format!("D:\\{}", count.get()));
        };
        arrives(&scratch.path("folders"), None, moved, places_changed);
    }

    #[test]
    fn a_change_of_the_network_is_reported() {
        let every_listener = || {
            let mut window = None;
            // SAFETY: only finds windows. Those of other tests get the message as well.
            while let Ok(next) = unsafe { FindWindowExW(Some(HWND_MESSAGE), window, CLASS, None) } {
                assert!(watch_network(next, true));
                window = Some(next);
            }
        };
        arrives("none", None, every_listener, places_changed);
    }
}
