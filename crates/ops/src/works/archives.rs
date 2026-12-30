use super::{Staging, expect, size, split};
use crate::archive::{self, Format};
use crate::disk::Facts;
use crate::names;
use crate::paths::{failed, shown};
use crate::transfer::{Decision, Entry, Names, Phase, Watch};
use crate::work::{Tools, Work};
use gf_contracts::ops::{CompressionLevel, Resolution};
use gf_contracts::{ErrorCode, ErrorInfo, Secret};
use gf_runtime::Result;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
    /// Set after an attempt: only these are missing.
    missing: Vec<Missing>,
}

struct Missing {
    /// Path in the archive.
    entry: String,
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
            missing: vec![],
        };
        Self {
            target: target.to_owned(),
            password,
            todo: archives.into_iter().map(open).collect(),
            lasting: vec![],
        }
    }

    fn unpack(&mut self, tools: &Tools<'_>, open: &Open) -> Result<Vec<ErrorInfo>> {
        let password = self.password.as_ref();
        let chosen: Vec<String> = if open.missing.is_empty() {
            open.entries.clone()
        } else {
            open.missing.iter().map(|m| m.entry.clone()).collect()
        };
        let expected = estimate(&open.archive, &chosen, password, tools)?;
        let staging = Staging::new(tools, &self.target)?;
        let own = own_folder(open.archive.file_name().unwrap_or_default());
        let into = staging.path.join(&own);
        std::fs::create_dir(&into).map_err(|e| failed(&e, &self.target))?;

        let progress = Progress::begin(tools, expected);
        let unpacked = archive::unpack(&open.archive, &into, &chosen, password, tools.control);
        progress.end();
        let unpacked = unpacked.map_err(|error| known(error, &staging, &self.target))?;
        let locked = |error: &ErrorInfo| error.code == ErrorCode::PasswordRequired;
        if unpacked.failed.iter().any(locked) {
            // Better nothing than a part, which would be in the way of the next attempt.
            return Err(ErrorCode::PasswordRequired.into());
        }
        staging.flush()?;

        let missing = !open.missing.is_empty();
        let inside = |error: ErrorInfo| {
            let entry = PathBuf::from_iter(error.path.iter().flat_map(|path| path.split('/')));
            ErrorInfo {
                path: Some(shown(&open.archive.join(entry))),
                ..error
            }
        };
        if !missing {
            let lasting = unpacked.failed.into_iter().map(inside);
            self.lasting.extend(lasting);
            self.lasting
                .extend(unpacked.damaged.map(|e| e.at(shown(&open.archive))));
        }
        let renamed: Vec<(String, PathBuf)> = unpacked
            .renamed
            .into_iter()
            .map(|renamed| (renamed.from, renamed.to))
            .collect();
        let entries = if missing {
            let places: HashMap<&str, &Path> =
                renamed.iter().map(|(from, to)| (&**from, &**to)).collect();
            let entry = |missing: &Missing| Entry {
                source: into.join(place_of(&missing.entry, &places)),
                target: missing.target.clone(),
                decision: missing.decision,
            };
            open.missing.iter().map(entry).collect()
        } else if open.own_folder {
            vec![Entry {
                source: into.clone(),
                target: self.target.join(&own),
                decision: None,
            }]
        } else {
            let list = tools.disk.list(&into).map_err(|e| failed(&e, &into))?;
            let mut names: Vec<_> = list.into_iter().map(|(name, _)| name).collect();
            names.sort_by_cached_key(|name| names::key(name));
            let entry = |name| Entry {
                source: into.join(&name),
                target: self.target.join(&name),
                decision: None,
            };
            names.into_iter().map(entry).collect()
        };
        let shown_as = Names::from([(into.clone(), open.archive.clone())]);
        let (errors, left) = split(staging.place(tools, entries, &shown_as));
        tools.control.check()?;
        if left.is_empty() {
            return Ok(errors);
        }
        let origins: HashMap<&Path, &str> =
            renamed.iter().map(|(from, to)| (&**to, &**from)).collect();
        let left: Vec<Missing> = left
            .into_iter()
            .filter_map(|entry| {
                let place = entry.source.strip_prefix(&into).ok()?;
                (!place.as_os_str().is_empty()).then(|| Missing {
                    entry: origin_of(place, &origins),
                    target: entry.target,
                    decision: entry.decision,
                })
            })
            .collect();
        // Without entries it was the folder as a whole.
        self.todo.push(Open {
            archive: open.archive.clone(),
            entries: open.entries.clone(),
            own_folder: open.own_folder,
            missing: left,
        });
        Ok(errors)
    }
}

