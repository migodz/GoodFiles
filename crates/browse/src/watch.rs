//! Where reports about changes in a folder come from.

use crate::changes::Changes;
use crate::folder::Folder;
use crate::place::{self, Place};
use crate::schedule::Schedule;
use crate::{lock, read};
use gf_contracts::ListingId;
use gf_runtime::CancelToken;
use std::io::Result;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// From the first report until the disk is looked at. Most of what belongs together, such as
/// the steps in which a program saves a file, has been reported by then.
const TOGETHER: Duration = Duration::from_millis(100);

/// What the system knows about folders. Tests have their own.
pub trait Source: Send + Sync {
    /// Reports go on until the returned value is dropped.
    fn watch(&self, folder: &Path, listener: Listener) -> Result<Box<dyn Send>>;

    /// See [`read::folder`].
    fn read(
        &self,
        folder: &Path,
        cancel: &CancelToken,
        meanwhile: &mut dyn FnMut(&mut Folder),
    ) -> Result<Folder> {
        read::folder(folder, cancel, meanwhile)
    }

    fn place(&self, folder: &Path) -> Place {
        place::of(folder)
    }

    fn is_connected(&self, folder: &Path) -> bool {
        place::is_connected(folder)
    }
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

/// Windows itself.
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
