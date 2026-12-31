//! The recycle bins as one operation uses them.
//!
//! A bin has a limit. When it is exceeded, Windows deletes the oldest items for good, some time
//! later and without asking. Two rules keep an operation from causing that for its own items:
//!
//! - What it puts into the bin of a drive counts together. An item with which that would exceed
//!   the limit is too big, like one that is too big alone, and stays where it is.
//! - What it takes from a bin leaves the bin before anything is put in. Until its turn comes, such
//!   an item is kept beside the others under a name that Windows does not count, see [`aside`].
//!   The journal knows of it, so that a crash loses nothing.

use crate::control::Control;
use crate::disk::{Disk, Facts};
use crate::effects::{Aside, Recorder};
use crate::paths::{failed, shown};
use crate::recycle;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

type Entries = Vec<(OsString, Facts)>;

/// More than any bin has room for.
const UNKNOWN: u64 = 1 << 60;

/// Where an item of the recycle bin waits that will be taken out: in the same folder, so that it
/// stays on its drive and nobody else sees it.
pub fn aside(place: &Path) -> PathBuf {
    let mut name = OsString::from("~gf-kept-");
    name.push(place.file_name().unwrap_or_default());
    place.with_file_name(name)
}

/// What an operation has put into the recycle bins, in all of its attempts.
#[derive(Default)]
pub struct Contents {
    drives: Mutex<HashMap<Option<u64>, Drive>>,
    changed: Condvar,
}

#[derive(Default)]
struct Drive {
    /// Sizes of the items by their places. `None` for one that was not counted yet: as long as
    /// there is only one item, Windows itself compares it with the limit.
    items: HashMap<PathBuf, Option<u64>>,
    /// Sum of the sizes that are known, also of items on their way.
    bytes: u64,
    /// An item is on its way whose size is not known.
    moving: bool,
}

