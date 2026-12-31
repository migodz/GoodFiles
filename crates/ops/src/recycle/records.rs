//! What the recycle bin of a drive contains, by its files.

use super::{Recycled, origin, record_of, user};
use crate::disk::{Disk, Facts};
use crate::names::from_wide;
use crate::paths::{exact, failed};
use gf_contracts::ErrorCode;
use gf_runtime::Result;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::SystemTime;

/// Runs again and again during long work, and can end it.
pub type Check<'a> = &'a (dyn Fn() -> Result<()> + Sync);

/// Folders that keep the deleted items of this user: its own one, and the one of drives without
/// users, such as memory sticks.
pub fn folders(root: &Path) -> Vec<PathBuf> {
    let bin = root.join(super::BIN);
    let own = user().map(|user| bin.join(user));
    own.into_iter().chain([bin]).collect()
}

/// Changes when an item is put into the bin or taken out.
#[derive(Clone, PartialEq, Eq)]
pub struct Stamp {
    folders: Vec<Option<SystemTime>>,
    /// Says what the folders list. `None` where their dates are enough.
    entries: Option<u64>,
}

pub fn stamp(root: &Path) -> Stamp {
    let folders = folders(root);
    let changed = |folder: &PathBuf| std::fs::metadata(folder).ok()?.modified().ok();
    Stamp {
        entries: (!keeps_dates(root)).then(|| entries(&folders)),
        folders: folders.iter().map(changed).collect(),
    }
}

/// The names and dates of everything in these folders as one number. No file is opened.
fn entries(folders: &[PathBuf]) -> u64 {
    let mut hash = DefaultHasher::new();
    for folder in folders {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let written = entry.metadata().and_then(|facts| facts.modified()).ok();
            (entry.file_name(), written).hash(&mut hash);
        }
        // Where the next folder begins.
        hash.write_u8(0);
    }
    hash.finish()
}

/// Whether a folder of this drive has a new date when something is put into it or taken out.
/// FAT32 and exFAT leave it as it is.
#[cfg(windows)]
use super::drives::keeps_dates;

/// For development and tests: as if every drive were such a memory stick.
#[cfg(not(windows))]
fn keeps_dates(_: &Path) -> bool {
    false
}

/// An `$I…` file whose item is there.
pub struct Record {
    pub path: PathBuf,
    place: PathBuf,
    folder: bool,
    pub written: Option<SystemTime>,
}

impl Record {
    pub fn read(&self) -> Option<Recycled> {
        let (size, deleted, original) = origin(&std::fs::read(&self.path).ok()?)?;
        Some(Recycled {
            place: self.place.clone(),
            original: exact(Path::new(&from_wide(&original))).ok()?,
            folder: self.folder,
            size,
            deleted,
        })
    }
}

/// Finds the records of a drive. What the folder says about its items is enough for that, none
/// of them is opened.
pub fn records(root: &Path, check: Check<'_>) -> Result<Vec<Record>> {
    /// A record is small; anything else is not one.
    const LONGEST: u64 = 0x2_0000;
    let mut found = vec![];
    for folder in folders(root) {
        let mut items = HashMap::new();
        let mut records = vec![];
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            check()?;
            let (Ok(name), Ok(facts)) = (entry.file_name().into_string(), entry.metadata()) else {
                continue;
            };
            let Some((start, ending)) = name.split_at_checked(2) else {
                continue;
            };
            let ending = ending.to_ascii_uppercase();
            if start.eq_ignore_ascii_case("$R") {
                // Also a link to a folder, as Windows shows it.
                let link = facts.is_symlink() && entry.path().is_dir();
                items.insert(ending, (entry.path(), facts.is_dir() || link));
            } else if start.eq_ignore_ascii_case("$I") && facts.len() <= LONGEST {
                records.push((ending, entry.path(), facts.modified().ok()));
            }
        }
        found.extend(records.into_iter().filter_map(|(ending, path, written)| {
            let (place, folder) = items.remove(&ending)?;
            Some(Record {
                path,
                place,
                folder,
                written,
            })
        }));
    }
    Ok(found)
}

/// Contents of the bin of one drive, and when each record was written.
#[derive(Default, Clone)]
pub struct Contents {
    pub items: Arc<Vec<Recycled>>,
    written: Arc<Vec<Option<SystemTime>>>,
}

/// Reads what `before` does not have yet. A record is written once.
pub fn read(root: &Path, before: &Contents, check: Check<'_>) -> Result<Contents> {
    #[cfg(windows)]
    let _quiet = crate::com::Quiet::new();
    let known: HashMap<&Path, usize> = (before.items.iter().enumerate())
        .map(|(number, item)| (&*item.place, number))
        .collect();
    let mut items = vec![];
    let mut written = vec![];
    let mut new = vec![];
    for record in records(root, check)? {
        match known.get(&*record.place) {
            Some(&number) if before.written[number] == record.written => {
                items.push(before.items[number].clone());
                written.push(record.written);
            }
            _ => new.push(record),
        }
    }
    for (record, item) in read_all(&new, check)? {
        items.push(item);
        written.push(new[record].written);
    }
    Ok(Contents {
        items: Arc::new(items),
        written: Arc::new(written),
    })
}

