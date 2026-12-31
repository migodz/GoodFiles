use super::careful::{Careful, Coming};
use super::{Staging, expect, size, split};
use crate::archive::{self, Again, Format, Listing, Outer, patiently};
use crate::control::Control;
use crate::disk::{Facts, ItemKind, since_1601};
use crate::names::{self, key};
use crate::paths::{failed, shown};
use crate::transfer::{Decision, Entry, Mode, Names, Phase, Transfer, Watch};
use crate::work::{Tools, Work, take_chosen};
use gf_contracts::ops::{CompressionLevel, Resolution};
use gf_contracts::{ErrorCode, ErrorInfo, Secret};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Names to try before giving up on a drive that calls every name taken.
const NUMBERS: u32 = 100_000;

/// Unpacks archives into a folder, one after another.
///
/// Each one is unpacked under a temporary name and put in place when it is complete, so an
/// archive that turns out to be damaged or needs a password leaves nothing behind.
pub struct Extract {
    target: PathBuf,
    password: Option<Secret>,
    todo: Vec<Open>,
    /// Problems of the archives themselves. Another attempt finds the same.
    lasting: Vec<ErrorInfo>,
}

/// An archive that is still to be unpacked.
struct Open {
    archive: PathBuf,
    entries: Vec<String>,
    own_folder: bool,
    /// Files and bytes that it contains, once somebody has looked.
    expected: Option<(i64, i64)>,
    /// What the user decided before anything was written, by the key of the name.
    decided: HashMap<Vec<u16>, Decision>,
    /// The archive when the user was asked. What it contains may be something else later.
    asked: Option<Facts>,
    /// What an attempt could not put in place.
    missing: Option<Missing>,
}

struct Missing {
    /// The archive as it was. Positions and places say nothing about another one.
    archive: Facts,
    failed_at: HashSet<usize>,
    items: Vec<Unplaced>,
}

struct Unplaced {
    /// Path in the folder that gets the contents; the empty one is that folder itself.
    place: PathBuf,
    target: PathBuf,
    decision: Option<Decision>,
}

impl Extract {
    /// `entries` are paths in the archives; without any, everything is unpacked.
    pub fn new(
        archives: Vec<PathBuf>,
        target: &Path,
        entries: Vec<String>,
        own_folder: bool,
        password: Option<Secret>,
    ) -> Self {
        let open = |archive| Open {
            archive,
            entries: entries.clone(),
            own_folder,
            expected: None,
            decided: HashMap::new(),
            asked: None,
            missing: None,
        };
        Self {
            target: target.to_owned(),
            password,
            todo: archives.into_iter().map(open).collect(),
            lasting: vec![],
        }
    }

    /// Asks about all names that are taken in the target, before anything is written.
    ///
    /// Only for what archives say at their beginning or end. A compressed TAR archive would have
    /// to be unpacked twice, and what cannot be read is reported when its turn comes; about these
    /// the user is asked when they are unpacked.
    fn ask_first(&mut self, tools: &Tools<'_>) -> Result<()> {
        if !tools.conflicts.asks_first() {
            return Ok(());
        }
        let password = self.password.as_ref();
        let mut inside = Inside {
            password,
            control: tools.control,
            now: SystemTime::now(),
            items: HashMap::new(),
        };
        let mut entries = vec![];
        for (number, open) in self.todo.iter_mut().enumerate() {
            if open.own_folder || open.missing.is_some() || !is_quick(&open.archive) {
                continue;
            }
            tools.control.check()?;
            tools.watch.current(&open.archive);
            // Before it is read, so that no later change is missed.
            open.asked = tools.disk.facts(&open.archive).ok();
            let Ok(listing) = archive::list(&open.archive, password, tools.control) else {
                tools.control.check()?;
                continue;
            };
            // The password comes first: no question about what will not be unpacked.
            let expected = count(&open.archive, &listing, &open.entries, password, tools);
            let Ok(expected) = expected else {
                tools.control.check()?;
                continue;
            };
            open.expected = Some(expected);
            for item in archive::outermost(&listing, &open.entries) {
                let source = open.archive.join(&item.name);
                entries.push(Entry {
                    target: self.target.join(&item.name),
                    source: source.clone(),
                    decision: None,
                });
                inside.items.insert(source, (number, item));
            }
        }
        let disk = Careful::expecting(tools.disk, &inside);
        let tools = Tools {
            disk: &disk,
            ..*tools
        };
        for entry in Transfer::new(&tools, Mode::Place).ask_first(entries)? {
            if let Some(decision) = entry.decision
                && let Some((number, item)) = inside.items.get(&entry.source)
            {
                let name = key(OsStr::new(&item.name));
                // What is unpacked will be another item than the one in the archive.
                let decision = Decision {
                    incoming: None,
                    ..decision
                };
                self.todo[*number].decided.insert(name, decision);
            }
        }
        Ok(())
    }