impl Contents {
    /// Releases the memory once there will be no other attempt.
    pub fn forget(&self) {
        *self.lock() = HashMap::new();
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Option<u64>, Drive>> {
        self.drives.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A disk whose recycle bins keep these rules.
pub struct Room<'a> {
    disk: &'a dyn Disk,
    recorder: &'a dyn Recorder,
    control: &'a Control,
    contents: &'a Contents,
    held: Mutex<Held>,
    /// On which drives folders are.
    drives: Mutex<HashMap<PathBuf, Option<u64>>>,
    /// The limits of the bins of drives, which take several calls to read.
    limits: Mutex<HashMap<u64, u64>>,
    /// Some items are beside the bin.
    any: AtomicBool,
}

#[derive(Default)]
struct Held {
    /// Items that will be taken out, and are still in the bin.
    inside: HashMap<Option<u64>, Vec<PathBuf>>,
    /// Places of those that are beside it, with their records.
    beside: HashMap<PathBuf, Option<Vec<u8>>>,
    /// The journal knows of items that are or were to be there.
    noted: bool,
}

impl<'a> Room<'a> {
    pub fn new(
        disk: &'a dyn Disk,
        recorder: &'a dyn Recorder,
        control: &'a Control,
        contents: &'a Contents,
    ) -> Self {
        Self {
            disk,
            recorder,
            control,
            contents,
            held: Mutex::default(),
            drives: Mutex::default(),
            limits: Mutex::default(),
            any: AtomicBool::new(false),
        }
    }

    /// Brings back what was not needed after all. Call it at the end; when it fails, so does the
    /// end of the operation in the journal, and the next recovery does the rest.
    pub fn close(&self) {
        let mut held = self.lock();
        if !held.noted {
            return;
        }
        let mut complete = true;
        for (place, record) in std::mem::take(&mut held.beside) {
            match self.disk.rename(&aside(&place), &place) {
                Ok(()) => recycle::remember(&place, record.as_deref()),
                // Mostly it was needed. On a drive that is gone nothing is found either.
                Err(e) => {
                    let folder = place.parent().unwrap_or(&place);
                    let there = self.disk.facts(folder).is_ok();
                    complete &= there && e.kind() == io::ErrorKind::NotFound;
                }
            }
        }
        self.any.store(false, Ordering::Relaxed);
        if complete && self.recorder.nothing_aside().is_ok() {
            held.noted = false;
        }
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The drive on which the folder of an item is, which is looked up once.
    fn drive(&self, path: &Path) -> Option<u64> {
        let folder = path.parent().unwrap_or(path);
        let lock = || self.drives.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(drive) = lock().get(folder) {
            return *drive;
        }
        let drive = self.disk.volume(folder);
        // An item of a drive that cannot be read now is looked for again.
        if drive.is_some() {
            lock().insert(folder.to_owned(), drive);
        }
        drive
    }

    /// The limit of the bin of a drive, for an item of that drive.
    fn limit(&self, drive: Option<u64>, path: &Path) -> Option<u64> {
        let lock = || self.limits.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(limit) = drive.and_then(|drive| lock().get(&drive).copied()) {
            return Some(limit);
        }
        let limit = self.disk.bin_limit(path)?;
        if let Some(drive) = drive {
            lock().insert(drive, limit);
        }
        Some(limit)
    }

    /// Where an item is now that has this path.
    fn now<'p>(&self, path: &'p Path) -> Cow<'p, Path> {
        if !self.any.load(Ordering::Relaxed) {
            return Cow::Borrowed(path);
        }
        let held = self.lock();
        for above in path.ancestors() {
            if held.beside.contains_key(above) {
                let now = aside(above);
                return Cow::Owned(match path.strip_prefix(above) {
                    Ok(below) if !below.as_os_str().is_empty() => now.join(below),
                    _ => now,
                });
            }
        }
        Cow::Borrowed(path)
    }

    /// Errors name an item as the caller knows it.
    fn told<T>(path: &Path, now: &Path, result: Result<T>) -> Result<T> {
        result.map_err(|error| {
            if path != now && error.path.as_ref().is_some_and(|told| *told == shown(now)) {
                return error.at(shown(path));
            }
            error
        })
    }

    /// Takes the items out of the bin of a drive that will be needed, and those of which nobody
    /// knows on which drive they are.
    fn make_way(&self, drive: Option<u64>) -> Result<()> {
        self.make_way_on(drive)?;
        drive.map_or(Ok(()), |_| self.make_way_on(None))
    }

    fn make_way_on(&self, drive: Option<u64>) -> Result<()> {
        let mut held = self.lock();
        let Some(mut places) = held.inside.remove(&drive) else {
            return Ok(());
        };
        places.retain(|place| self.disk.facts(place).is_ok());
        let known = places.iter().map(|place| Aside {
            place: place.clone(),
            volume: drive,
            record: recycle::record(place),
        });
        let known: Vec<_> = known.collect();
        if known.is_empty() {
            return Ok(());
        }
        held.noted = true;
        let mut result = self.recorder.set_aside(&known);
        let mut records: HashMap<_, _> = (known.into_iter())
            .map(|item| (item.place, item.record))
            .collect();
        while result.is_ok()
            && let Some(place) = places.pop()
        {
            if let Err(error) = self.control.check() {
                places.push(place);
                result = Err(error);
                break;
            }
            let record = records.remove(&place).flatten();
            match self.disk.rename(&place, &aside(&place)) {
                Ok(()) => {
                    held.beside.insert(place, record);
                    self.any.store(true, Ordering::Relaxed);
                }
                // Somebody else took it.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    result = Err(failed(&e, &place));
                    places.push(place);
                }
            }
        }
        if !places.is_empty() {
            // The next item cannot go to the bin before that has worked either.
            held.inside.insert(drive, places);
        }
        result
    }

    /// Counts an item that is about to go to the bin. `None` when its size does not matter yet.
    fn count(&self, drive: Option<u64>, path: &Path, limit: u64) -> Result<Option<u64>> {
        let changed = &self.contents.changed;
        let mut drives = changed
            .wait_while(self.contents.lock(), |drives| {
                drives.get(&drive).is_some_and(|drive| drive.moving)
            })
            .unwrap_or_else(|e| e.into_inner());
        let drive = drives.entry(drive).or_default();
        if drive.items.is_empty() && drive.bytes == 0 {
            drive.moving = true;
            return Ok(None);
        }
        self.measure(drive)?;
        let left = limit.saturating_sub(drive.bytes);
        let size = size_up_to(self.disk, path, left, &mut || self.control.check())?;
        let Some(size) = size else {
            return Err(ErrorInfo::new(ErrorCode::NoRecycleBin).at(shown(path)));
        };
        drive.bytes += size;
        Ok(Some(size))
    }

