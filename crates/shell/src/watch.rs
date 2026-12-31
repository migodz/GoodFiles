//! Hears from Windows when a drive goes that another application or Windows itself takes out,
//! or that is simply pulled out.
//!
//! Windows tells this to a window that has registered with a handle to the drive. The window
//! is never shown and has a thread of its own, because it waits until all modules have let go.

use crate::drives::{self, Drive, Kind};
use crate::native::{self, Handle};
use crate::removal::{Removals, Source};
use gf_contracts::shell::RemovalPhase;
use gf_runtime::WeakContext;
use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DBT_CUSTOMEVENT, DBT_DEVICEARRIVAL, DBT_DEVICEQUERYREMOVE,
    DBT_DEVICEQUERYREMOVEFAILED, DBT_DEVICEREMOVECOMPLETE, DBT_DEVTYP_HANDLE, DBT_DEVTYP_VOLUME,
    DEV_BROADCAST_HANDLE, DEV_BROADCAST_HDR, DEV_BROADCAST_VOLUME, DEVICE_NOTIFY_WINDOW_HANDLE,
    DefWindowProcW, DestroyWindow, DispatchMessageW, GUID_IO_MEDIA_ARRIVAL, GUID_IO_MEDIA_REMOVAL,
    GUID_IO_VOLUME_DISMOUNT_FAILED, GUID_IO_VOLUME_LOCK, GUID_IO_VOLUME_LOCK_FAILED,
    GUID_IO_VOLUME_MOUNT, GUID_IO_VOLUME_UNLOCK, GetMessageW, HDEVNOTIFY, KillTimer, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterDeviceNotificationW, SetTimer,
    UnregisterDeviceNotification, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_DESTROY,
    WM_DEVICECHANGE, WM_TIMER, WNDCLASSW,
};
use windows::core::{GUID, HSTRING, w};

/// The device behind a new letter is not always ready when Windows tells of it.
const LATER_MS: u32 = 1500;

#[derive(Default)]
pub struct Watch(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// 0 while there is none.
    window: AtomicIsize,
    stopped: AtomicBool,
    /// Held while the window is made or asked to close.
    change: Mutex<()>,
}

impl Watch {
    pub fn start(&self, context: WeakContext, removals: Arc<Removals>) {
        let shared = self.0.clone();
        std::thread::spawn(move || {
            let volumes = Volumes {
                window: HWND::default(),
                context,
                removals,
                watched: Vec::new(),
            };
            VOLUMES.with_borrow_mut(|own| *own = Some(volumes));
            let _ = run(&shared);
            VOLUMES.with_borrow_mut(|own| *own = None);
        });
    }

