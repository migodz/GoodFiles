//! Notices what any application does with the recycle bins.

use super::records::{Stamp, stamp};
use crate::paths::shown;
use gf_contracts::ops::RecycleBinChanged;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Events are at least this far apart.
const APART: Duration = Duration::from_secs(1);

/// What belongs together, such as an item and its record, is reported by then.
const TOGETHER: Duration = Duration::from_millis(100);

/// A drive that can be unplugged is asked again and again: an open folder would prevent that.
const ASK: Duration = if cfg!(test) {
    Duration::from_millis(20)
} else {
    Duration::from_secs(2)
};

/// Runs a thread from the first call of [`Watch::start`] on.
#[derive(Default)]
pub struct Watch(Arc<Shared>);

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    bell: system::Bell,
}

#[derive(Default)]
struct State {
    running: bool,
    stopped: bool,
    drives: HashMap<PathBuf, Known>,
}

struct Known {
    /// Number of changes.
    changes: u64,
    /// From before the interface was answered for the first time. What changes between that and
    /// the moment in which the thread begins to watch is told, too.
    first: Stamp,
}

impl Watch {
    pub fn start(&self, roots: &[PathBuf], tell: impl Fn(RecycleBinChanged) + Send + 'static) {
        let mut state = self.0.lock();
        if state.stopped {
            return;
        }
        let same = state.drives.len() == roots.len()
            && roots.iter().all(|root| state.drives.contains_key(root));
        if !same {
            let mut old = std::mem::take(&mut state.drives);
            let known = |root: &PathBuf| {
                let new = || Known {
                    changes: 0,
                    first: stamp(root),
                };
                (root.clone(), old.remove(root).unwrap_or_else(new))
            };
            state.drives = roots.iter().map(known).collect();
            self.0.bell.ring();
        }
        if !state.running && !roots.is_empty() {
            let shared = self.0.clone();
            let thread = std::thread::Builder::new().name("recycle bins".into());
            state.running = thread.spawn(move || shared.run(&tell)).is_ok();
        }
    }

    /// Grows with every change of the bin of this drive. `None` when it is not watched.
    pub fn changes(&self, root: &Path) -> Option<u64> {
        let state = self.0.lock();
        let count = state.drives.get(root).map(|known| known.changes);
        count.filter(|_| state.running && !state.stopped)
    }

