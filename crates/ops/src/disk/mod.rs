//! The few steps from which every operation is built. Each one either happens completely or
//! not at all, never replaces something by accident and never follows links, so that work can
//! end between any two of them without losing a file.
//!
//! Tests stop the work after every single step, see `faulty`.

#[cfg(test)]
pub mod faulty;
#[cfg(test)]
pub mod frail;
#[cfg(not(windows))]
pub mod portable;
#[cfg(test)]
mod tests;
#[cfg(windows)]
pub mod windows;

use crate::paths::{failed, shown};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// The disks of this computer.
pub fn system() -> std::sync::Arc<dyn Disk> {
    #[cfg(windows)]
    return std::sync::Arc::new(windows::WindowsDisk);
    #[cfg(not(windows))]
    return std::sync::Arc::new(portable::Portable::new(None));
}

/// All paths are exact, see [`crate::paths`].
pub trait Disk: Send + Sync {
    /// What is stored under this name; a link itself, not what it points to. Includes
    /// [`Facts::id`].
    fn facts(&self, path: &Path) -> io::Result<Facts>;

    /// Names and facts of everything in a folder, without [`Facts::id`]. Fails for a link, also
    /// for one that took the place of the folder a moment ago.
    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>>;

    /// Like [`Disk::list`], but goes where a link leads: for a folder that the user chose, and
    /// never for one that was found in another.
    fn list_followed(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        self.list(folder)
    }

    /// Like [`Disk::list`], but with [`Facts::id`], for changing or deleting what is in the
    /// folder. Fails with `changed` when it is not the folder any more that `judged` tells about.
    /// This and the two steps below only compare first here; the disks of this computer compare
    /// what they have open.
    fn list_judged(&self, folder: &Path, judged: &Facts) -> Result<Vec<(OsString, Facts)>> {
        self.judge(folder, judged)?;
        self.list(folder).map_err(|e| failed(&e, folder))
    }

    /// Fails with `changed` when the name does not belong to that item any more.
    fn judge(&self, path: &Path, judged: &Facts) -> Result<()> {
        let now = self.facts(path).map_err(|e| failed(&e, path))?;
        now.must_be(judged, path)
    }

    /// Creates a folder that does not exist yet. It takes over the attributes and alternate
    /// data of `like`, except for alternate data that the drive cannot store.
    fn create_folder(&self, path: &Path, like: Option<&Path>) -> io::Result<()>;

    /// Copies a file, or a link as a link, to a name that does not exist yet, with contents,
    /// alternate data, attributes and the date of the last change. Permissions come from the
    /// folder, as in File Explorer. `step` receives the number of bytes since the last call; it
    /// may wait, and an error from it ends the copy. A failed copy leaves nothing behind.
    fn copy(&self, from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> Result<()>) -> Result<()>;

    /// Returns when these files with their contents, or these folders, would survive a power
    /// failure. Much faster for many at once than one by one.
    fn flush(&self, files: &[&Path]) -> io::Result<()>;

    /// Whether the drive of a copy could store all that a file or folder has, except for the note
    /// about its origin that browsers leave. The rest of the copy is complete in any case.
    fn keeps_all(&self, _original: &Path, _copy: &Path) -> io::Result<bool> {
        Ok(true)
    }

