//! A disk on which some steps do not happen as they usually would.

use crate::disk::{Disk, Facts};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

type Entries = Vec<(OsString, Facts)>;

pub struct Careful<'a> {
    disk: &'a dyn Disk,
    /// What leaves this folder is copied. An item that is renamed keeps its permissions; a copy
    /// gets those of the folder in which it appears.
    apart: Option<&'a Path>,
    /// Items that could not be recycled, if only some may be replaced for good.
    kept: Option<Mutex<HashSet<PathBuf>>>,
    /// Those that may.
    given_up: HashSet<PathBuf>,
    coming: Option<&'a dyn Coming>,
}

/// Items that do not exist yet, and that the user is asked about already.
pub trait Coming: Send + Sync {
    /// `None` for anything else.
    fn facts(&self, path: &Path) -> Option<Facts>;

    /// Compares one of them with a file.
    fn same_contents(
        &self,
        coming: &Path,
        file: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool>;
}

impl<'a> Careful<'a> {
    /// Items that leave `folder` are copied.
    pub fn copying_from(disk: &'a dyn Disk, folder: &'a Path) -> Self {
        Self {
            disk,
            apart: Some(folder),
            kept: None,
            given_up: HashSet::new(),
            coming: None,
        }
    }

    /// Tells about new items as if they were there.
    pub fn expecting(disk: &'a dyn Disk, coming: &'a dyn Coming) -> Self {
        Self {
            disk,
            apart: None,
            kept: None,
            given_up: HashSet::new(),
            coming: Some(coming),
        }
    }

    /// An item that the recycle bin does not take is not replaced, except for `given_up`.
    pub fn losing_only(disk: &'a dyn Disk, given_up: HashSet<PathBuf>) -> Self {
        Self {
            disk,
            apart: None,
            kept: Some(Mutex::default()),
            given_up,
            coming: None,
        }
    }

    /// Whether replacing this item failed because the recycle bin does not take it.
    pub fn has_kept(&self, path: &Path) -> bool {
        self.kept().is_some_and(|kept| kept.contains(path))
    }

    fn kept(&self) -> Option<MutexGuard<'_, HashSet<PathBuf>>> {
        let kept = self.kept.as_ref()?;
        Some(kept.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Disk for Careful<'_> {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let leaves = |folder: &&Path| from.starts_with(folder) && !to.starts_with(folder);
        if self.apart.as_ref().is_some_and(leaves) {
            return Err(ErrorKind::CrossesDevices.into());
        }
        self.disk.rename(from, to)
    }

    fn bin_limit(&self, path: &Path) -> Option<u64> {
        self.disk.bin_limit(path)
    }

    fn recycle(&self, path: &Path) -> Result<PathBuf> {
        let recycled = self.disk.recycle(path);
        match (recycled, self.kept()) {
            (Err(error), Some(mut kept))
                if error.code == ErrorCode::NoRecycleBin && !self.given_up.contains(path) =>
            {
                kept.insert(path.to_owned());
                // Where there is no recycle bin, a file would be replaced without one.
                Err(ErrorInfo {
                    code: ErrorCode::Unsupported,
                    ..error
                })
            }
            (recycled, _) => recycled,
        }
    }

    fn facts(&self, path: &Path) -> io::Result<Facts> {
        let coming = self.coming.and_then(|coming| coming.facts(path));
        coming.map_or_else(|| self.disk.facts(path), Ok)
    }
    fn volume(&self, path: &Path) -> Option<u64> {
        self.disk.volume(path)
    }
    fn free(&self, folder: &Path) -> Option<u64> {
        self.disk.free(folder)
    }
    fn list(&self, folder: &Path) -> io::Result<Entries> {
        self.disk.list(folder)
    }
    fn list_followed(&self, folder: &Path) -> io::Result<Entries> {
        self.disk.list_followed(folder)
    }
    fn list_judged(&self, folder: &Path, judged: &Facts) -> Result<Entries> {
        self.disk.list_judged(folder, judged)
    }
    fn create_folder(&self, path: &Path, like: Option<&Path>) -> io::Result<()> {
        self.disk.create_folder(path, like)
    }
    fn copy(&self, from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        self.disk.copy(from, to, step)
    }
    fn flush(&self, files: &[&Path]) -> io::Result<()> {
        self.disk.flush(files)
    }
    fn keeps_all(&self, original: &Path, copy: &Path) -> io::Result<bool> {
        self.disk.keeps_all(original, copy)
    }
    fn same_contents(
        &self,
        a: &Path,
        b: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        match self.coming {
            Some(coming) if coming.facts(a).is_some() => coming.same_contents(a, b, step),
            _ => self.disk.same_contents(a, b, step),
        }
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.disk.replace(from, to)
    }
    fn finish_folder(&self, path: &Path, like: &Facts) -> io::Result<()> {
        self.disk.finish_folder(path, like)
    }
    fn set_attributes(&self, path: &Path, attributes: u32) -> io::Result<()> {
        self.disk.set_attributes(path, attributes)
    }
    fn set_attributes_judged(&self, path: &Path, judged: &Facts, attributes: u32) -> Result<()> {
        self.disk.set_attributes_judged(path, judged, attributes)
    }
    fn remove_file(&self, path: &Path, expected: &Facts) -> Result<()> {
        self.disk.remove_file(path, expected)
    }
    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        self.disk.remove_folder(path)
    }
    fn remove_folder_judged(&self, path: &Path, judged: &Facts) -> Result<()> {
        self.disk.remove_folder_judged(path, judged)
    }
    fn recycled(&self, path: &Path, since: i64) -> io::Result<Option<PathBuf>> {
        self.disk.recycled(path, since)
    }
    fn hold(&self, places: &[PathBuf]) {
        self.disk.hold(places);
    }
    fn unrecycle(&self, recycled: &Path, to: &Path) -> io::Result<()> {
        self.disk.unrecycle(recycled, to)
    }
}