    pub fn stop(&self) {
        self.0.lock().stopped = true;
        self.0.bell.ring();
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Drive {
    root: PathBuf,
    stamp: Stamp,
    /// `None` when the drive is asked again and again.
    report: Option<system::Report>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn run(&self, tell: &dyn Fn(RecycleBinChanged)) {
        #[cfg(windows)]
        let _quiet = crate::com::Quiet::new();
        let mut drives: Vec<Drive> = vec![];
        let mut changed: Vec<PathBuf> = vec![];
        let mut due: Option<Instant> = None;
        let mut last: Option<Instant> = None;
        loop {
            let new: Vec<(PathBuf, Stamp)> = {
                let state = self.lock();
                if state.stopped {
                    return;
                }
                drives.retain(|drive| state.drives.contains_key(&drive.root));
                changed.retain(|root| state.drives.contains_key(root));
                let known = |root: &PathBuf| drives.iter().any(|drive| drive.root == *root);
                let new = state.drives.iter().filter(|(root, _)| !known(root));
                new.map(|(root, known)| (root.clone(), known.first.clone()))
                    .collect()
            };
            let begun = new.is_empty();
            drives.extend(new.into_iter().map(|(root, stamp)| Drive {
                report: system::Report::new(&root),
                root,
                stamp,
            }));
            let asked = drives.iter().any(|drive| drive.report.is_none());
            let wait = due.map(|due| due.saturating_duration_since(Instant::now()));
            let wait = match (wait, asked) {
                (Some(wait), true) => Some(wait.min(ASK)),
                (None, true) => Some(ASK),
                (wait, false) => wait,
            };
            let wait = if begun { wait } else { Some(Duration::ZERO) };
            self.bell.wait(
                drives.iter().filter_map(|drive| drive.report.as_ref()),
                wait,
            );
            for drive in &mut drives {
                let reported = drive.report.as_mut().is_some_and(|r| r.take(&drive.root));
                let now = stamp(&drive.root);
                if !reported && now == drive.stamp {
                    continue;
                }
                drive.stamp = now;
                if let Some(known) = self.lock().drives.get_mut(&drive.root) {
                    known.changes += 1;
                }
                if !changed.contains(&drive.root) {
                    changed.push(drive.root.clone());
                }
                due.get_or_insert_with(|| {
                    let soon = Instant::now() + TOGETHER;
                    last.map_or(soon, |last| soon.max(last + APART))
                });
            }
            if due.is_some_and(|due| due <= Instant::now()) {
                due = None;
                last = Some(Instant::now());
                changed.sort();
                let drives = changed.drain(..).map(|root| shown(&root)).collect();
                tell(RecycleBinChanged { drives });
            }
        }
    }
}

#[cfg(windows)]
mod system {
    use crate::com;
    use crate::recycle::{drives, records};
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FindCloseChangeNotification,
        FindFirstChangeNotificationW, FindNextChangeNotification,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
    };
    use windows::core::PCWSTR;

    /// Wakes the thread that waits for reports.
    pub struct Bell(HANDLE);

    // SAFETY: Any thread may use an event.
    unsafe impl Send for Bell {}
    // SAFETY: As above.
    unsafe impl Sync for Bell {}

    impl Default for Bell {
        fn default() -> Self {
            // SAFETY: Without a name or special rights. An event that could not be created is
            // an invalid handle, on which the calls below fail.
            Self(unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default())
        }
    }

    impl Drop for Bell {
        fn drop(&mut self) {
            // SAFETY: Nobody uses it any more.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    impl Bell {
        pub fn ring(&self) {
            // SAFETY: The event lives as long as this value.
            let _ = unsafe { SetEvent(self.0) };
        }

        /// Returns when it rang, when there is a report, or after that time.
        pub fn wait<'a>(&self, reports: impl Iterator<Item = &'a Report>, time: Option<Duration>) {
            /// Windows waits for no more at once. There are fewer drive letters.
            const MOST: usize = 64;
            let handles = std::iter::once(self.0).chain(reports.map(|report| report.search));
            let handles: Vec<HANDLE> = handles.take(MOST).collect();
            let time = time.map_or(INFINITE, |time| time.as_millis() as u32 + 1);
            // SAFETY: All handles live until the call returns.
            let answer = unsafe { WaitForMultipleObjects(&handles, false, time) };
            if answer.0 == u32::MAX {
                // Never without a pause.
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }

    /// Reports when something appears in a folder or disappears.
    pub struct Report {
        folder: PathBuf,
        search: HANDLE,
    }

    impl Report {
        /// `None` when the drive can be unplugged, or does not report changes.
        pub fn new(root: &Path) -> Option<Self> {
            if drives::is_removable(root) {
                return None;
            }
            Self::of(place(root))
        }

        fn of(folder: PathBuf) -> Option<Self> {
            let path = com::wide_path(&folder);
            let names = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
            // SAFETY: The path ends with a zero.
            let search =
                unsafe { FindFirstChangeNotificationW(PCWSTR(path.as_ptr()), false, names) };
            Some(Self {
                folder,
                search: search.ok()?,
            })
        }

        /// Whether the bin changed since the last time.
        pub fn take(&mut self, root: &Path) -> bool {
            // SAFETY: The handle lives as long as this value.
            if unsafe { WaitForSingleObject(self.search, 0) } != WAIT_OBJECT_0 {
                return false;
            }
            let in_bin = self.folder != root;
            let folder = place(root);
            if folder != self.folder {
                if let Some(new) = Self::of(folder) {
                    *self = new;
                }
                return true;
            }
            // SAFETY: As above.
            let _ = unsafe { FindNextChangeNotification(self.search) };
            in_bin
        }
    }

    impl Drop for Report {
        fn drop(&mut self) {
            // SAFETY: Nobody uses it any more.
            let _ = unsafe { FindCloseChangeNotification(self.search) };
        }
    }

    /// The folder of this user in the bin, or where it will appear.
    fn place(root: &Path) -> PathBuf {
        let mut folders = records::folders(root).into_iter();
        let folder = folders.find(|folder| folder.is_dir());
        folder.unwrap_or_else(|| root.to_owned())
    }
}

/// For development and tests: every folder is asked again and again.
#[cfg(not(windows))]
mod system {
    use std::path::Path;
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    #[derive(Default)]
    pub struct Bell(Mutex<bool>, Condvar);

    impl Bell {
        pub fn ring(&self) {
            *self.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
            self.1.notify_all();
        }

        pub fn wait<'a>(&self, _: impl Iterator<Item = &'a Report>, time: Option<Duration>) {
            let rang = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let time = time.unwrap_or(Duration::from_secs(1));
            let waited = self.1.wait_timeout_while(rang, time, |rang| !*rang);
            *waited.unwrap_or_else(|e| e.into_inner()).0 = false;
        }
    }

    pub struct Report;

    impl Report {
        pub fn new(_: &Path) -> Option<Self> {
            None
        }

        pub fn take(&mut self, _: &Path) -> bool {
            false
        }
    }
}
