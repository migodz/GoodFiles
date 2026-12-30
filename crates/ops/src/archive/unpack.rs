use super::{Data, Entry, Format, Kind, MOST_ENTRIES, Visit, read, receive, safe, system};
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

/// Protects against archives that are small and unpack to far more than the drive can hold.
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub entries: usize,
    /// How much an archive may unpack to, as a multiple of its own size. Deflate reaches 1032;
    /// only files that consist of one repeated byte get beyond this.
    pub ratio: u64,
    /// The ratio says nothing about small amounts.
    pub allowed: u64,
    pub space: fn(&Path) -> Option<system::Space>,
}

pub(super) const LIMITS: Limits = Limits {
    entries: MOST_ENTRIES,
    ratio: 2000,
    allowed: 1 << 30,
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
/// Files can be read-only afterwards, because attributes are restored.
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
    let mut staging = Staging {
        into,
        control,
        allowed: limits.allowed.max(size.saturating_mul(limits.ratio)),
        limits,
        chosen: entries.iter().map(|path| safe::plain(path)).collect(),
        found: HashSet::new(),
        taken: HashMap::new(),
        folders: Vec::new(),
        mark: system::mark(archive),
        count: 0,
        written: 0,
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
    /// What exists in the folder, by the keys of the names.
    taken: HashMap<Vec<u16>, Spot>,
    /// Folders whose dates are set at the end, because every new file changes them.
    folders: Vec<(PathBuf, Option<SystemTime>, u32)>,
    mark: Option<Vec<u8>>,
    /// Entries, and folders that no entry mentions.
    count: usize,
    written: u64,
    /// `written` when free space was last looked up.
    checked: Option<u64>,
    /// The error concerns the whole operation.
    fatal: bool,
    result: Unpacked,
}

struct Spot {
    path: PathBuf,
    folder: bool,
    /// The number that the next file with this name gets.
    next: u32,
}

impl Visit for Staging<'_> {
    fn wants(&self, path: &str) -> bool {
        self.chosen.is_empty() || self.choice(path).is_some()
    }

    fn entry(&mut self, entry: &Entry, data: &mut Data<'_>) -> Result<()> {
        self.control.check()?;
        self.count_entry()?;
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

    fn count_entry(&mut self) -> Result<()> {
        self.count += 1;
        if self.count > self.limits.entries {
            return Err(self.stop(ErrorCode::TooLarge));
        }
        Ok(())
    }

    fn place(&mut self, entry: &Entry, data: &mut Data<'_>) -> Result<()> {
        let mut parts = safe::parts(&entry.path)?;
        match entry.kind {
            Kind::Special => Err(ErrorCode::Unsupported.into()),
            Kind::Folder if parts.is_empty() => Ok(()),
            Kind::Folder => {
                let (_, path) = self.folder(&entry.path, &parts)?;
                self.folders.push((path, entry.modified, entry.attributes));
                Ok(())
            }
            Kind::File => {
                let last = parts.pop().ok_or(ErrorCode::InvalidName)?;
                let (key, folder) = self.folder(&entry.path, &parts)?;
                let (key, path) = self.free(key, &folder, &last.name);
                let renamed = last.changed || path.file_name() != Some(OsStr::new(&last.name));
                self.file(&path, entry, data)?;
                if renamed {
                    self.renamed(entry.path.clone(), &path);
                }
                let spot = Spot {
                    path,
                    folder: false,
                    next: 2,
                };
                self.taken.insert(key, spot);
                self.result.files += 1;
                self.control.finished_item();
                Ok(())
            }
        }
    }

    fn renamed(&mut self, from: String, to: &Path) {
        let to = to.strip_prefix(self.into).unwrap_or(to).to_owned();
        self.result.renamed.push(Renamed { from, to });
    }

    /// Finds or creates a folder.
    fn folder(&mut self, path: &str, parts: &[safe::Part]) -> Result<(Vec<u16>, PathBuf)> {
        let mut key = Vec::new();
        let mut folder = self.into.to_owned();
        for (depth, part) in parts.iter().enumerate() {
            key = below(key, &part.name);
            match self.taken.get(&key) {
                Some(spot) if spot.folder => {
                    folder.clone_from(&spot.path);
                    continue;
                }
                Some(_) => return Err(ErrorCode::AlreadyExists.into()),
                None => {}
            }
            self.count_entry()?;
            folder.push(&part.name);
            fs::create_dir(&folder).map_err(|e| self.failed(&e, &folder))?;
            if part.changed {
                let mut from = safe::plain(path);
                if let Some((end, _)) = from.match_indices('/').nth(depth) {
                    from.truncate(end);
                }
                self.renamed(from, &folder);
            }
            let spot = Spot {
                path: folder.clone(),
                folder: true,
                next: 2,
            };
            self.taken.insert(key.clone(), spot);
        }
        Ok((key, folder))
    }

    /// A name for a new file. When another entry has it, or one that differs only in case, the
    /// file gets a number.
    fn free(&mut self, folder_key: Vec<u16>, folder: &Path, name: &str) -> (Vec<u16>, PathBuf) {
        let wanted = below(folder_key.clone(), name);
        let mut next = match self.taken.get(&wanted) {
            Some(spot) => spot.next,
            None => return (wanted, folder.join(name)),
        };
        loop {
            let numbered = names::numbered(OsStr::new(name), false, next);
            next += 1;
            let key = below(folder_key.clone(), &numbered.to_string_lossy());
            if !self.taken.contains_key(&key) {
                if let Some(spot) = self.taken.get_mut(&wanted) {
                    spot.next = next;
                }
                return (key, folder.join(numbered));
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
        if entry.attributes != 0 {
            system::set_attributes(path, entry.attributes);
        }
        Ok(())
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
        for (path, modified, attributes) in self.folders.iter().rev() {
            if let Some(modified) = modified {
                system::set_modified(path, *modified);
            }
            if *attributes != 0 {
                system::set_attributes(path, *attributes);
            }
        }
        let missing = self.chosen.difference(&self.found);
        let missing = missing.map(|path| ErrorInfo::new(ErrorCode::NotFound).at(path));
        self.result.failed.extend(missing);
        self.result
    }
}

/// The key of an item in the folder with the key `folder`.
fn below(mut folder: Vec<u16>, name: &str) -> Vec<u16> {
    folder.push(u16::from(b'/'));
    folder.extend(names::key(OsStr::new(name)));
    folder
}