/// Reads records, each with its position. Opening a file takes most of the time, and several
/// can be opened at once.
pub fn read_all(records: &[Record], check: Check<'_>) -> Result<Vec<(usize, Recycled)>> {
    const THREADS: usize = 8;
    /// Fewer are not worth a thread.
    const SHARE: usize = 32;
    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, Recycled)>> {
        #[cfg(windows)]
        let _quiet = crate::com::Quiet::new();
        let mut items = vec![];
        loop {
            let number = next.fetch_add(1, Relaxed);
            let Some(record) = records.get(number) else {
                return Ok(items);
            };
            check()?;
            items.extend(record.read().map(|item| (number, item)));
        }
    };
    std::thread::scope(|scope| {
        let more = 1..THREADS.min(records.len().div_ceil(SHARE));
        let start = |_| std::thread::Builder::new().spawn_scoped(scope, work).ok();
        let helpers: Vec<_> = more.filter_map(start).collect();
        let mut items = work()?;
        for helper in helpers {
            items.extend(helper.join().map_err(|_| ErrorCode::Internal)??);
        }
        Ok(items)
    })
}

/// What is in the bins of these drives now, to be read later with [`read_listed`]. That is
/// quick, because no file is opened.
pub fn listed(roots: &[PathBuf]) -> Result<Vec<Record>> {
    #[cfg(windows)]
    let _quiet = crate::com::Quiet::new();
    let mut found = vec![];
    for root in roots {
        found.extend(records(root, &|| Ok(()))?);
    }
    Ok(found)
}

/// Reads what is still there of these records, most recently deleted first.
pub fn read_listed(records: &[Record], check: Check<'_>) -> Result<Vec<Recycled>> {
    check()?;
    let found = read_all(records, check)?.into_iter();
    let mut found: Vec<_> = found.map(|(_, item)| item).collect();
    found.sort_by(|a, b| (b.deleted, &b.place).cmp(&(a.deleted, &a.place)));
    Ok(found)
}

/// Deletes an item of the bin with its record. `step` runs before each file and can end the
/// work; what is left then stays in the bin.
pub fn delete(disk: &dyn Disk, place: &Path, step: &mut dyn FnMut() -> Result<()>) -> Result<()> {
    match remove(disk, place, step) {
        // Somebody else deleted or restored it meanwhile.
        Err(error) if error.code == ErrorCode::NotFound && is_gone(disk, place) => {}
        result => result?,
    }
    if let Some(record) = record_of(place)
        && let Ok(facts) = disk.facts(&record)
    {
        // Windows ignores a record without its item.
        let _ = disk.remove_file(&record, &facts);
    }
    Ok(())
}

fn is_gone(disk: &dyn Disk, path: &Path) -> bool {
    let facts = disk.facts(path);
    facts.is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

/// Never follows links: only the link itself is deleted. Folders can lie in each other many
/// thousand times, too deep for a function that calls itself.
pub fn remove(disk: &dyn Disk, path: &Path, step: &mut dyn FnMut() -> Result<()>) -> Result<()> {
    struct Open {
        path: PathBuf,
        facts: Facts,
        entries: std::vec::IntoIter<(std::ffi::OsString, Facts)>,
    }
    let mut open: Vec<Open> = vec![];
    let facts = disk.facts(path).map_err(|e| failed(&e, path))?;
    let mut next = Some((path.to_owned(), facts));
    loop {
        if let Some((path, facts)) = next.take() {
            step()?;
            if facts.is_folder() {
                let entries = disk.list_judged(&path, &facts)?.into_iter();
                open.push(Open {
                    path,
                    facts,
                    entries,
                });
            } else {
                match disk.remove_file(&path, &facts) {
                    // A folder can list an old size and date of a file.
                    Err(error) if error.code == ErrorCode::Changed => {
                        let now = disk.facts(&path).map_err(|e| failed(&e, &path))?;
                        now.must_be(&facts, &path)?;
                        disk.remove_file(&path, &now)?;
                    }
                    result => result?,
                }
            }
        }
        let Some(folder) = open.last_mut() else {
            return Ok(());
        };
        if let Some((name, facts)) = folder.entries.next() {
            next = Some((folder.path.join(name), facts));
        } else if let Some(folder) = open.pop() {
            disk.remove_folder_judged(&folder.path, &folder.facts)?;
        }
    }
}

/// The item that came from `original` and was recycled last, but not before `since` (units of
/// 100 ns since 1601). Something older of that name is another item.
pub fn latest(root: &Path, original: &Path, since: i64) -> io::Result<Option<PathBuf>> {
    /// The clock from which Windows takes the time of deletion goes in steps.
    const STEP: i64 = 20 * 10_000;
    /// Dates of files are that coarse on FAT.
    const COARSE: i64 = 2 * 10_000_000;
    #[cfg(windows)]
    let _quiet = crate::com::Quiet::new();
    if let Some(own) = folders(root).first()
        && let Err(e) = std::fs::read_dir(own)
        // It is created when the first item is deleted.
        && e.kind() != io::ErrorKind::NotFound
    {
        return Err(e);
    }
    let mut records = records(root, &|| Ok(())).map_err(|_| io::Error::other("cancelled"))?;
    records.sort_by_key(|record| std::cmp::Reverse(record.written));
    let wanted = crate::names::key(original.as_os_str());
    let units = |written: Option<SystemTime>| {
        let since_1970 = written?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        let units = i64::try_from(since_1970.as_nanos() / 100).ok()?;
        units.checked_add(crate::disk::since_1601(0))
    };
    Ok(records
        .into_iter()
        // A record is written once, when the item is deleted.
        .take_while(|record| {
            units(record.written).is_none_or(|written| written.saturating_add(COARSE) >= since)
        })
        .filter_map(|record| record.read())
        .find(|item| {
            item.deleted.saturating_add(STEP) >= since
                && crate::names::key(item.original.as_os_str()) == wanted
        })
        .map(|item| item.place))
}
