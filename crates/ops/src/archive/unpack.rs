use super::steady::{Steady, again, halt_for_space, patiently};
use super::{
    Data, Entry, Format, Kind, MOST_ENTRIES, MOST_NAMES, Tally, Visit, read, receive, safe, system,
};
use crate::control::Control;
use crate::names;
use crate::paths::failed;
use gf_contracts::{ErrorCode, ErrorInfo, Secret};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

#[derive(Debug, Default)]
pub struct Unpacked {
    pub files: usize,
    /// Entries that are missing in the folder; `path` is the one in the archive.
    pub failed: Vec<ErrorInfo>,
    /// Their positions, for [`Again`].
    pub failed_at: HashSet<usize>,
    pub renamed: Vec<Renamed>,
    /// The archive is damaged, and what follows the unpacked entries is lost.
    pub damaged: Option<ErrorInfo>,
}

/// An entry got a different name because Windows does not accept the original one, or because
/// another entry has it already.
#[derive(Debug, PartialEq, Eq)]
pub struct Renamed {
    /// Path in the archive.
    pub from: String,
    /// Path in the target folder.
    pub to: PathBuf,
}

/// Unpacks a part of what was unpacked before, to the same places. Paths in the archive could not
/// tell which part, because several entries can have one path.
#[derive(Clone, Default)]
pub struct Again {
    /// Files and folders by the place that they had below the target folder; the empty path
    /// stands for everything.
    pub places: HashSet<PathBuf>,
    /// [`Unpacked::failed_at`] of the first time.
    pub failed_at: HashSet<usize>,
}

/// Protects against archives that are small and unpack to far more than anyone expects.
///
/// An archive may unpack to the largest of three amounts: `allowed`, `ratio` times its own size,
/// and half of what was free on the drive. Files with long runs of the same byte, such as disk
/// images, get far beyond every ratio in 7z, bzip2 and Zstandard. No size that the archive states
/// tells them from an attack, but both do no harm as long as the drive does not fill up.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub entries: usize,
    /// Bytes of all names that are kept.
    pub names: usize,
    /// Deflate reaches 1032.
    pub ratio: u64,
    /// The ratio says nothing about small amounts.
    pub allowed: u64,
    /// How much may be decoded without being written, to reach chosen files.
    pub skipped: u64,
    pub space: fn(&Path) -> Option<system::Space>,
}

pub(super) const LIMITS: Limits = Limits {
    entries: MOST_ENTRIES,
    names: MOST_NAMES,
    ratio: 2000,
    allowed: 1 << 30,
    skipped: 1 << 40,
    space: system::space,
};

/// Free space is looked up again after so many bytes at the latest.
const STEP: u64 = 32 << 20;

/// The files and folders that somebody chose by their listed path.
struct Chosen(HashSet<String>);

impl Chosen {
    fn new(entries: &[String]) -> Self {
        Self(entries.iter().map(|path| safe::plain(path)).collect())
    }

    /// Nothing is chosen, which means everything.
    fn is_all(&self) -> bool {
        self.0.is_empty()
    }

    /// The chosen path that includes this one: itself or a folder above it.
    fn above<'a>(&self, path: &'a str) -> Option<&'a str> {
        let ends = path.match_indices('/').map(|(at, _)| at);
        ends.chain([path.len()])
            .map(|end| &path[..end])
            .find(|above| self.0.contains(*above))
    }

    fn includes(&self, path: &str) -> bool {
        self.is_all() || self.above(path).is_some()
    }
}

/// Fails with `passwordRequired` when one of the chosen entries is encrypted and the password is
/// missing or wrong. This takes little time, whatever the size of the archive, so users can be
/// asked for the password before anything else. With many encrypted files it can take a part of
/// the time for unpacking, because each one can have a password of its own.
///
/// Damage in the first bytes of a file cannot be told from another password.
///
/// A wrong password can pass in rare cases: one of 256 with the older encryption of ZIP and a
/// large file that is not compressed, and with 7z when such a file is not compressed. Unpacking
/// finds that out at the checksum, and fails as a whole.
pub fn unlock(
    archive: &Path,
    entries: &[String],
    password: Option<&Secret>,
    control: &Control,
) -> Result<()> {
    /// Ends the reading at the first entry, where the password was checked already.
    struct Lock(Chosen, bool);

    impl Visit for Lock {
        fn wants(&self, entry: &Entry) -> bool {
            self.0.includes(&entry.path)
        }

        fn checks_only(&self) -> bool {
            true
        }

        fn entry(&mut self, _entry: &Entry, _data: &mut Data<'_>) -> Result<()> {
            self.1 = true;
            Err(ErrorCode::Internal.into())
        }
    }

    let format = Format::detect(archive)?;
    if !matches!(format, Format::Zip | Format::SevenZip) {
        return Ok(());
    }
    let mut lock = Lock(Chosen::new(entries), false);
    match read(archive, format, password, (control, true), &mut lock) {
        Err(error) if !lock.1 || error.code == ErrorCode::Cancelled => Err(error),
        _ => Ok(()),
    }
}

