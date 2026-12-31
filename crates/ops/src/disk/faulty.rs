//! A disk that fails on request.

use super::{Disk, Facts, FileId};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// What happens at one step.
#[derive(Clone, Copy)]
pub enum Fault {
    /// The power fails: this and all later steps do nothing. Contents that were not flushed are
    /// lost, and so are new names of files that were not flushed since.
    Crash,
    /// Only this step fails, for a copy after it has begun.
    Error(ErrorKind),
    /// The step works, and [`Faulty::calling`] is called before it.
    Call,
}

type AfterCopy = Box<dyn Fn(&Path, &Path) + Send + Sync>;

pub struct Faulty<D> {
    disk: D,
    /// The folders directly inside pretend to be drives.
    drives: Option<PathBuf>,
    /// Replaces the recycle bin of the system; `None` inside means that there is none.
    bin: Option<Option<PathBuf>>,
    /// The size of the largest item that it takes.
    limit: Mutex<Option<u64>>,
    /// As in Windows, the oldest items are deleted for good when all together exceed the limit.
    purges: bool,
    /// The items have no numbers.
    unnumbered: bool,
    /// Flushes are only noted.
    quick: bool,
    /// How long it takes to rename something.
    delay: Option<Duration>,
    /// Files in here cannot be deleted, and neither can the folder.
    kept: Option<PathBuf>,
    /// Nothing can be renamed to a name in here, except for temporary ones.
    closed: Option<PathBuf>,
    /// Alternate data, which every item with "noted" in its path has, cannot be stored in here.
    poor: Option<PathBuf>,
    after_copy: Option<AfterCopy>,
    call: Option<Box<dyn Fn() + Send + Sync>>,
    /// Pretends to be on a drive without a recycle bin.
    unrecyclable: Mutex<Option<PathBuf>>,
    /// The roots of drives are not found.
    unplugged: AtomicBool,
    state: Mutex<State>,
}

struct State {
    steps: usize,
    at: usize,
    fault: Fault,
    crashed: bool,
    /// Happens right before the step with this number.
    event: Option<(usize, Box<dyn FnOnce() + Send>)>,
    /// Written, but only in memory.
    unflushed: Vec<PathBuf>,
    /// New and former name.
    renamed: Vec<(PathBuf, PathBuf)>,
    /// Files whose contents survive.
    flushed: HashSet<PathBuf>,
}

impl State {
    /// Files that something else than this disk wrote into a staging folder are only in memory,
    /// too, unless they were flushed. They count from the time when they leave that folder.
    fn prepared(&mut self, from: &Path, to: &Path) {
        let temporary = |name: &std::ffi::OsStr| crate::names::is_temporary(name);
        if !from
            .parent()
            .is_some_and(|above| above.iter().any(temporary))
        {
            return;
        }
        let mut open = vec![to.to_owned()];
        while let Some(path) = open.pop() {
            if fs::symlink_metadata(&path).is_ok_and(|data| data.is_dir()) {
                let inside = fs::read_dir(&path).into_iter().flatten().flatten();
                open.extend(inside.map(|entry| entry.path()));
                continue;
            }
            let before = match path.strip_prefix(to) {
                Ok(below) if !below.as_os_str().is_empty() => from.join(below),
                _ => from.to_owned(),
            };
            if !self.flushed.contains(&before) && !self.unflushed.contains(&before) {
                self.unflushed.push(before);
            }
        }
    }

    /// Contents in memory go along with a file and with the folders around it.
    fn moved(&mut self, from: &Path, to: &Path) {
        for file in &mut self.unflushed {
            if file == from {
                *file = to.to_owned();
            } else if let Ok(below) = file.strip_prefix(from) {
                *file = to.join(below);
            }
        }
    }
}

impl<D: Disk> Faulty<D> {
    /// The first step has the number 1; 0 never fails.
    pub fn new(disk: D, at: usize, fault: Fault) -> Self {
        Self {
            disk,
            drives: None,
            bin: None,
            limit: Mutex::default(),
            purges: false,
            unnumbered: false,
            quick: false,
            delay: None,
            kept: None,
            closed: None,
            poor: None,
            after_copy: None,
            call: None,
            unrecyclable: Mutex::default(),
            unplugged: AtomicBool::new(false),
            state: Mutex::new(State {
                steps: 0,
                at,
                fault,
                crashed: false,
                event: None,
                unflushed: vec![],
                renamed: vec![],
                flushed: HashSet::new(),
            }),
        }
    }