    fn unpack(&mut self, tools: &Tools<'_>, open: &Open) -> Result<Vec<ErrorInfo>> {
        let Tools { disk, control, .. } = *tools;
        let password = self.password.as_ref();
        let archive = &open.archive;
        let facts = patiently(control, archive, || {
            disk.facts(archive).map_err(|e| failed(&e, archive))
        })?;
        if !open.decided.is_empty() && !open.asked.is_some_and(|asked| facts.is_still(&asked)) {
            // The decisions were made about other contents.
            return Err(ErrorCode::Changed.into());
        }
        if let Some(missing) = &open.missing
            && !facts.is_still(&missing.archive)
        {
            return Err(ErrorCode::Changed.into());
        }
        let expected = match open.expected {
            Some(expected) => expected,
            None => estimate(archive, &open.entries, password, tools)?,
        };
        let staging = patiently(control, &self.target, || Staging::new(tools, &self.target))?;
        let own = own_folder(archive.file_name().unwrap_or_default());
        let into = staging.path.join(&own);
        patiently(control, &self.target, || {
            std::fs::create_dir(&into).map_err(|e| failed(&e, &self.target))
        })?;

        let progress = Progress::begin(tools, expected);
        let unpacked = match &open.missing {
            None => archive::unpack(archive, &into, &open.entries, password, control),
            Some(missing) => {
                let places = missing.items.iter().map(|item| item.place.clone());
                let again = Again {
                    places: places.collect(),
                    failed_at: missing.failed_at.clone(),
                };
                archive::unpack_again(archive, &into, &open.entries, password, control, &again)
            }
        };
        progress.end();
        let unpacked = unpacked.map_err(|error| known(error, &staging, &self.target))?;
        patiently(control, &self.target, || staging.flush())?;

        let entries = match &open.missing {
            Some(missing) => {
                let entry = |item: &Unplaced| Entry {
                    source: below(&into, &item.place),
                    target: item.target.clone(),
                    decision: item.decision,
                };
                missing.items.iter().map(entry).collect()
            }
            // Folders alone are not worth it.
            None if unpacked.files == 0 && !unpacked.failed.is_empty() => vec![],
            None if open.own_folder => vec![Entry {
                source: into.clone(),
                target: self.target.join(&own),
                decision: Some(Resolution::KeepBoth.into()),
            }],
            None => {
                let list = disk.list(&into).map_err(|e| failed(&e, &into))?;
                let mut names: Vec<_> = list.into_iter().map(|(name, _)| name).collect();
                names.sort_by_cached_key(|name| names::key(name));
                let entry = |name: OsString| Entry {
                    source: into.join(&name),
                    target: self.target.join(&name),
                    decision: open.decided.get(&key(&name)).copied(),
                };
                names.into_iter().map(entry).collect()
            }
        };
        if open.missing.is_none() {
            let inside = |error: ErrorInfo| {
                let entry = PathBuf::from_iter(error.path.iter().flat_map(|path| path.split('/')));
                ErrorInfo {
                    path: Some(shown(&archive.join(entry))),
                    ..error
                }
            };
            self.lasting.extend(unpacked.failed.into_iter().map(inside));
            let damaged = unpacked.damaged.map(|error| error.at(shown(archive)));
            self.lasting.extend(damaged);
        }
        let shown_as = Names::from([(into.clone(), archive.clone())]);
        let (errors, left) = split(staging.place(tools, entries, &shown_as));
        control.check()?;
        let items = left.into_iter().filter_map(|entry| {
            Some(Unplaced {
                place: entry.source.strip_prefix(&into).ok()?.to_owned(),
                target: entry.target,
                // The archive is still the same one then, but its items are unpacked anew.
                decision: entry.decision.map(|decision| Decision {
                    incoming: None,
                    ..decision
                }),
            })
        });
        let items: Vec<Unplaced> = items.collect();
        if !items.is_empty() {
            let failed_at = match &open.missing {
                Some(missing) => missing.failed_at.clone(),
                None => unpacked.failed_at,
            };
            self.todo.push(Open {
                archive: archive.clone(),
                entries: open.entries.clone(),
                own_folder: open.own_folder,
                expected: open.expected,
                decided: HashMap::new(),
                asked: None,
                missing: Some(Missing {
                    archive: facts,
                    failed_at,
                    items,
                }),
            });
        }
        Ok(errors)
    }
}

