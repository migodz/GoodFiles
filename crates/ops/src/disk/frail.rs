//! A disk that can fill up, and whose connection can be lost, until it is there again.

use super::{Disk, Facts};
use gf_contracts::ErrorInfo;
use gf_runtime::Result;
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub struct Frail<D> {
    disk: D,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    /// What is in this folder, and the folders around it, do not answer.
    lost: Option<PathBuf>,
    /// The connection is lost after so many more copies.
    copies: Option<usize>,
    /// The connection is lost with the first item that is to get a name in the folder.
    renaming: bool,
    /// Bytes for new files.
    free: Option<u64>,
    /// Only the drive with this folder can fill up.
    narrow: Option<PathBuf>,
    /// What the disk says is free until the first copy.
    claimed: Option<u64>,
    /// Another drive has the letter.
    swapped: bool,
}

impl State {
    fn is_narrow(&self, path: &Path) -> bool {
        let folder = self.narrow.as_ref();
        folder.is_none_or(|folder| path.starts_with(folder))
    }
}

impl<D: Disk> Frail<D> {
    pub fn new(disk: D) -> Self {
        Self {
            disk,
            state: Arc::default(),
        }
    }

    pub fn lose_after(&self, folder: &Path, copies: usize) {
        let mut state = self.lock();
        state.lost = Some(folder.to_owned());
        state.copies = Some(copies);
    }

    pub fn inner(&self) -> &D {
        &self.disk
    }

    /// Loses the connection when it is called.
    pub fn losing(&self, folder: &Path) -> impl FnOnce() + Send + 'static {
        let (state, folder) = (self.state.clone(), folder.to_owned());
        move || state.lock().unwrap().lost = Some(folder)
    }

    pub fn lose_at_rename(&self, folder: &Path) {
        self.lose_after(folder, 1);
        self.lock().renaming = true;
    }

    pub fn find(&self) {
        let mut state = self.lock();
        (state.lost, state.copies) = (None, None);
    }

    pub fn has(&self, free: Option<u64>) {
        self.lock().free = free;
    }

    /// Bytes for new files in one folder. There is always space elsewhere.
    pub fn has_in(&self, folder: &Path, free: u64) {
        let mut state = self.lock();
        (state.narrow, state.free) = (Some(folder.to_owned()), Some(free));
    }

    pub fn claims_at_first(&self, free: u64) {
        self.lock().claimed = Some(free);
    }

    pub fn swap(&self, swapped: bool) {
        self.lock().swapped = swapped;
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn reach(&self, path: &Path) -> io::Result<()> {
        let state = self.lock();
        let lost = |folder: &PathBuf| path.starts_with(folder) || folder.starts_with(path);
        if state.copies.is_none_or(|copies| copies == 0) && state.lost.as_ref().is_some_and(lost) {
            return Err(gone());
        }
        Ok(())
    }

    fn reach_for(&self, path: &Path) -> Result<()> {
        self.reach(path).map_err(|e| ErrorInfo::from_io(&e))
    }
}

/// Unexpected network error.
fn gone() -> io::Error {
    if cfg!(windows) {
        io::Error::from_raw_os_error(59)
    } else {
        ErrorKind::NetworkUnreachable.into()
    }
}

impl<D: Disk> Disk for Frail<D> {
    fn facts(&self, path: &Path) -> io::Result<Facts> {
        self.reach(path)?;
        self.disk.facts(path)
    }

    fn volume(&self, _: &Path) -> Option<u64> {
        Some(if self.lock().swapped { 2 } else { 1 })
    }

    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        self.reach(folder)?;
        self.disk.list(folder)
    }

    fn create_folder(&self, path: &Path, like: Option<&Path>) -> io::Result<()> {
        self.reach(path)?;
        self.disk.create_folder(path, like)
    }

    fn copy(&self, from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        self.reach_for(from)?;
        self.reach_for(to)?;
        let size = self.disk.facts(from).map_or(0, |facts| facts.size);
        {
            let mut state = self.lock();
            state.claimed = None;
            if state.is_narrow(to)
                && let Some(free) = &mut state.free
            {
                *free = free
                    .checked_sub(size)
                    .ok_or_else(|| ErrorInfo::from_io(&ErrorKind::StorageFull.into()))?;
            }
            if let Some(copies) = &mut state.copies {
                *copies = copies.saturating_sub(1);
            }
        }
        self.disk.copy(from, to, step)
    }

    fn flush(&self, files: &[&Path]) -> io::Result<()> {
        files.iter().try_for_each(|file| self.reach(file))?;
        self.disk.flush(files)
    }

    fn keeps_all(&self, original: &Path, copy: &Path) -> io::Result<bool> {
        self.reach(copy)?;
        self.disk.keeps_all(original, copy)
    }

    fn same_contents(
        &self,
        a: &Path,
        b: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        self.reach_for(a)?;
        self.reach_for(b)?;
        self.disk.same_contents(a, b, step)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        {
            let mut state = self.lock();
            if state.renaming && to.parent() == state.lost.as_deref() {
                (state.renaming, state.copies) = (false, Some(0));
            }
        }
        self.reach(from)?;
        self.reach(to)?;
        self.disk.rename(from, to)
    }

    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.reach(from)?;
        self.reach(to)?;
        self.disk.replace(from, to)
    }

    fn finish_folder(&self, path: &Path, like: &Facts) -> io::Result<()> {
        self.reach(path)?;
        self.disk.finish_folder(path, like)
    }

    fn set_attributes(&self, path: &Path, attributes: u32) -> io::Result<()> {
        self.reach(path)?;
        self.disk.set_attributes(path, attributes)
    }

    fn remove_file(&self, path: &Path, expected: &Facts) -> Result<()> {
        self.reach_for(path)?;
        self.disk.remove_file(path, expected)
    }

    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        self.reach(path)?;
        self.disk.remove_folder(path)
    }

    fn bin_limit(&self, path: &Path) -> Option<u64> {
        self.disk.bin_limit(path)
    }

    fn recycle(&self, path: &Path) -> Result<PathBuf> {
        self.reach_for(path)?;
        self.disk.recycle(path)
    }

    fn recycled(&self, path: &Path, since: i64) -> io::Result<Option<PathBuf>> {
        self.disk.recycled(path, since)
    }

    fn free(&self, path: &Path) -> Option<u64> {
        let state = self.lock();
        state
            .claimed
            .or(state.free.filter(|_| state.is_narrow(path)))
    }

    fn unrecycle(&self, recycled: &Path, to: &Path) -> io::Result<()> {
        self.reach(to)?;
        self.disk.unrecycle(recycled, to)
    }
}