impl Work for Extract {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let mut errors = vec![];
        for open in std::mem::take(&mut self.todo) {
            tools.control.check()?;
            tools.watch.phase(Phase::Preparing);
            tools.watch.current(&open.archive);
            match self.unpack(tools, &open) {
                Ok(failed) => errors.extend(failed),
                Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
                Err(mut error) => {
                    error.path.get_or_insert_with(|| shown(&open.archive));
                    errors.push(error);
                    self.todo.push(open);
                }
            }
        }
        errors.extend(self.lasting.iter().cloned());
        Ok(errors)
    }
}

/// Files and bytes that will be unpacked, where that is quick to find out.
fn estimate(
    archive: &Path,
    chosen: &[String],
    password: Option<&Secret>,
    tools: &Tools<'_>,
) -> Result<(i64, i64)> {
    let named = archive.file_name().and_then(Format::of);
    if !matches!(
        named,
        Some(Format::Zip | Format::SevenZip | Format::Rar | Format::Tar(None))
    ) {
        return Ok((0, 0));
    }
    let listing = archive::list(archive, password, tools.control)?;
    let chosen: std::collections::HashSet<&str> = chosen.iter().map(|path| &**path).collect();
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
        if entry.encrypted && password.is_none_or(|password| password.0.is_empty()) {
            return Err(ErrorCode::PasswordRequired.into());
        }
        sum.0 += 1;
        sum.1 += entry.size.unwrap_or_default() as i64;
    }
    Ok(sum)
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

/// Where an entry was unpacked, below the folder. It or a folder above may have a new name.
fn place_of(entry: &str, renamed: &HashMap<&str, &Path>) -> PathBuf {
    let ends = entry.match_indices('/').map(|(at, _)| at);
    let ends: Vec<usize> = ends.chain([entry.len()]).collect();
    let found = ends.iter().rev().find_map(|end| {
        let place = renamed.get(&entry[..*end])?;
        Some((*place, &entry[*end..]))
    });
    let (above, rest) = found.unwrap_or((Path::new(""), entry));
    let mut place = above.to_owned();
    place.extend(rest.split('/').filter(|part| !part.is_empty()));
    place
}

/// The opposite of [`place_of`].
fn origin_of(place: &Path, origins: &HashMap<&Path, &str>) -> String {
    let found = place
        .ancestors()
        .find_map(|above| Some((above, *origins.get(above)?)));
    let (above, mut entry) = found.map_or_else(
        || (Path::new(""), String::new()),
        |(above, origin)| (above, origin.to_owned()),
    );
    for part in place.strip_prefix(above).unwrap_or(place) {
        if !entry.is_empty() {
            entry.push('/');
        }
        entry.push_str(&part.to_string_lossy());
    }
    entry
}

/// Packs items into a new archive.
pub struct Compress {
    items: Vec<PathBuf>,
    archive: PathBuf,
    format: Format,
    level: CompressionLevel,
    password: Option<Secret>,
    /// Where the archive of an earlier attempt is, from which items are missing.
    placed: Option<(PathBuf, Option<Facts>)>,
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
        let staging = Staging::new(tools, folder)?;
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
        );
        progress.end();
        let packed = packed.map_err(|error| known(error, &staging, &self.archive))?;
        let mut errors = packed.failed;
        if packed.files == 0 && !errors.is_empty() {
            return Ok(errors);
        }
        let names = Names::from([(output.clone(), self.archive.clone())]);
        let entry = Entry {
            source: output,
            target: (self.placed.as_ref())
                .map_or(&self.archive, |(path, _)| path)
                .clone(),
            // Only the incomplete archive of the last attempt.
            decision: self.placed.as_ref().map(|(_, facts)| Decision {
                resolution: Resolution::Replace,
                about: *facts,
            }),
        };
        let arrival = Arrival {
            watch: tools.watch,
            path: Mutex::default(),
        };
        let watched = Tools {
            watch: &arrival,
            ..*tools
        };
        let (failures, _) = split(staging.place(&watched, vec![entry], &names));
        tools.control.check()?;
        errors.extend(failures);
        let arrived = arrival.path.into_inner().unwrap_or_else(|e| e.into_inner());
        if let Some(path) = arrived {
            let facts = tools.disk.facts(&path).ok();
            self.placed = Some((path, facts));
        }
        Ok(errors)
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

/// Learns the name that an item got in the end.
struct Arrival<'a> {
    watch: &'a dyn Watch,
    path: Mutex<Option<PathBuf>>,
}

impl Watch for Arrival<'_> {
    fn total(&self, items: i64, bytes: i64) {
        self.watch.total(items, bytes);
    }
    fn current(&self, source: &Path) {
        self.watch.current(source);
    }
    fn phase(&self, phase: Phase) {
        self.watch.phase(phase);
    }
    fn conflicts(&self) {
        self.watch.conflicts();
    }
    fn created(&self, path: &Path) {
        *self.path.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.to_owned());
        self.watch.created(path);
    }
    fn moved(&self, from: &Path, to: &Path) {
        self.watch.moved(from, to);
    }
    fn removed(&self, path: &Path) {
        self.watch.removed(path);
    }
}