    pub fn with_drives(mut self, below: &Path) -> Self {
        self.drives = Some(below.to_owned());
        self
    }

    pub fn with_bin(mut self, folder: Option<PathBuf>) -> Self {
        self.bin = Some(folder);
        self
    }

    pub fn with_small_bin(self, limit: u64) -> Self {
        self.shrink_bin(limit);
        self
    }

    /// Works only together with [`Faulty::with_bin`].
    pub fn with_purging_bin(mut self, limit: u64) -> Self {
        self.purges = true;
        self.with_small_bin(limit)
    }

    /// As when somebody changes the settings of the recycle bin.
    pub fn shrink_bin(&self, limit: u64) {
        *self.limit.lock().unwrap() = Some(limit);
    }

    /// Does not wait for the real drive, whose memory survives a crash that is only pretended.
    pub fn quick(mut self) -> Self {
        self.quick = true;
        self
    }

    pub fn slow(mut self, delay: Duration) -> Self {
        self.delay = Some(delay);
        self
    }

    pub fn unnumbered(mut self) -> Self {
        self.unnumbered = true;
        self
    }

    pub fn keeping(mut self, folder: PathBuf) -> Self {
        self.kept = Some(folder);
        self
    }

    pub fn closed(mut self, folder: PathBuf) -> Self {
        self.closed = Some(folder);
        self
    }

    pub fn poor(mut self, folder: PathBuf) -> Self {
        self.poor = Some(folder);
        self
    }

    /// As if the drive were not there. What was on it has to be taken away besides.
    pub fn unplug(&self, unplugged: bool) {
        self.unplugged.store(unplugged, Ordering::Relaxed);
    }

    /// Calls this with the original and the copy after each file that was copied.
    pub fn after_copy(mut self, call: impl Fn(&Path, &Path) + Send + Sync + 'static) -> Self {
        self.after_copy = Some(Box::new(call));
        self
    }

    pub fn calling(mut self, call: impl Fn() + Send + Sync + 'static) -> Self {
        self.call = Some(Box::new(call));
        self
    }

    /// Whether the fault happened.
    pub fn reached(&self) -> bool {
        let state = self.state();
        state.at != 0 && state.steps >= state.at
    }

    pub fn refuse_to_recycle(&self, path: &Path) {
        *self.unrecyclable.lock().unwrap() = Some(path.to_owned());
    }

    /// Lets something happen right before a step, counted from now.
    pub fn at_step(&self, step: usize, event: impl FnOnce() + Send + 'static) {
        let mut state = self.state();
        state.event = Some((state.steps + step, Box::new(event)));
    }

    /// Whether the event of [`Faulty::at_step`] took place.
    pub fn happened(&self) -> bool {
        self.state().event.is_none()
    }

    /// How many steps there were.
    #[cfg(not(windows))]
    pub fn steps(&self) -> usize {
        self.state().steps
    }