impl Work for Extract {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let mut errors = vec![];
        tools.watch.phase(Phase::Preparing);
        self.ask_first(tools)?;
        for mut open in std::mem::take(&mut self.todo) {
            tools.control.check()?;
            tools.watch.phase(Phase::Preparing);
            tools.watch.current(&open.archive);
            match self.unpack(tools, &open) {
                Ok(failed) => errors.extend(failed),
                Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
                Err(mut error) => {
                    error.path.get_or_insert_with(|| shown(&open.archive));
                    if error.code == ErrorCode::Changed && open.missing.is_none() {
                        // The next attempt begins with the archive as it is then.
                        (open.asked, open.expected) = (None, None);
                        open.decided.clear();
                    }
                    errors.push(error);
                    self.todo.push(open);
                }
            }
        }
        errors.extend(self.lasting.iter().cloned());
        Ok(errors)
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        let mut first = 0;
        // Takes the places of the next failures, counted from the first of them.
        let mut next = |count: usize| {
            let here = first..first + count;
            first += count;
            let chosen = chosen.iter().filter(|place| here.contains(place));
            chosen.map(|place| place - here.start).collect::<Vec<_>>()
        };
        let mut taken = vec![];
        let mut kept = vec![];
        for mut open in std::mem::take(&mut self.todo) {
            // One for each item, or one for the whole archive.
            let count = open
                .missing
                .as_ref()
                .map_or(1, |missing| missing.items.len());
            let here = next(count);
            if here.is_empty() {
                kept.push(open);
                continue;
            }
            if let Some(missing) = &mut open.missing
                && here.len() < count
            {
                let part = Missing {
                    archive: missing.archive,
                    failed_at: missing.failed_at.clone(),
                    items: take_chosen(&mut missing.items, &here),
                };
                taken.push(Open {
                    archive: open.archive.clone(),
                    entries: open.entries.clone(),
                    own_folder: open.own_folder,
                    expected: open.expected,
                    decided: HashMap::new(),
                    asked: None,
                    missing: Some(part),
                });
                kept.push(open);
            } else {
                taken.push(open);
            }
        }
        self.todo = kept;
        let here = next(self.lasting.len());
        Some(Box::new(Self {
            target: self.target.clone(),
            password: self.password.clone(),
            todo: taken,
            lasting: take_chosen(&mut self.lasting, &here),
        }))
    }
}

/// What archives will bring, by the path that it has for the user, with the number of the
/// archive.
struct Inside<'a> {
    password: Option<&'a Secret>,
    control: &'a Control,
    /// The date of what has none: it will be as new as anything can be.
    now: SystemTime,
    items: HashMap<PathBuf, (usize, Outer)>,
}

impl Coming for Inside<'_> {
    fn facts(&self, path: &Path) -> Option<Facts> {
        let (_, item) = self.items.get(path)?;
        let modified = item.modified.unwrap_or(self.now);
        let since = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
        let modified = since_1601(i64::try_from(since.as_millis()).unwrap_or_default());
        Some(Facts {
            kind: if item.file.is_some() {
                ItemKind::File
            } else {
                ItemKind::Folder
            },
            size: item.size,
            modified,
            created: modified,
            attributes: 0,
            id: None,
        })
    }

    fn same_contents(
        &self,
        coming: &Path,
        file: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        let entry = self
            .items
            .get(coming)
            .and_then(|(_, item)| item.file.as_ref());
        let (Some(entry), Some(archive)) = (entry, coming.parent()) else {
            return Err(ErrorCode::NotFound.into());
        };
        archive::has_contents(archive, entry, self.password, file, self.control, step)
    }
}

/// Whether an archive says what it contains without being read as a whole.
fn is_quick(archive: &Path) -> bool {
    let named = archive.file_name().and_then(Format::of);
    matches!(
        named,
        Some(Format::Zip | Format::SevenZip | Format::Rar | Format::Tar(None))
    )
}

/// Files and bytes that will be unpacked, where that is quick to find out. Fails when the password
/// is missing or wrong, so nothing is created and no question is asked before that is known.
fn estimate(
    archive: &Path,
    chosen: &[String],
    password: Option<&Secret>,
    tools: &Tools<'_>,
) -> Result<(i64, i64)> {
    if !is_quick(archive) {
        unlock(archive, chosen, password, tools)?;
        return Ok((0, 0));
    }
    let listing = patiently(tools.control, archive, || {
        archive::list(archive, password, tools.control)
    })?;
    count(archive, &listing, chosen, password, tools)
}

