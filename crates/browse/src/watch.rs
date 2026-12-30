//! Where reports about changes in a folder come from.

use crate::changes::Changes;
use crate::lock;
use crate::schedule::Schedule;
use gf_contracts::ListingId;
use std::io::Result;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// From the first report until the disk is looked at. Most of what belongs together, such as
/// the steps in which a program saves a file, has been reported by then.
const TOGETHER: Duration = Duration::from_millis(100);

/// Reports go on until the returned value is dropped.
pub trait Source: Send + Sync {
    fn watch(&self, folder: &Path, listener: Listener) -> Result<Box<dyn Send>>;
}

/// Takes reports about the folder of one listing.
#[derive(Clone)]
pub struct Listener {
    pub listing: ListingId,
    pub changes: Arc<Mutex<Changes>>,
    pub schedule: Schedule,
}

impl Listener {
    pub fn tell(&self, report: impl FnOnce(&mut Changes)) {
        let wait = {
            let mut changes = lock(&self.changes);
            report(&mut changes);
            let until = changes.not_before.map(|until| until - Instant::now());
            until.unwrap_or_default().max(TOGETHER)
        };
        self.schedule.after(self.listing, wait);
    }
}

/// Reports from Windows.
pub struct System;

#[cfg(windows)]
impl Source for System {
    fn watch(&self, folder: &Path, listener: Listener) -> Result<Box<dyn Send>> {
        crate::notify::watch(folder, listener)
    }
}

#[cfg(not(windows))]
impl Source for System {
    fn watch(&self, _: &Path, _: Listener) -> Result<Box<dyn Send>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Whether the folder is on another computer. Those do not report every change.
#[cfg(windows)]
pub fn is_remote(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::core::HSTRING;
    const DRIVE_REMOTE: u32 = 4;
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    match prefix.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            let root = HSTRING::from(format!("{}:\\", char::from(letter)));
            // SAFETY: the text ends with a zero.
            unsafe { GetDriveTypeW(&root) == DRIVE_REMOTE }
        }
        _ => false,
    }
}

#[cfg(not(windows))]
pub fn is_remote(_: &Path) -> bool {
    false
}