    pub fn crashed(&self) -> bool {
        self.state().crashed
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn step(&self) -> io::Result<()> {
        let mut state = self.state();
        state.steps += 1;
        let now = state.steps;
        if let Some((_, event)) = state.event.take_if(|(at, _)| *at == now) {
            event();
        }
        if state.crashed {
            return Err(ErrorKind::BrokenPipe.into());
        }
        if state.steps != state.at {
            return Ok(());
        }
        match state.fault {
            Fault::Call => {
                drop(state);
                self.call.iter().for_each(|call| call());
                Ok(())
            }
            Fault::Error(kind) => Err(kind.into()),
            Fault::Crash => {
                state.crashed = true;
                for file in state.unflushed.drain(..) {
                    if let Ok(file) = fs::OpenOptions::new().write(true).open(file) {
                        let half = file.metadata().unwrap().len() / 2;
                        file.set_len(half).unwrap();
                    }
                }
                for (new, former) in state.renamed.drain(..).rev() {
                    let _ = fs::rename(new, former);
                }
                Err(ErrorKind::BrokenPipe.into())
            }
        }
    }

    fn drive<'a>(&self, path: &'a Path) -> Option<&'a Path> {
        let below = path.strip_prefix(self.drives.as_ref()?).ok()?;
        below.iter().next().map(Path::new)
    }

    fn same_drive(&self, a: &Path, b: &Path) -> io::Result<()> {
        if self.drives.is_none() {
            return Ok(());
        }
        // A folder above can be a link to another drive.
        let real = |path: &Path| {
            let folder = path.parent().and_then(|folder| folder.canonicalize().ok());
            folder.map_or_else(|| path.to_owned(), |folder| folder.join("item"))
        };
        let (a, b) = (&*real(a), &*real(b));
        // The recycle bin is outside, and serves all.
        match (self.drive(a), self.drive(b)) {
            (Some(a), Some(b)) if a != b => Err(ErrorKind::CrossesDevices.into()),
            _ => Ok(()),
        }
    }

    /// Facts of the disk as this one tells them.
    fn seen(&self, path: &Path, mut facts: Facts) -> Facts {
        if self.drives.is_some() {
            // The recycle bin serves all drives, so nobody knows on which its items are.
            let drive = self.drive(path);
            facts.id = facts.id.zip(drive).map(|(id, drive)| FileId {
                volume: drive.as_os_str().as_encoded_bytes()[0].into(),
                ..id
            });
        }
        if self.unnumbered {
            facts.id = None;
        }
        facts
    }

    /// The facts that the disk itself has of an item, if it is the one that was judged.
    fn real(&self, path: &Path, judged: &Facts) -> Result<Facts> {
        self.step().map_err(|e| ErrorInfo::from_io(&e))?;
        let real = self.disk.facts(path);
        let real = real.map_err(|e| crate::paths::failed(&e, path))?;
        self.seen(path, real).must_be(judged, path)?;
        Ok(real)
    }

    fn renamed(&self, from: &Path, to: &Path) {
        let mut state = self.state();
        state.prepared(from, to);
        state.moved(from, to);
        // Other renames are durable: the drive keeps the order of its own changes, so they are
        // only lost together with everything that came after.
        if from.to_string_lossy().contains("~gf-") {
            state.renamed.push((to.to_owned(), from.to_owned()));
        }
    }
}