/// Files and bytes of the chosen entries. Fails when they need a password and that is missing or
/// wrong, or when no password helps for any of them.
fn count(
    archive: &Path,
    listing: &Listing,
    entries: &[String],
    password: Option<&Secret>,
    tools: &Tools<'_>,
) -> Result<(i64, i64)> {
    let chosen: HashSet<&str> = entries.iter().map(|path| &**path).collect();
    let mut encrypted = false;
    let mut readable = false;
    let mut sum = (0, 0);
    for entry in &listing.entries {
        let mut above = entry
            .path
            .match_indices('/')
            .map(|(at, _)| &entry.path[..at]);
        let wanted = chosen.is_empty()
            || chosen.contains(&*entry.path)
            || above.any(|above| chosen.contains(above));
        if !wanted || entry.kind != archive::Kind::File {
            continue;
        }
        if entry.encrypted
            && !listing.sealed
            && password.is_none_or(|password| password.0.is_empty())
        {
            return Err(ErrorCode::PasswordRequired.into());
        }
        readable |= !entry.encrypted;
        encrypted |= entry.encrypted;
        sum.0 += 1;
        sum.1 += entry.size.unwrap_or_default() as i64;
    }
    if encrypted && listing.sealed {
        // Otherwise the encrypted ones are reported one by one.
        return if readable {
            Ok(sum)
        } else {
            Err(ErrorCode::Unsupported.into())
        };
    }
    if encrypted {
        unlock(archive, entries, password, tools)?;
    }
    Ok(sum)
}

fn unlock(
    archive: &Path,
    entries: &[String],
    password: Option<&Secret>,
    tools: &Tools<'_>,
) -> Result<()> {
    patiently(tools.control, archive, || {
        archive::unlock(archive, entries, password, tools.control)
    })
}

/// Expects some work, and corrects that in the end by what was really done.
struct Progress<'a> {
    tools: &'a Tools<'a>,
    expected: (i64, i64),
    before: (u64, u64),
}

impl<'a> Progress<'a> {
    fn begin(tools: &'a Tools<'a>, expected: (i64, i64)) -> Self {
        tools.watch.total(expected.0, expected.1);
        tools.watch.phase(Phase::Running);
        Self {
            tools,
            expected,
            before: (tools.control.items(), tools.control.bytes()),
        }
    }

    fn end(self) {
        let Tools { control, watch, .. } = self.tools;
        let items = control.items() as i64 - self.before.0 as i64;
        let bytes = control.bytes() as i64 - self.before.1 as i64;
        watch.total(items - self.expected.0, bytes - self.expected.1);
    }
}

/// Errors about a temporary name are about the item that was to be.
fn known(error: ErrorInfo, staging: &Staging<'_>, target: &Path) -> ErrorInfo {
    let temporary = shown(&staging.path);
    match &error.path {
        Some(path) if path.starts_with(&temporary) => error.at(shown(target)),
        _ => error,
    }
}

/// Name of the folder for the contents of an archive.
pub(super) fn own_folder(archive: &OsStr) -> String {
    let name = archive.to_string_lossy();
    let mut stem = name.rsplit_once('.').map_or(&*name, |(stem, _)| stem);
    if let Some((shorter, inner)) = stem.rsplit_once('.') {
        let inner = inner.to_ascii_lowercase();
        let part = inner.strip_prefix("part");
        let part = part.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if inner == "tar" || part {
            stem = shorter;
        }
    }
    let stem = stem.trim_matches([' ', '.']);
    if names::check(stem).is_ok() {
        stem.to_owned()
    } else {
        "archive".to_owned()
    }
}

/// Joining an empty path would add a separator.
fn below(folder: &Path, place: &Path) -> PathBuf {
    if place.as_os_str().is_empty() {
        folder.to_owned()
    } else {
        folder.join(place)
    }
}

/// Packs items into a new archive.
pub struct Compress {
    items: Vec<PathBuf>,
    archive: PathBuf,
    format: Format,
    level: CompressionLevel,
    password: Option<Secret>,
    /// Where the archive of an earlier attempt is, from which items are missing.
    placed: Option<(PathBuf, Facts)>,
}