/// Unpacks into an empty folder that nothing else uses.
///
/// `entries` chooses files and folders by their listed path; without any, everything is
/// unpacked. Entries that fail do not stop the others. An error means that the folder is
/// incomplete and should be removed: cancelled, no space left, over a limit, or not a readable
/// archive at all. It is `passwordRequired` when the password is missing or wrong for any of the
/// entries. After [`unlock`] that hardly ever happens; without it, files that have another password
/// than the first ones are only found when others were written.
///
/// Waits when the drive is full or a connection is lost.
///
/// Files can be read-only afterwards, because attributes are restored. Hidden files become visible.
pub fn unpack(
    archive: &Path,
    into: &Path,
    entries: &[String],
    password: Option<&Secret>,
    control: &Control,
) -> Result<Unpacked> {
    unpack_within(archive, into, entries, password, control, LIMITS, None)
}

/// Like [`unpack`] with the same archive and `entries`, but only for some of the results.
pub fn unpack_again(
    archive: &Path,
    into: &Path,
    entries: &[String],
    password: Option<&Secret>,
    control: &Control,
    again: &Again,
) -> Result<Unpacked> {
    let again = Some(again);
    unpack_within(archive, into, entries, password, control, LIMITS, again)
}

pub(super) fn unpack_within(
    archive: &Path,
    into: &Path,
    entries: &[String],
    password: Option<&Secret>,
    control: &Control,
    limits: Limits,
    only: Option<&Again>,
) -> Result<Unpacked> {
    let size = again(control, archive, || fs::metadata(archive))
        .map_err(|e| failed(&e, archive))?
        .len();
    let free = (limits.space)(into).map_or(0, |space| space.free);
    let mut staging = Staging {
        into,
        control,
        allowed: limits
            .allowed
            .max(size.saturating_mul(limits.ratio))
            .max(free / 2),
        limits,
        only,
        position: 0,
        chosen: Chosen::new(entries),
        found: HashSet::new(),
        taken: HashMap::new(),
        folders: Vec::new(),
        mark: system::mark(archive),
        tally: Tally::default(),
        written: 0,
        skipped: 0,
        look_at: 0,
        fatal: false,
        result: Unpacked::default(),
    };
    let format = patiently(control, archive, || Format::detect(archive))?;
    if let Err(error) = read(archive, format, password, (control, true), &mut staging) {
        // What was unpacked before the damage is worth keeping.
        if staging.fatal || staging.result.files == 0 || error.code != ErrorCode::Corrupt {
            return Err(error);
        }
        staging.result.damaged = Some(error);
    }
    Ok(staging.finish())
}

struct Staging<'a> {
    into: &'a Path,
    control: &'a Control,
    limits: Limits,
    only: Option<&'a Again>,
    /// Entries so far.
    position: usize,
    allowed: u64,
    chosen: Chosen,
    found: HashSet<String>,
    /// What exists, by the folder and the key of the name.
    taken: HashMap<(Place, Box<[u16]>), Spot>,
    folders: Vec<Folder>,
    mark: Option<Vec<u8>>,
    /// Entries, and folders that no entry mentions.
    tally: Tally,
    written: u64,
    skipped: u64,
    /// Free space is looked up again when so much is written.
    look_at: u64,
    /// The error concerns the whole operation.
    fatal: bool,
    result: Unpacked,
}

/// A folder by its place in [`Staging::folders`]; `None` is the one that is unpacked into. Whole
/// paths for a million deep folders would not fit into memory.
type Place = Option<usize>;

struct Folder {
    parent: Place,
    name: Box<str>,
    /// Date and attributes are set at the end, because every new file changes the date.
    entry: Option<(Option<SystemTime>, u32)>,
}

struct Spot {
    /// `None` for a file.
    folder: Place,
    /// The number that the next file with this name gets.
    next: u32,
}

impl Spot {
    fn new(folder: Place) -> Self {
        Self { folder, next: 2 }
    }
}