impl<D: Disk> Disk for Faulty<D> {
    fn facts(&self, path: &Path) -> io::Result<Facts> {
        self.step()?;
        if path.parent().is_none() && self.unplugged.load(Ordering::Relaxed) {
            return Err(ErrorKind::NotFound.into());
        }
        Ok(self.seen(path, self.disk.facts(path)?))
    }

    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        self.step()?;
        self.disk.list(folder)
    }

    fn list_followed(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        self.step()?;
        self.disk.list_followed(folder)
    }

    fn list_judged(&self, folder: &Path, judged: &Facts) -> Result<Vec<(OsString, Facts)>> {
        let real = self.real(folder, judged)?;
        let found = self.disk.list_judged(folder, &real)?.into_iter();
        let seen = |(name, facts)| {
            let facts = self.seen(&folder.join(&name), facts);
            (name, facts)
        };
        Ok(found.map(seen).collect())
    }

    fn create_folder(&self, path: &Path, like: Option<&Path>) -> io::Result<()> {
        self.step()?;
        self.disk.create_folder(path, like)
    }

    fn copy(&self, from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        if let Err(e) = self.step() {
            let error = ErrorInfo::from_io(&e);
            if !self.crashed() {
                self.disk.copy(from, to, &mut |_| Err(error.clone()))?;
                // Too small to be interrupted.
                fs::remove_file(to).map_err(|e| ErrorInfo::from_io(&e))?;
            } else if fs::symlink_metadata(from).is_ok_and(|from| from.is_file()) {
                // Nothing is there when the name was taken.
                if let Ok(mut half) = fs::File::create_new(to) {
                    let _ = half.write_all(b"half");
                }
            }
            return Err(error);
        }
        self.disk.copy(from, to, step)?;
        if let Some(call) = &self.after_copy {
            call(from, to);
        }
        // A link has no contents.
        if fs::symlink_metadata(to).is_ok_and(|copy| copy.is_file()) {
            self.state().unflushed.push(to.to_owned());
        }
        Ok(())
    }

    fn flush(&self, files: &[&Path]) -> io::Result<()> {
        self.step()?;
        if !self.quick {
            self.disk.flush(files)?;
        }
        let mut state = self.state();
        let files: HashSet<&Path> = files.iter().copied().collect();
        state
            .flushed
            .extend(files.iter().map(|file| file.to_path_buf()));
        state.unflushed.retain(|file| !files.contains(&**file));
        state.renamed.retain(|(new, _)| !files.contains(&**new));
        Ok(())
    }

    fn keeps_all(&self, original: &Path, copy: &Path) -> io::Result<bool> {
        self.step()?;
        let poor = self.poor.as_ref();
        if poor.is_some_and(|poor| copy.starts_with(poor)) {
            return Ok(!original.to_string_lossy().contains("noted"));
        }
        self.disk.keeps_all(original, copy)
    }

    fn same_contents(
        &self,
        a: &Path,
        b: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        self.step().map_err(|e| ErrorInfo::from_io(&e))?;
        self.disk.same_contents(a, b, step)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        if let Some(delay) = self.delay {
            std::thread::sleep(delay);
        }
        self.same_drive(from, to)?;
        let temporary = to.file_name().is_some_and(crate::names::is_temporary);
        if self.closed.as_deref() == to.parent() && self.closed.is_some() && !temporary {
            return Err(ErrorKind::PermissionDenied.into());
        }
        self.disk.rename(from, to)?;
        self.renamed(from, to);
        Ok(())
    }

    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        self.same_drive(from, to)?;
        self.disk.replace(from, to)?;
        let mut state = self.state();
        // What was there is gone, with everything that was to be written to it.
        state.unflushed.retain(|file| file != to);
        state.moved(from, to);
        Ok(())
    }

    fn finish_folder(&self, path: &Path, like: &Facts) -> io::Result<()> {
        self.step()?;
        self.disk.finish_folder(path, like)
    }

    fn set_attributes(&self, path: &Path, attributes: u32) -> io::Result<()> {
        self.step()?;
        self.disk.set_attributes(path, attributes)
    }

    fn set_attributes_judged(&self, path: &Path, judged: &Facts, attributes: u32) -> Result<()> {
        let real = self.real(path, judged)?;
        self.disk.set_attributes_judged(path, &real, attributes)
    }

    fn remove_file(&self, path: &Path, expected: &Facts) -> Result<()> {
        let kept = self.kept.as_ref();
        if kept.is_some_and(|kept| path.starts_with(kept)) {
            self.step().map_err(|e| ErrorInfo::from_io(&e))?;
            let refused = ErrorInfo::new(ErrorCode::AccessDenied);
            return Err(refused.at(crate::paths::shown(path)));
        }
        // Checked here, because the disk does not know the drives that `facts` made up.
        let found = self.facts(path).map_err(|e| ErrorInfo::from_io(&e))?;
        if !found.is_still(expected) {
            return Err(ErrorInfo::new(ErrorCode::Changed).at(crate::paths::shown(path)));
        }
        let real = self.disk.facts(path).map_err(|e| ErrorInfo::from_io(&e))?;
        let expected = Facts {
            id: real.id,
            ..*expected
        };
        self.disk.remove_file(path, &expected)
    }

    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        self.disk.remove_folder(path)
    }

    fn remove_folder_judged(&self, path: &Path, judged: &Facts) -> Result<()> {
        let real = self.real(path, judged)?;
        if self.kept.as_deref() == Some(path) {
            return Err(ErrorInfo::new(ErrorCode::AccessDenied).at(crate::paths::shown(path)));
        }
        self.disk.remove_folder_judged(path, &real)
    }

    fn bin_limit(&self, path: &Path) -> Option<u64> {
        let limit = match &self.bin {
            Some(bin) => bin.as_ref().map(|_| u64::MAX),
            None => self.disk.bin_limit(path),
        };
        let own = self.limit.lock().unwrap().unwrap_or(u64::MAX);
        limit.map(|limit| limit.min(own))
    }

    fn recycle(&self, path: &Path) -> Result<PathBuf> {
        self.step().map_err(|e| ErrorInfo::from_io(&e))?;
        let refused = || ErrorInfo::new(ErrorCode::NoRecycleBin).at(crate::paths::shown(path));
        let limit = *self.limit.lock().unwrap();
        let is_too_big = |limit| size_of(path) > limit;
        if self.unrecyclable.lock().unwrap().as_deref() == Some(path)
            || limit.is_some_and(is_too_big)
        {
            return Err(refused());
        }
        let Some(bin) = &self.bin else {
            return self.disk.recycle(path);
        };
        let Some(bin) = bin else {
            return Err(refused());
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut number = next_number(bin);
        let moved = loop {
            let place = bin.join(format!("{number}-{name}"));
            match self.disk.rename(path, &place) {
                // Taken by another thread meanwhile.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => number += 1,
                result => break result.map(|()| place),
            }
        };
        let place = moved.map_err(|e| crate::paths::failed(&e, path))?;
        if let Some(limit) = limit.filter(|_| self.purges) {
            purge(bin, limit);
        }
        Ok(place)
    }

    fn recycled(&self, path: &Path, since: i64) -> io::Result<Option<PathBuf>> {
        self.step()?;
        let Some(bin) = &self.bin else {
            return self.disk.recycled(path, since);
        };
        let wanted = path.file_name().unwrap_or_default().to_string_lossy();
        let found = bin
            .as_ref()
            .and_then(|bin| in_bin(bin, |name| name == wanted));
        Ok(found.map(|(_, place)| place))
    }

    fn unrecycle(&self, recycled: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        if self.bin.is_some() {
            return self.disk.rename(recycled, to);
        }
        self.disk.unrecycle(recycled, to)
    }
}