    /// Finds out the sizes of what is in the bin that are not known.
    fn measure(&self, drive: &mut Drive) -> Result<()> {
        for (place, size) in &mut drive.items {
            if size.is_none() {
                let found = size_up_to(self.disk, place, u64::MAX, &mut || self.control.check());
                let found = match found {
                    // Not there any more.
                    Err(error) if error.code == ErrorCode::NotFound => Some(0),
                    found => found?,
                };
                // What cannot be read leaves room for nothing else.
                let found = found.unwrap_or(UNKNOWN);
                *size = Some(found);
                drive.bytes = drive.bytes.saturating_add(found);
            }
        }
        Ok(())
    }

    /// Notes what became of an item that was counted.
    fn arrived(&self, drive: Option<u64>, size: Option<u64>, place: Option<&Path>) {
        let mut drives = self.contents.lock();
        let drive = drives.entry(drive).or_default();
        if size.is_none() {
            drive.moving = false;
            self.contents.changed.notify_all();
        }
        match place {
            Some(place) => {
                drive.items.insert(place.to_owned(), size);
            }
            None => drive.bytes -= size.unwrap_or_default(),
        }
    }
}

/// The size of everything in an item, unless that is more than `most` or a folder in it cannot be
/// read. Windows counts what a file contains, not what it takes on the drive.
fn size_up_to(
    disk: &dyn Disk,
    path: &Path,
    most: u64,
    step: &mut dyn FnMut() -> Result<()>,
) -> Result<Option<u64>> {
    let facts = disk.facts(path).map_err(|e| failed(&e, path))?;
    let mut sum = facts.size;
    let mut folders = vec![];
    folders.extend(facts.is_folder().then(|| path.to_owned()));
    while let Some(folder) = folders.pop().filter(|_| sum <= most) {
        step()?;
        let Ok(found) = disk.list(&folder) else {
            return Ok(None);
        };
        for (name, facts) in found {
            sum = sum.saturating_add(facts.size);
            if facts.is_folder() {
                folders.push(folder.join(name));
            }
        }
    }
    Ok(Some(sum).filter(|sum| *sum <= most))
}

/// Whether a recycle bin with this limit, see [`Disk::bin_limit`], takes an item with everything
/// inside.
pub fn fits(
    disk: &dyn Disk,
    path: &Path,
    limit: Option<u64>,
    step: &mut dyn FnMut() -> Result<()>,
) -> bool {
    limit.is_some_and(|most| size_up_to(disk, path, most, step).is_ok_and(|size| size.is_some()))
}