impl Visit for Staging<'_> {
    fn wants(&self, entry: &Entry) -> bool {
        self.chosen.includes(&entry.path)
    }

    fn entry(&mut self, entry: &Entry, data: &mut Data<'_>) -> Result<()> {
        self.control.check()?;
        let position = self.position;
        self.position += 1;
        self.count_entry(entry.path.len())?;
        if !self.chosen.is_all() {
            let Some(choice) = self.chosen.above(&entry.path).map(str::to_owned) else {
                return Ok(());
            };
            self.found.insert(choice);
        }
        if self
            .only
            .is_some_and(|only| only.failed_at.contains(&position))
        {
            return Ok(());
        }
        match self.place(entry, data) {
            Err(error) if self.fatal => Err(error),
            // Better nothing than a part, which would be in the way of the next attempt.
            Err(error) if error.code == ErrorCode::PasswordRequired => {
                self.fatal = true;
                Err(error)
            }
            Err(error) => {
                self.result.failed.push(error.at(&entry.path));
                self.result.failed_at.insert(position);
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    }

    fn skip(&mut self, bytes: u64) -> Result<()> {
        self.skipped = self.skipped.saturating_add(bytes);
        if self.skipped > self.limits.skipped {
            return Err(self.stop(ErrorCode::TooLarge));
        }
        Ok(())
    }
}

impl Staging<'_> {
    fn stop(&mut self, code: ErrorCode) -> ErrorInfo {
        self.fatal = true;
        code.into()
    }

    fn count_entry(&mut self, name: usize) -> Result<()> {
        let counted = self
            .tally
            .add(name, (self.limits.entries, self.limits.names));
        counted.inspect_err(|_| self.fatal = true)
    }

    fn place(&mut self, entry: &Entry, data: &mut Data<'_>) -> Result<()> {
        let mut parts = safe::parts(&entry.path)?;
        match entry.kind {
            Kind::Special => Err(ErrorCode::Unsupported.into()),
            Kind::Folder if parts.is_empty() => Ok(()),
            Kind::Folder => {
                let place = self.folder(&entry.path, &parts)?;
                if let Some(folder) = place.and_then(|place| self.folders.get_mut(place)) {
                    folder.entry = Some((entry.modified, entry.attributes));
                }
                Ok(())
            }
            Kind::File => {
                let last = parts.pop().ok_or(ErrorCode::InvalidName)?;
                let folder = self.folder(&entry.path, &parts)?;
                let name = self.free(folder, &last.name);
                let path = self.path(folder).join(&name);
                if !self.is_wanted(&path) {
                    // Keeps its name, so that the others get theirs.
                    self.taken.insert((folder, key(&name)), Spot::new(None));
                    return Ok(());
                }
                self.file(&path, entry, data)?;
                if last.changed || name != last.name {
                    self.renamed(entry.path.clone(), &path)?;
                }
                self.taken.insert((folder, key(&name)), Spot::new(None));
                self.result.files += 1;
                self.control.finished_item();
                Ok(())
            }
        }
    }

    fn is_wanted(&self, path: &Path) -> bool {
        self.only.is_none_or(|only| {
            let place = path.strip_prefix(self.into).unwrap_or(path);
            place.ancestors().any(|above| only.places.contains(above))
        })
    }

    fn path(&self, folder: Place) -> PathBuf {
        let mut names = Vec::new();
        let mut above = folder.and_then(|place| self.folders.get(place));
        while let Some(folder) = above {
            names.push(&*folder.name);
            above = folder.parent.and_then(|place| self.folders.get(place));
        }
        let mut path = self.into.to_owned();
        path.extend(names.into_iter().rev());
        path
    }

    /// Both paths are whole, so a folder below many others takes up far more than its name.
    fn renamed(&mut self, from: String, to: &Path) -> Result<()> {
        let to = to.strip_prefix(self.into).unwrap_or(to).to_owned();
        self.tally.names += from.len() + to.as_os_str().len();
        if self.tally.names > self.limits.names {
            return Err(self.stop(ErrorCode::TooLarge));
        }
        self.result.renamed.push(Renamed { from, to });
        Ok(())
    }

    /// Finds or creates a folder.
    fn folder(&mut self, path: &str, parts: &[safe::Part]) -> Result<Place> {
        let mut folder = None;
        for (depth, part) in parts.iter().enumerate() {
            let spot = (folder, key(&part.name));
            match self.taken.get(&spot) {
                Some(Spot { folder: None, .. }) => return Err(ErrorCode::AlreadyExists.into()),
                Some(found) => {
                    folder = found.folder;
                    continue;
                }
                None => {}
            }
            self.count_entry(part.name.len())?;
            let new = self.path(folder).join(&part.name);
            again(self.control, &new, || fs::create_dir(&new))
                .map_err(|e| self.failed(&e, &new))?;
            if part.changed {
                let mut from = safe::plain(path);
                if let Some((end, _)) = from.match_indices('/').nth(depth) {
                    from.truncate(end);
                }
                self.renamed(from, &new)?;
            }
            self.folders.push(Folder {
                parent: folder,
                name: part.name.as_str().into(),
                entry: None,
            });
            folder = Some(self.folders.len() - 1);
            self.taken.insert(spot, Spot::new(folder));
        }
        Ok(folder)
    }

    /// A name for a new file. When another entry has it, or one that differs only in case, the
    /// file gets a number.
    fn free(&mut self, folder: Place, name: &str) -> String {
        let wanted = (folder, key(name));
        let mut next = match self.taken.get(&wanted) {
            Some(spot) => spot.next,
            None => return name.to_owned(),
        };
        loop {
            let numbered = names::numbered(OsStr::new(name), false, next);
            let numbered = numbered.to_string_lossy();
            next += 1;
            if !self.taken.contains_key(&(folder, key(&numbered))) {
                if let Some(spot) = self.taken.get_mut(&wanted) {
                    spot.next = next;
                }
                return numbered.into_owned();
            }
        }
    }

    fn file(&mut self, path: &Path, entry: &Entry, data: &mut Data<'_>) -> Result<()> {
        // Never follows or replaces something that exists.
        let rest = Arc::new(AtomicU64::new(entry.size.unwrap_or_default()));
        let file = Steady::create(path, self.control, rest.clone());
        let mut file = file.map_err(|e| self.failed(&e, path))?;
        let mut written = 0;
        let result = receive(data, &mut |data| {
            let bytes = data.len() as u64;
            // What the archive says about the size is not trusted, only told.
            let size = entry.size.unwrap_or_default();
            let left = size.saturating_sub(written).max(bytes);
            rest.store(left, Ordering::Relaxed);
            self.count_bytes(bytes, left)?;
            written += bytes;
            let moved = self.control.moved(bytes);
            moved.inspect_err(|_| self.fatal = true)?;
            file.write_all(data).map_err(|e| self.failed(&e, path))
        });
        if let Err(error) = result {
            drop(file);
            let _ = fs::remove_file(path);
            self.control.forget(written);
            return Err(error);
        }
        if let Some(mark) = &self.mark {
            system::set_mark(path, mark);
        }
        if let Some(modified) = entry.modified {
            // Some dates of an archive do not exist on this file system.
            let _ = file.file().set_modified(modified);
        }
        drop(file);
        self.set_attributes(path, entry.attributes);
        Ok(())
    }

    fn set_attributes(&self, path: &Path, attributes: u32) {
        let attributes = attributes & !system::HIDDEN;
        if attributes != 0 {
            system::set_attributes(path, attributes);
        }
    }

    /// `left` bytes of the file are still to be written, these included.
    fn count_bytes(&mut self, bytes: u64, left: u64) -> Result<()> {
        self.written += bytes;
        if self.written > self.allowed {
            return Err(self.stop(ErrorCode::TooLarge));
        }
        if self.written >= self.look_at {
            self.look_at = self.written + STEP;
            while let Some(space) = (self.limits.space)(self.into) {
                // A full system drive makes Windows and other applications fail.
                let kept = (space.total / 100).min(2 * STEP);
                if let Some(more) = space.free.checked_sub(kept + bytes) {
                    // On a small drive less than a step may be left.
                    self.look_at = self.written + (more / 2).min(STEP);
                    break;
                }
                let left = left.min(self.allowed);
                let missing = (kept + left.max(bytes)).saturating_sub(space.free);
                let halted = halt_for_space(self.control, self.into, missing);
                halted.inspect_err(|_| self.fatal = true)?;
            }
        }
        Ok(())
    }

    fn failed(&mut self, error: &std::io::Error, path: &Path) -> ErrorInfo {
        let error = failed(error, path);
        self.fatal |= error.code == ErrorCode::DiskFull;
        error
    }

    fn finish(mut self) -> Unpacked {
        for (place, folder) in self.folders.iter().enumerate().rev() {
            let Some((modified, attributes)) = folder.entry else {
                continue;
            };
            let path = self.path(Some(place));
            if let Some(modified) = modified {
                system::set_modified(&path, modified);
            }
            self.set_attributes(&path, attributes);
        }
        let missing = self.chosen.0.difference(&self.found);
        let missing = missing.map(|path| ErrorInfo::new(ErrorCode::NotFound).at(path));
        self.result.failed.extend(missing);
        self.result
    }
}

fn key(name: &str) -> Box<[u16]> {
    names::key(OsStr::new(name)).into()
}