/// More than any item in this folder has. One that is beside the bin keeps its number.
fn next_number(bin: &Path) -> u32 {
    let number = |item: io::Result<fs::DirEntry>| {
        let name = item.ok()?.file_name();
        let name = name.to_str()?;
        let name = name.strip_prefix("~gf-kept-").unwrap_or(name);
        name.split_once('-')?.0.parse::<u32>().ok()
    };
    let numbers = fs::read_dir(bin).into_iter().flatten().filter_map(number);
    numbers.max().map_or(0, |last| last + 1)
}

/// The size of everything in an item.
fn size_of(path: &Path) -> u64 {
    match fs::symlink_metadata(path) {
        Ok(data) if data.is_dir() => {
            let inside = fs::read_dir(path).into_iter().flatten().flatten();
            inside.map(|entry| size_of(&entry.path())).sum()
        }
        Ok(data) => data.len(),
        Err(_) => 0,
    }
}

fn purge(bin: &Path, limit: u64) {
    let number = |path: &Path| {
        let (number, _) = path.file_name()?.to_str()?.split_once('-')?;
        number.parse::<u32>().ok()
    };
    let items = fs::read_dir(bin).into_iter().flatten().flatten();
    let mut items: Vec<_> = items
        .filter_map(|entry| Some((number(&entry.path())?, entry.path())))
        .collect();
    items.sort();
    let mut sum: u64 = items.iter().map(|(_, path)| size_of(path)).sum();
    for (_, path) in items {
        if sum <= limit {
            break;
        }
        sum -= size_of(&path);
        if path.is_dir() {
            fs::remove_dir_all(path).unwrap();
        } else {
            fs::remove_file(path).unwrap();
        }
    }
}

/// The last item in the folder that serves as recycle bin whose name was a certain one.
fn in_bin(bin: &Path, wanted: impl Fn(&str) -> bool) -> Option<(u32, PathBuf)> {
    let number = |item: io::Result<fs::DirEntry>| {
        let path = item.ok()?.path();
        let (number, name) = path.file_name()?.to_str()?.split_once('-')?;
        wanted(name).then_some((number.parse().ok()?, path.clone()))
    };
    fs::read_dir(bin).ok()?.filter_map(number).max()
}