    /// Compares two files to the end, as they are on the disk and not in memory where the
    /// system allows that. `step` as in [`Disk::copy`], with the bytes of one file. Links are
    /// equal when they are of one kind and lead to the same place, which nobody visits.
    fn same_contents(
        &self,
        a: &Path,
        b: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool>;

    /// Gives an item another name on the same drive. Fails with `AlreadyExists` when the name
    /// is taken and with `CrossesDevices` when it is on another drive. Changing only the letter
    /// case of a name works.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Like `rename`, but takes the place of the file `to` in one step. What was there is lost.
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// Gives a new folder the date of the last change and the attributes of `like`, once its
    /// contents are complete. A date of 0 leaves it as it is.
    fn finish_folder(&self, path: &Path, like: &Facts) -> io::Result<()>;

    /// Sets the attributes that a user can change, see [`Facts::attributes`], of a link its own.
    fn set_attributes(&self, path: &Path, attributes: u32) -> io::Result<()>;

    /// Like [`Disk::set_attributes`]. Fails with `changed` when it is not the item any more that
    /// `judged` tells about.
    fn set_attributes_judged(&self, path: &Path, judged: &Facts, attributes: u32) -> Result<()> {
        self.judge(path, judged)?;
        self.set_attributes(path, attributes)
            .map_err(|e| failed(&e, path))
    }

    /// Deletes a file or link for good, also a read-only one. Fails with `changed` when it is
    /// no longer as `expected` says or another file has its name, and with `inUse` while someone
    /// is writing to it.
    fn remove_file(&self, path: &Path, expected: &Facts) -> Result<()>;

    /// Deletes an empty folder.
    fn remove_folder(&self, path: &Path) -> io::Result<()>;

    /// Like [`Disk::remove_folder`]. Fails with `changed` when it is not the folder any more that
    /// `judged` tells about.
    fn remove_folder_judged(&self, path: &Path, judged: &Facts) -> Result<()> {
        self.judge(path, judged)?;
        self.remove_folder(path).map_err(|e| failed(&e, path))
    }

    /// Moves an item to the recycle bin. Returns its place there. Fails with `noRecycleBin`,
    /// and leaves the item alone, where it would be deleted for good.
    fn recycle(&self, path: &Path) -> Result<PathBuf>;

    /// The size of the largest file that the recycle bin of the drive takes to which this path
    /// leads, as far as that is known beforehand. `None` where there is none.
    fn bin_limit(&self, path: &Path) -> Option<u64>;

    /// Place in the recycle bin of the item that was recycled last from this path, unless that
    /// was before `since`, in the units of [`Facts::modified`]. For the case that nobody was
    /// left to hear the answer of [`Disk::recycle`]. Fails when the recycle bin cannot be read.
    fn recycled(&self, _path: &Path, _since: i64) -> io::Result<Option<PathBuf>> {
        Ok(None)
    }

    /// Bytes that this user can still write to the drive of a folder, which need not exist yet.
    /// `None` when that is not known.
    fn free(&self, folder: &Path) -> Option<u64> {
        crate::trouble::free(folder)
    }

    /// Number of the drive on which an item is, also where items have no numbers themselves.
    fn volume(&self, path: &Path) -> Option<u64> {
        self.facts(path).ok()?.id.map(|id| id.volume)
    }

    /// These items of the recycle bin will be taken out by this operation, so nothing that is put
    /// there before may cost them, see [`crate::room`].
    fn hold(&self, _places: &[PathBuf]) {}

    /// Moves an item from its place in the recycle bin to a name that does not exist yet.
    fn unrecycle(&self, recycled: &Path, to: &Path) -> io::Result<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    File,
    Folder,
    /// A symbolic link or junction. Files that a sync service keeps in the cloud are files.
    Link {
        folder: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub kind: ItemKind,
    /// 0 for folders.
    pub size: u64,
    /// As Windows stores it: units of 100 ns since 1601.
    pub modified: i64,
    pub created: i64,
    /// `FILE_ATTRIBUTE_*`.
    pub attributes: u32,
    pub id: Option<FileId>,
}

/// Tells whether two paths lead to the same item. Stays the same when it is renamed; items on
/// drives that cannot promise that have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId {
    pub volume: u64,
    pub file: u128,
}

impl Facts {
    pub fn is_folder(&self) -> bool {
        self.kind == ItemKind::Folder
    }

    /// Neither the contents nor the kind changed, as far as size and date tell.
    pub fn same_state(&self, other: &Self) -> bool {
        self.kind == other.kind
            && (self.is_folder() || (self.size == other.size && self.modified == other.modified))
    }

    /// The item is still the one that `before` tells about, and unchanged as far as
    /// [`Facts::same_state`] can tell. About the contents of a folder that tells nothing.
    pub fn is_still(&self, before: &Self) -> bool {
        if self.is_folder() {
            return self.is_same_item(before);
        }
        let other = |(now, before)| now != before;
        self.same_state(before) && !self.id.zip(before.id).is_some_and(other)
    }

    /// Both tell about one item, whatever happened to its contents. Where items have no numbers,
    /// the date on which it was created has to do.
    pub fn is_same_item(&self, other: &Self) -> bool {
        self.kind == other.kind
            && match (self.id, other.id) {
                (Some(own), Some(other)) => own == other,
                _ => self.created == other.created,
            }
    }

    /// Fails with `changed` when this, found at `path`, is not the item that `judged` tells about.
    pub fn must_be(&self, judged: &Self, path: &Path) -> Result<()> {
        if self.is_same_item(judged) {
            return Ok(());
        }
        Err(ErrorInfo::new(ErrorCode::Changed).at(shown(path)))
    }

    /// Milliseconds since 1970, as in the contracts.
    pub fn modified_ms(&self) -> i64 {
        since_1970(self.modified)
    }

    #[cfg(test)]
    pub fn created_ms(&self) -> i64 {
        since_1970(self.created)
    }
}

/// Why a folder that was judged could not be listed: something else may have its name.
fn unlisted(error: &io::Error, folder: &Path) -> ErrorInfo {
    if error.kind() == io::ErrorKind::NotADirectory {
        return ErrorInfo::new(ErrorCode::Changed).at(shown(folder));
    }
    failed(error, folder)
}

const FROM_1601_TO_1970: i64 = 11_644_473_600_000;

pub fn since_1970(time: i64) -> i64 {
    time.div_euclid(10_000) - FROM_1601_TO_1970
}

/// The reverse of [`since_1970`].
pub fn since_1601(ms: i64) -> i64 {
    ms.saturating_add(FROM_1601_TO_1970).saturating_mul(10_000)
}