    pub fn stop(&self) {
        let _change = self.0.change.lock().unwrap_or_else(PoisonError::into_inner);
        self.0.stopped.store(true, Ordering::Relaxed);
        let window = self.0.window.load(Ordering::Relaxed);
        if window != 0 {
            let window = Some(HWND(window as *mut _));
            // SAFETY: a plain call. The window is there until it gets this message.
            let _ = unsafe { PostMessageW(window, WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
}

thread_local! {
    /// Of the thread with the window.
    static VOLUMES: RefCell<Option<Volumes>> = const { RefCell::new(None) };
}

/// Ends when the window is closed.
fn run(shared: &Shared) -> windows::core::Result<()> {
    let class = WNDCLASSW {
        lpfnWndProc: Some(receive),
        lpszClassName: w!("GoodFiles.Drives"),
        ..Default::default()
    };
    let none = WINDOW_EX_STYLE(0);
    let (name, text) = (class.lpszClassName, w!(""));
    let change = shared.change.lock().unwrap_or_else(PoisonError::into_inner);
    if shared.stopped.load(Ordering::Relaxed) {
        return Ok(());
    }
    // SAFETY: `class` lives until the call returns; it may exist already. A window without a
    // parent also hears of new drives. It is never shown.
    let window = unsafe {
        RegisterClassW(&class);
        let style = WINDOW_STYLE(0);
        CreateWindowExW(none, name, text, style, 0, 0, 0, 0, None, None, None, None)?
    };
    shared.window.store(window.0 as isize, Ordering::Relaxed);
    drop(change);
    VOLUMES.with_borrow_mut(|volumes| {
        if let Some(volumes) = volumes {
            volumes.window = window;
            volumes.look();
        }
    });
    let mut message = MSG::default();
    // SAFETY: `message` lives until the calls return.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
    shared.window.store(0, Ordering::Relaxed);
    Ok(())
}

extern "system" fn receive(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    match message {
        WM_DEVICECHANGE => {
            // SAFETY: Windows passes the structure that belongs to the event.
            let change = unsafe { Change::read(wide.0 as u32, long) };
            VOLUMES.with(|volumes| {
                // Nothing here runs messages, so it is not in use.
                if let (Some(change), Ok(mut volumes)) = (change, volumes.try_borrow_mut())
                    && let Some(volumes) = &mut *volumes
                {
                    volumes.changed(&change);
                }
            });
            // Never an objection.
            LRESULT(1)
        }
        WM_TIMER => {
            // SAFETY: our own window and timer.
            let _ = unsafe { KillTimer(Some(window), wide.0) };
            VOLUMES.with(|volumes| {
                if let Ok(mut volumes) = volumes.try_borrow_mut()
                    && let Some(volumes) = &mut *volumes
                {
                    volumes.look();
                }
            });
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: our own window, on its thread.
            let _ = unsafe { DestroyWindow(window) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: ends the loop of this thread.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: passes on what Windows sent.
        _ => unsafe { DefWindowProcW(window, message, wide, long) },
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Change {
    /// About a drive that is watched.
    Watched(HDEVNOTIFY, News),
    /// These letters are new.
    Arrived(Vec<char>),
    /// These letters are gone.
    Left(Vec<char>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum News {
    Phase(RemovalPhase),
    /// There is a medium again.
    Medium,
}

impl Change {
    /// # Safety
    /// `long` must be what Windows sent with this event.
    unsafe fn read(event: u32, long: LPARAM) -> Option<Self> {
        let header = long.0 as *const DEV_BROADCAST_HDR;
        if header.is_null() {
            return None;
        }
        // SAFETY: the caller promises that the structure fits; its type says which one it is.
        unsafe {
            match (*header).dbch_devicetype {
                DBT_DEVTYP_HANDLE => {
                    let about = header.cast::<DEV_BROADCAST_HANDLE>().read_unaligned();
                    let news = News::of(event, about.dbch_eventguid)?;
                    Some(Self::Watched(about.dbch_hdevnotify, news))
                }
                DBT_DEVTYP_VOLUME => {
                    let about = header.cast::<DEV_BROADCAST_VOLUME>().read_unaligned();
                    let bits = ('A'..='Z').enumerate();
                    let bits = bits.filter(|(bit, _)| about.dbcv_unitmask >> bit & 1 == 1);
                    let letters = bits.map(|(_, letter)| letter).collect();
                    match event {
                        DBT_DEVICEARRIVAL => Some(Self::Arrived(letters)),
                        DBT_DEVICEREMOVECOMPLETE => Some(Self::Left(letters)),
                        _ => None,
                    }
                }
                _ => None,
            }
        }
    }
}

impl News {
    /// A drive is locked before its medium is taken out, and also when it is formatted or
    /// checked. When that is over, the drive can be used again.
    fn of(event: u32, custom: GUID) -> Option<Self> {
        let phase = match event {
            DBT_DEVICEQUERYREMOVE => RemovalPhase::Requested,
            DBT_DEVICEQUERYREMOVEFAILED => RemovalPhase::Failed,
            DBT_DEVICEREMOVECOMPLETE => RemovalPhase::Removed,
            DBT_CUSTOMEVENT => match custom {
                GUID_IO_VOLUME_LOCK => RemovalPhase::Requested,
                GUID_IO_VOLUME_LOCK_FAILED
                | GUID_IO_VOLUME_UNLOCK
                | GUID_IO_VOLUME_DISMOUNT_FAILED => RemovalPhase::Failed,
                GUID_IO_MEDIA_REMOVAL => RemovalPhase::Removed,
                GUID_IO_MEDIA_ARRIVAL | GUID_IO_VOLUME_MOUNT => return Some(Self::Medium),
                _ => return None,
            },
            _ => return None,
        };
        Some(Self::Phase(phase))
    }
}

struct Volumes {
    window: HWND,
    context: WeakContext,
    removals: Arc<Removals>,
    watched: Vec<Watched>,
}

struct Watched {
    letter: char,
    /// Empty only in tests.
    notice: HDEVNOTIFY,
    /// Closed while the drive is asked to go.
    volume: Option<Handle>,
}

impl Drop for Watched {
    fn drop(&mut self) {
        if !self.notice.is_invalid() {
            // SAFETY: our own registration, ended once.
            let _ = unsafe { UnregisterDeviceNotification(self.notice) };
        }
    }
}

impl Volumes {
    fn changed(&mut self, change: &Change) {
        match change {
            Change::Watched(notice, news) => {
                let watched = &mut self.watched;
                let Some(index) = watched.iter().position(|one| one.notice == *notice) else {
                    return;
                };
                let letter = watched[index].letter;
                match news {
                    News::Phase(RemovalPhase::Requested) => watched[index].volume = None,
                    News::Phase(RemovalPhase::Failed) => {
                        // A registration ends with its handle.
                        watched.remove(index);
                        self.watched.extend(Watched::new(self.window, letter));
                    }
                    News::Phase(RemovalPhase::Removed) => {
                        watched.remove(index);
                        // The drive of a disc stays.
                        self.look_later();
                    }
                    News::Medium => self.removals.arrived(letter),
                }
                if let News::Phase(phase) = news {
                    self.tell(letter, *phase);
                }
            }
            Change::Arrived(letters) => {
                for &letter in letters {
                    self.removals.arrived(letter);
                }
                self.look_later();
            }
            Change::Left(letters) => {
                for &letter in letters {
                    let before = self.watched.len();
                    self.watched.retain(|one| one.letter != letter);
                    if self.watched.len() < before {
                        self.tell(letter, RemovalPhase::Removed);
                    } else {
                        self.removals.left(letter);
                    }
                }
            }
        }
    }

    fn tell(&self, letter: char, phase: RemovalPhase) {
        if let Some(context) = self.context.upgrade() {
            let source = Source::Windows;
            self.removals.tell(&context, &[letter], source, phase);
        }
    }

    fn look_later(&self) {
        // SAFETY: our own window; a second call only moves the time.
        unsafe { SetTimer(Some(self.window), 1, LATER_MS, None) };
    }

    /// Finds the drives that can go and are not watched yet.
    fn look(&mut self) {
        for letter in drives::letters() {
            if self.watched.iter().any(|one| one.letter == letter) {
                continue;
            }
            let drive = Drive::of(Path::new(&native::root(letter)));
            if drive.is_some_and(|drive| {
                matches!(drive.kind, Kind::Removable | Kind::Image | Kind::Disc)
            }) {
                self.watched.extend(Watched::new(self.window, letter));
            }
        }
    }
}

impl Watched {
    fn new(window: HWND, letter: char) -> Option<Self> {
        let name = HSTRING::from(format!("\\\\.\\{letter}:"));
        // Without any right the handle belongs to the device and does not use the files on it.
        let volume = Handle::open(&name, 0, FILE_FLAGS_AND_ATTRIBUTES(0)).ok()?;
        let filter = DEV_BROADCAST_HANDLE {
            dbch_size: size_of::<DEV_BROADCAST_HANDLE>() as u32,
            dbch_devicetype: DBT_DEVTYP_HANDLE.0,
            dbch_handle: volume.0,
            ..Default::default()
        };
        // SAFETY: `filter` lives until the call returns, and `window` as long as this thread.
        let notice = unsafe {
            RegisterDeviceNotificationW(
                HANDLE(window.0),
                (&raw const filter).cast(),
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
        };
        Some(Self {
            letter,
            notice: notice.ok()?,
            volume: Some(volume),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Events;
    use RemovalPhase::{Failed, Removed, Requested};
    use std::time::{Duration, Instant};

    #[test]
    fn events_of_windows_are_understood() {
        let none = GUID::zeroed();
        let custom = DBT_CUSTOMEVENT;
        for (event, guid, expected) in [
            (DBT_DEVICEQUERYREMOVE, none, Some(News::Phase(Requested))),
            (DBT_DEVICEQUERYREMOVEFAILED, none, Some(News::Phase(Failed))),
            (DBT_DEVICEREMOVECOMPLETE, none, Some(News::Phase(Removed))),
            (custom, GUID_IO_VOLUME_LOCK, Some(News::Phase(Requested))),
            (custom, GUID_IO_VOLUME_UNLOCK, Some(News::Phase(Failed))),
            (custom, GUID_IO_MEDIA_REMOVAL, Some(News::Phase(Removed))),
            (custom, GUID_IO_MEDIA_ARRIVAL, Some(News::Medium)),
            (custom, none, None),
            (DBT_DEVICEARRIVAL, none, None),
        ] {
            assert_eq!(News::of(event, guid), expected, "{event:x} {guid:?}");
        }
    }

    #[test]
    fn letters_are_read_from_their_bits() {
        let about = DEV_BROADCAST_VOLUME {
            dbcv_size: size_of::<DEV_BROADCAST_VOLUME>() as u32,
            dbcv_devicetype: DBT_DEVTYP_VOLUME.0,
            dbcv_unitmask: 0b11_0000,
            ..Default::default()
        };
        // SAFETY: the structure belongs to these events.
        let read = |event| unsafe { Change::read(event, LPARAM(&raw const about as isize)) };
        let letters = vec!['E', 'F'];
        assert_eq!(
            read(DBT_DEVICEARRIVAL),
            Some(Change::Arrived(letters.clone()))
        );
        assert_eq!(read(DBT_DEVICEREMOVECOMPLETE), Some(Change::Left(letters)));
        assert_eq!(read(DBT_DEVICEQUERYREMOVE), None);
    }

    /// The drive exists only here.
    #[test]
    fn a_drive_is_let_go_before_windows_gets_its_answer() {
        let events = Events::default();
        let runtime = events.runtime(|_| ());
        let notice = HDEVNOTIFY::default();
        let mut volumes = Volumes {
            window: HWND::default(),
            context: runtime.context().downgrade(),
            removals: Arc::default(),
            watched: vec![Watched {
                letter: 'Q',
                notice,
                volume: Some(Handle(HANDLE::default())),
            }],
        };
        volumes.changed(&Change::Watched(notice, News::Phase(Requested)));
        assert!(volumes.watched[0].volume.is_none());
        // Already sent: the call waited for it.
        assert_eq!(events.removals().len(), 1);
        volumes.changed(&Change::Watched(notice, News::Phase(Removed)));
        volumes.changed(&Change::Left(vec!['Q']));
        assert!(volumes.watched.is_empty());
        let sent = events.wait(|sent| sent.len() == 2);
        let phases: Vec<_> = sent.iter().map(|(_, event)| &event["phase"]).collect();
        assert_eq!(phases, ["requested", "removed"]);
        assert_eq!(sent[0].1["path"], "Q:\\");
    }

    #[test]
    fn a_letter_without_a_watched_drive_can_belong_to_another_one_later() {
        let events = Events::default();
        let runtime = events.runtime(|_| ());
        let mut volumes = Volumes {
            window: HWND::default(),
            context: runtime.context().downgrade(),
            removals: Arc::default(),
            watched: Vec::new(),
        };
        let removals = volumes.removals.clone();
        removals.tell(runtime.context(), &['Q'], Source::Command, Removed);
        volumes.changed(&Change::Left(vec!['Q']));
        volumes.changed(&Change::Arrived(vec!['Q']));
        volumes.tell('Q', Removed);
        assert_eq!(events.wait(|sent| sent.len() == 2).len(), 2);
    }

    #[test]
    fn the_window_goes_when_the_application_ends() {
        let events = Events::default();
        let runtime = events.runtime(|_| ());
        let watch = Watch::default();
        watch.start(runtime.context().downgrade(), Arc::default());
        let until = |there: bool| {
            let start = Instant::now();
            while (watch.0.window.load(Ordering::Relaxed) != 0) != there {
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        until(true);
        watch.stop();
        until(false);
    }
}
