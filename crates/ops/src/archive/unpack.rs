use super::{Data, Entry, Format, Kind, MOST_ENTRIES, Tally, Visit, read, receive, safe, system};
use crate::control::Control;
use crate::names;
use crate::paths::failed;
use gf_contracts::{ErrorCode, ErrorInfo, Secret};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Default)]
pub struct Unpacked {
    pub files: usize,
    /// Entries that are missing in the folder; `path` is the one in the archive.
    pub failed: Vec<ErrorInfo>,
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

/// Protects against archives that are small and unpack to far more than anyone expects.
///
/// An archive may unpack to the largest of three amounts: `allowed`, `ratio` times its own size,
/// and half of what was free on the drive. Files with long runs of the same byte, such as disk
/// images, get far beyond every ratio in 7z, bzip2 and Zstandard. No size that the archive states
/// tells them from an attack, but both do no harm as long as the drive does not fill up.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub entries: usize,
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
    ratio: 2000,
    allowed: 1 << 30,
    skipped: 1 << 40,
    space: system::space,
};

/// Free space is looked up again after so many bytes.
const STEP: u64 = 32 << 20;

/// Unpacks into an empty folder that nothing else uses.
///
/// `entries` chooses files and folders by their listed path; without any, everything is
/// unpacked. Entries that fail do not stop the others. An error means that the folder is
/// incomplete and should be removed: cancelled, no space left, over a limit, or not a readable
/// archive at all.
///
/// Files can be read-only afterwards, because attributes are restored. Hidden files become visible.
pub fn unpack(
    archive: &Path,
    into: &Path,
    entries: &[String],
    password: Option<&Secret>,
    control: &Control,
) -> Result<Unpacked> {
    unpack_within(archive, into, entries, password, control, LIMITS)
}

pub(super) fn unpack_within(
    archive: &Path,
    into: &Path,
    entries: &[String],
    password: Option<&Secret>,
    control: &Control,
    limits: Limits,
) -> Result<Unpacked> {
    let size = fs::metadata(archive)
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
        chosen: entries.iter().map(|path| safe::plain(path)).collect(),
        found: HashSet::new(),
        taken: HashMap::new(),
        folders: Vec::new(),
        mark: system::mark(archive),
        tally: Tally::default(),
        written: 0,
        skipped: 0,
        checked: None,
        fatal: false,
        result: Unpacked::default(),
    };
    let format = Format::detect(archive)?;
    if let Err(error) = read(archive, format, password, control, &mut staging) {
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
    allowed: u64,
    /// Empty: everything.
    chosen: HashSet<String>,
    found: HashSet<String>,
    /// What exists, by the folder and the key of the name.
    taken: HashMap<(Place, Box<[u16]>), Spot>,
    folders: Vec<Folder>,
    mark: Option<Vec<u8>>,
    /// Entries, and folders that no entry mentions.
    tally: Tally,
    written: u64,
    skipped: u64,
    /// `written` when free space was last looked up.
    checked: Option<u64>,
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
    fn wants(&self, path: &str) -> bool {
        self.chosen.is_empty() || self.choice(path).is_some()
    }

    fn entry(&mut self, entry: &Entry, data: &mut Data<'_>) -> Result<()> {
        self.control.check()?;
        self.count_entry(entry.path.len())?;
        if !self.chosen.is_empty() {
            let Some(choice) = self.choice(&entry.path).map(str::to_owned) else {
                return Ok(());
            };
            self.found.insert(choice);
        }
        match self.place(entry, data) {
            Err(error) if self.fatal => Err(error),
            Err(error) => {
                self.result.failed.push(error.at(&entry.path));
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
    /// The chosen path that includes this one: itself or a folder above it.
    fn choice<'a>(&self, path: &'a str) -> Option<&'a str> {
        let ends = path.match_indices('/').map(|(at, _)| at);
        ends.chain([path.len()])
            .map(|end| &path[..end])
            .find(|above| self.chosen.contains(*above))
    }

    fn stop(&mut self, code: ErrorCode) -> ErrorInfo {
        self.fatal = true;
        code.into()
    }

    fn count_entry(&mut self, name: usize) -> Result<()> {
        let counted = self.tally.add(name, self.limits.entries);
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
                self.file(&path, entry, data)?;
                if last.changed || name != last.name {
                    self.renamed(entry.path.clone(), &path);
                }
                self.taken.insert((folder, key(&name)), Spot::new(None));
                self.result.files += 1;
                self.control.finished_item();
                Ok(())
            }
        }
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

    fn renamed(&mut self, from: String, to: &Path) {
        let to = to.strip_prefix(self.into).unwrap_or(to).to_owned();
        self.result.renamed.push(Renamed { from, to });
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
            fs::create_dir(&new).map_err(|e| self.failed(&e, &new))?;
            if part.changed {
                let mut from = safe::plain(path);
                if let Some((end, _)) = from.match_indices('/').nth(depth) {
                    from.truncate(end);
                }
                self.renamed(from, &new);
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
        let mut file = File::create_new(path).map_err(|e| self.failed(&e, path))?;
        let mut written = 0;
        let result = receive(data, &mut |data| {
            let bytes = data.len() as u64;
            self.count_bytes(bytes)?;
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
            let _ = file.set_modified(modified);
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

    fn count_bytes(&mut self, bytes: u64) -> Result<()> {
        self.written += bytes;
        if self.written > self.allowed {
            return Err(self.stop(ErrorCode::TooLarge));
        }
        if self.checked.is_none_or(|at| self.written - at >= STEP) {
            self.checked = Some(self.written);
            if let Some(space) = (self.limits.space)(self.into)
                // A full system drive makes Windows and other applications fail.
                && space.free < (space.total / 100).min(2 * STEP) + bytes
            {
                return Err(self.stop(ErrorCode::DiskFull));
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
        let missing = self.chosen.difference(&self.found);
        let missing = missing.map(|path| ErrorInfo::new(ErrorCode::NotFound).at(path));
        self.result.failed.extend(missing);
        self.result
    }
}

fn key(name: &str) -> Box<[u16]> {
    names::key(OsStr::new(name)).into()
}