impl Disk for Room<'_> {
    fn recycle(&self, path: &Path) -> Result<PathBuf> {
        let drive = self.drive(path);
        let Some(limit) = self.limit(drive, path) else {
            // Refuses.
            return self.disk.recycle(path);
        };
        let size = self.count(drive, path, limit)?;
        let ready = self.make_way(drive).map_err(|e| e.at(shown(path)));
        let recycled = ready.and_then(|()| self.disk.recycle(path));
        self.arrived(drive, size, recycled.as_deref().ok());
        recycled
    }

    /// What is left after the items of this operation.
    fn bin_limit(&self, path: &Path) -> Option<u64> {
        let drive = self.drive(path);
        let limit = self.limit(drive, path)?;
        let mut drives = self.contents.lock();
        if drives.values().all(|drive| drive.items.is_empty()) {
            return Some(limit);
        }
        let Some(drive) = drives.get_mut(&drive) else {
            return Some(limit);
        };
        let _ = self.measure(drive);
        Some(limit.saturating_sub(drive.bytes))
    }

    fn unrecycle(&self, recycled: &Path, to: &Path) -> io::Result<()> {
        let beside = self.any.load(Ordering::Relaxed) && {
            let mut held = self.lock();
            match held.beside.remove(recycled) {
                Some(record) => {
                    // Nothing else is put into the bin before it has left.
                    if let Err(e) = self.disk.rename(&aside(recycled), recycled) {
                        held.beside.insert(recycled.to_owned(), record);
                        return Err(e);
                    }
                    recycle::remember(recycled, record.as_deref());
                    true
                }
                None => false,
            }
        };
        let result = self.disk.unrecycle(recycled, to);
        if result.is_ok() {
            for drive in self.contents.lock().values_mut() {
                if let Some(size) = drive.items.remove(recycled) {
                    drive.bytes -= size.unwrap_or_default();
                }
            }
        } else if beside {
            self.hold(&[recycled.to_owned()]);
        }
        result
    }

    fn hold(&self, places: &[PathBuf]) {
        let mut held = self.lock();
        let known: HashSet<PathBuf> = held.inside.values().flatten().cloned().collect();
        for place in places {
            if !known.contains(place) {
                let drive = self.drive(place);
                held.inside.entry(drive).or_default().push(place.clone());
            }
        }
    }

    fn facts(&self, path: &Path) -> io::Result<Facts> {
        self.disk.facts(&self.now(path))
    }
    fn volume(&self, path: &Path) -> Option<u64> {
        self.disk.volume(&self.now(path))
    }
    fn free(&self, folder: &Path) -> Option<u64> {
        self.disk.free(folder)
    }
    fn list(&self, folder: &Path) -> io::Result<Entries> {
        self.disk.list(&self.now(folder))
    }
    fn list_followed(&self, folder: &Path) -> io::Result<Entries> {
        self.disk.list_followed(&self.now(folder))
    }
    fn list_judged(&self, folder: &Path, judged: &Facts) -> Result<Entries> {
        let now = self.now(folder);
        Self::told(folder, &now, self.disk.list_judged(&now, judged))
    }
    fn judge(&self, path: &Path, judged: &Facts) -> Result<()> {
        let now = self.now(path);
        Self::told(path, &now, self.disk.judge(&now, judged))
    }
    fn create_folder(&self, path: &Path, like: Option<&Path>) -> io::Result<()> {
        let like = like.map(|like| self.now(like));
        self.disk.create_folder(path, like.as_deref())
    }
    fn copy(&self, from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        let now = self.now(from);
        Self::told(from, &now, self.disk.copy(&now, to, step))
    }
    fn flush(&self, files: &[&Path]) -> io::Result<()> {
        self.disk.flush(files)
    }
    fn keeps_all(&self, original: &Path, copy: &Path) -> io::Result<bool> {
        self.disk.keeps_all(&self.now(original), copy)
    }
    fn same_contents(
        &self,
        a: &Path,
        b: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        let now = self.now(a);
        Self::told(a, &now, self.disk.same_contents(&now, &self.now(b), step))
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.disk.rename(&self.now(from), to)
    }
    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.disk.replace(&self.now(from), to)
    }
    fn finish_folder(&self, path: &Path, like: &Facts) -> io::Result<()> {
        self.disk.finish_folder(path, like)
    }
    fn set_attributes(&self, path: &Path, attributes: u32) -> io::Result<()> {
        self.disk.set_attributes(&self.now(path), attributes)
    }
    fn set_attributes_judged(&self, path: &Path, judged: &Facts, attributes: u32) -> Result<()> {
        let now = self.now(path);
        let result = self.disk.set_attributes_judged(&now, judged, attributes);
        Self::told(path, &now, result)
    }
    fn remove_file(&self, path: &Path, expected: &Facts) -> Result<()> {
        let now = self.now(path);
        Self::told(path, &now, self.disk.remove_file(&now, expected))
    }
    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        self.disk.remove_folder(&self.now(path))
    }
    fn remove_folder_judged(&self, path: &Path, judged: &Facts) -> Result<()> {
        let now = self.now(path);
        Self::told(path, &now, self.disk.remove_folder_judged(&now, judged))
    }
    fn recycled(&self, path: &Path, since: i64) -> io::Result<Option<PathBuf>> {
        self.disk.recycled(path, since)
    }
}
