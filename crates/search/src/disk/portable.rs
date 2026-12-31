//! Enough to develop and test on systems other than Windows. Nothing reports changes here.

use super::{Change, Work};
use crate::store::flags;
use std::fs::Metadata;
use std::io::{ErrorKind, Result};
use std::time::Duration;

pub struct Watch;

impl Watch {
    pub fn start(_folder: &str, _changed: impl FnMut(Change) + Send + 'static) -> Result<Self> {
        Err(ErrorKind::Unsupported.into())
    }
}

pub fn can_watch(_path: &str) -> bool {
    false
}

pub fn is_remote(_path: &str) -> bool {
    false
}

pub fn default_folders() -> Vec<String> {
    vec![]
}

/// Another folder with the same path has another one.
pub fn identity(path: &str) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(super::exact(path)).ok()?;
    Some((metadata.dev(), metadata.ino()))
}

/// For how long there was no key and no movement of the mouse, if a window of the application is
/// in front.
pub fn idle_in_front() -> Option<Duration> {
    None
}

/// What the processors have done.
pub fn work() -> Option<Work> {
    None
}

pub fn on_battery() -> bool {
    false
}

pub fn work_quietly(_background: bool) {}

/// Whether it is a folder, and its `store::flags`.
pub fn properties(metadata: &Metadata, name: &str) -> (bool, u8) {
    let hidden = if name.starts_with('.') {
        flags::HIDDEN
    } else {
        0
    };
    (metadata.is_dir(), hidden)
}

#[cfg(test)]
pub fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}