impl Compress {
    /// The extension of `archive` chooses the format.
    pub fn new(
        items: Vec<PathBuf>,
        archive: PathBuf,
        level: CompressionLevel,
        password: Option<Secret>,
    ) -> Result<Self> {
        let refused = |code| ErrorInfo::new(code).at(shown(&archive));
        let name = archive.file_name().unwrap_or_default();
        names::check(&name.to_string_lossy()).map_err(|error| refused(error.code))?;
        let password = password.filter(|password| !password.0.is_empty());
        let format = match Format::of(name) {
            Some(format @ (Format::Zip | Format::SevenZip)) => format,
            Some(format @ Format::Tar(_)) if password.is_none() => format,
            _ => return Err(refused(ErrorCode::Unsupported)),
        };
        Ok(Self {
            items,
            archive,
            format,
            level,
            password,
            placed: None,
        })
    }

    fn pack(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let folder = self.archive.parent().unwrap_or(&self.archive);
        // Whatever took its place since belongs to somebody else.
        let earlier = self.placed.take_if(|(path, facts)| {
            let now = tools.disk.facts(path);
            now.is_ok_and(|now| now.is_still(facts))
        });
        let staging = patiently(tools.control, folder, || Staging::new(tools, folder))?;
        let output = staging.path.join("archive");
        let count = Count::default();
        for item in &self.items {
            // Those that are missing are reported by the packing.
            if let Ok(facts) = tools.disk.facts(item) {
                let counting = Tools {
                    watch: &count,
                    ..*tools
                };
                expect(&counting, item, &facts, size)?;
            }
        }
        let progress = Progress::begin(tools, count.sum());
        let packed = archive::pack(
            &self.items,
            &output,
            self.format,
            self.level,
            self.password.as_ref(),
            tools.control,
            earlier.as_ref().map(|(path, _)| &**path),
        );
        progress.end();
        let packed = match packed {
            Ok(packed) if packed.files > 0 || packed.failed.is_empty() => packed,
            result => {
                self.placed = earlier;
                let packed = result.map_err(|error| known(error, &staging, &self.archive))?;
                return Ok(packed.failed);
            }
        };
        let flushed = patiently(tools.control, folder, || staging.flush());
        let placed = flushed.and_then(|()| self.place(&staging, &output, earlier.as_ref()));
        match placed {
            Ok(path) => {
                if !packed.failed.is_empty() {
                    let facts = tools.disk.facts(&path).ok();
                    self.placed = facts.map(|facts| (path, facts));
                }
                Ok(packed.failed)
            }
            Err(error) => {
                self.placed = earlier;
                Err(error)
            }
        }
    }

    /// Gives the archive the place of the one from an earlier attempt, or the next free name.
    /// Never asks, and replaces nothing else. Returns the path.
    fn place(
        &self,
        staging: &Staging<'_>,
        output: &Path,
        earlier: Option<&(PathBuf, Facts)>,
    ) -> Result<PathBuf> {
        let mut result = Err(ErrorCode::AlreadyExists.into());
        if let Some((path, facts)) = earlier {
            let decision = Decision {
                about: Some(*facts),
                ..Resolution::Replace.into()
            };
            result = staging.place_as(output, path, Some(decision));
        }
        let name = self.archive.file_name().unwrap_or_default();
        let mut path = earlier.map_or(&self.archive, |(path, _)| path).clone();
        for number in 1..NUMBERS {
            match result {
                Err(error) if error.code == ErrorCode::AlreadyExists => {}
                result => return result.map(|()| path),
            }
            path = match number {
                1 => self.archive.clone(),
                _ => (self.archive).with_file_name(names::numbered_archive(name, number)),
            };
            result = if staging.tools.disk.facts(&path).is_ok() {
                Err(ErrorCode::AlreadyExists.into())
            } else {
                staging.place_as(output, &path, None)
            };
        }
        result.map(|()| path)
    }
}

impl Work for Compress {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        tools.watch.phase(Phase::Preparing);
        match self.pack(tools) {
            Err(error) if error.code != ErrorCode::Cancelled => Ok(vec![match error.path {
                Some(_) => error,
                None => error.at(shown(&self.archive)),
            }]),
            result => result,
        }
    }
}

/// Only adds up.
#[derive(Default)]
struct Count(Mutex<(i64, i64)>);

impl Count {
    fn sum(self) -> (i64, i64) {
        self.0.into_inner().unwrap_or_else(|e| e.into_inner())
    }
}

impl Watch for Count {
    fn total(&self, items: i64, bytes: i64) {
        let mut sum = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *sum = (sum.0 + items, sum.1 + bytes);
    }
    fn current(&self, _: &Path) {}
    fn phase(&self, _: Phase) {}
    fn conflicts(&self) {}
    fn created(&self, _: &Path) {}
    fn moved(&self, _: &Path, _: &Path) {}
    fn removed(&self, _: &Path) {}
}
