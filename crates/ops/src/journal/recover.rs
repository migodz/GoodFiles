//! Finds operations that a crash or power failure ended, and brings files and journal to an
//! orderly state: every item has its proper name, and the journal says what happened.

use super::running::{is_gone, keep, settle};
use super::{
    AGAIN, Amount, DO, End, Journal, Known, REDO, UNDO, close, fail, lock_file, open_lock, select,
    store,
};
use crate::disk::{Disk, Facts, since_1601};
use crate::effects::{Aside, Effect, Stamp};
use crate::room::aside;
use crate::stamp::stamp_without;
use crate::{names, recycle};
use gf_contracts::ErrorCode;
use gf_runtime::Result;
use rusqlite::{OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// When so many items in a row are there, the earlier ones are, too: a drive stores its changes in
/// their order, within seconds.
const CERTAIN: u64 = 10_000;

/// How soon what waits is tried again at the earliest.
const PAUSE: Duration = if cfg!(test) {
    Duration::from_millis(100)
} else {
    Duration::from_secs(2)
};

/// How long somebody waits for that.
const PATIENCE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Recovered {
    pub finished: u32,
    /// Left for the next time, because a drive or folder cannot be reached now.
    pub waiting: u32,
}

/// The disk cannot answer now. Everything of the operation that is still open stays as it is.
#[derive(Debug)]
struct Unreachable;

type Found<T> = std::result::Result<T, Unreachable>;

struct Unfinished {
    id: i64,
    entry: i64,
    step: i64,
    prefix: String,
    at_ms: i64,
}

/// An announced effect that was not settled.
struct Open {
    id: i64,
    effect: Effect,
    through: Option<PathBuf>,
    /// The temporary name holds a copy, not the item itself.
    complete: bool,
    /// Something had the name of the new item already.
    taken: bool,
    /// The item that gets another name; for a new one what had its name.
    item: Option<Known>,
    /// Drive of the item.
    volume: Option<u64>,
}

impl Journal {
    /// Settles and cleans up what other copies of the application left unfinished when they
    /// ended, and operations of this one that were dropped. Leaves running ones alone. Can be
    /// called again, for example when a drive was connected, or the journal could not be written.
    pub fn recover(&self) -> Result<Recovered> {
        self.recover_on(&*self.0.disk)
    }

    /// Tries again what waits for a drive that was not there. Call it when the user begins
    /// something or looks at the journal; nobody else tells that a drive was connected. A drive
    /// that is slow keeps the caller only for a moment, and the rest is done meanwhile.
    pub fn recover_waiting(&self) {
        {
            let mut waiting = self.0.waiting();
            let soon = |since: Instant| since.elapsed() < PAUSE;
            if waiting.running || !waiting.some || waiting.since.is_some_and(soon) {
                return;
            }
            waiting.running = true;
        }
        let journal = self.clone();
        let (ended, end) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let _ended = ended;
            let result = journal.recover();
            let mut waiting = journal.0.waiting();
            waiting.running = false;
            waiting.some |= result.is_err();
        });
        let _ = end.recv_timeout(PATIENCE);
    }

    /// Like [`Journal::recover`], for what can only be reached in another way, such as with
    /// more rights.
    pub fn recover_on(&self, disk: &dyn Disk) -> Result<Recovered> {
        let mut result = Recovered::default();
        for operation in self.abandoned()? {
            match self.recover_one(&operation, disk) {
                Ok(true) => result.finished += 1,
                Ok(false) => result.waiting += 1,
                Err(_) => {
                    // What is settled so far stays settled.
                    self.0.release(operation.id);
                    result.waiting += 1;
                }
            }
        }
        let mut waiting = self.0.waiting();
        waiting.some = result.waiting > 0;
        waiting.since = Some(Instant::now());
        Ok(result)
    }

    /// Takes over operations whose owner is gone, so that no other process works on them.
    fn abandoned(&self) -> Result<Vec<Unfinished>> {
        let dropped = std::mem::take(&mut *self.0.dropped());
        for operation in dropped {
            self.0.release(operation);
        }
        let owners: Vec<Option<String>> = select(
            &self.0.lock(),
            "SELECT DISTINCT owner FROM operations WHERE state = 0 AND owner IS NOT ?1",
            [&self.0.owner],
            |row| row.get(0),
        )?;
        let mut found = vec![];
        for owner in owners {
            // The lock is held until the operations are taken over.
            let lock = match &owner {
                Some(owner) => {
                    let path = lock_file(&self.0.file, owner);
                    let Ok(lock) = open_lock(&path) else { continue };
                    if lock.try_lock().is_err() {
                        continue;
                    }
                    Some((lock, path))
                }
                None => None,
            };
            let taken = self.0.write(|db| {
                db.prepare(
                    "UPDATE operations SET owner = ?1 WHERE state = 0 AND owner IS ?2
                     RETURNING id, entry, step, prefix, at_ms",
                )
                .and_then(|mut take| {
                    take.query_map(params![self.0.owner, owner], |row| {
                        Ok(Unfinished {
                            id: row.get(0)?,
                            entry: row.get(1)?,
                            step: row.get(2)?,
                            prefix: row.get(3)?,
                            at_ms: row.get(4)?,
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
                })
                .map_err(fail)
            });
            let Ok(taken) = taken else {
                // The lock file stays, so that the next recovery finds them.
                continue;
            };
            found.extend(taken);
            if let Some((lock, path)) = lock {
                drop(lock);
                let _ = std::fs::remove_file(path);
            }
        }
        // Undoing before what was undone, although only one of them can be unfinished.
        found.sort_by_key(|operation| std::cmp::Reverse(operation.id));
        Ok(found)
    }

    /// Returns whether the operation is finished now.
    fn recover_one(&self, operation: &Unfinished, disk: &dyn Disk) -> Result<bool> {
        if !self.put_back(operation.id, disk)? {
            // What was announced about these items says nothing before they are there.
            self.0.release(operation.id);
            return Ok(false);
        }
        let mut open: Vec<Open> = select(
            &self.0.lock(),
            &format!(
                "SELECT {}, e.id, e.through, e.complete, e.taken, {} FROM effects e
                 WHERE e.operation = ?1 AND e.settled = 0 ORDER BY e.id",
                store::COLUMNS,
                store::KNOWN
            ),
            [operation.id],
            |row| {
                Ok(Open {
                    effect: store::effect(row, 0)?,
                    id: row.get(6)?,
                    through: row
                        .get::<_, Option<Vec<u8>>>(7)?
                        .map(|blob| store::from_blob(&blob)),
                    complete: row.get(8)?,
                    taken: row.get(9)?,
                    item: store::known(row, 10)?,
                    volume: row.get::<_, Option<i64>>(10)?.map(i64::cast_unsigned),
                })
            },
        )?;
        let mut disk = Reachable::new(disk);
        disk.arrivals = select(
            &self.0.lock(),
            "SELECT iif(kind = ?2, other, path) FROM effects
             WHERE operation = ?1 AND kind IN (?2, ?3)",
            params![operation.id, store::MOVED, store::CREATED],
            |row| {
                let path = store::from_blob(&row.get::<_, Vec<u8>>(0)?);
                Ok(names::key(path.as_os_str()))
            },
        )?
        .into_iter()
        .collect();
        disk.sort(&mut open);
        disk.left = select(
            &self.0.lock(),
            "SELECT path FROM effects WHERE operation = ?1 AND kind IN (?2, ?3) AND settled = 1",
            params![operation.id, store::MOVED, store::FOLDER_REMOVED],
            |row| {
                let path = store::from_blob(&row.get::<_, Vec<u8>>(0)?);
                Ok(names::key(path.as_os_str()))
            },
        )?
        .into_iter()
        .collect();
        let mut complete = true;
        for open in &mut open {
            disk.follow(open);
            let to = match &open.effect {
                Effect::Created { path: to, .. } | Effect::Moved { to, .. } => Some(to.clone()),
                _ => None,
            };
            let had = |kind| {
                let to = to.as_ref();
                to.map_or(Ok(false), |to| self.has_left(operation.id, to, kind))
            };
            let (replaced, lost) = (had(store::RECYCLED)?, had(store::REPLACED)?);
            match disk.outcome(open, operation, replaced) {
                Ok(mut effect) => {
                    if let Some(to) = to.as_ref().filter(|_| lost) {
                        let arrived = effect.take().is_some();
                        self.0.write(|db| {
                            // The file that was to be lost is still there.
                            db.execute(
                                "DELETE FROM effects WHERE operation = ?1 AND path = ?2
                                 AND +kind = ?3 AND NOT ?4",
                                params![operation.id, store::to_blob(to), store::REPLACED, arrived],
                            )
                            .map_err(fail)
                        })?;
                    }
                    disk.remember(open, effect.as_ref());
                    self.0.write(|db| {
                        let (entry, step) = (operation.entry, operation.step);
                        settle(db, entry, step, open.id, effect.as_ref()).map_err(fail)
                    })?;
                    if let Some(Effect::Moved { from, to, .. }) = &effect
                        && open.is_filled()
                    {
                        complete &= self.keep_rest(operation, &mut disk, from, to)?;
                    }
                }
                Err(Unreachable) => complete = false,
            }
        }
        complete = complete && self.forget_lost(operation, &mut disk)?;
        if complete {
            let folders: Vec<(Vec<u8>, Option<i64>)> = select(
                &self.0.lock(),
                "SELECT folder, volume FROM staging WHERE operation = ?1",
                [operation.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            for (folder, volume) in folders {
                let folder = store::from_blob(&folder);
                let volume = volume.map(i64::cast_unsigned);
                complete &= disk
                    .clean(&folder, volume, &operation.prefix, &open)
                    .is_ok();
            }
        }
        let there = |folder: &Path| disk.disk.facts(folder).is_ok();
        let binless = complete && self.0.is_binless(operation.entry, disk.disk, there);
        self.0.write(|db| {
            if complete {
                let amount = db
                    .query_row(
                        "SELECT items + (SELECT count(*) FROM effects WHERE operation = ?1),
                         bytes, verified, skipped FROM operations WHERE id = ?2",
                        [operation.id, operation.entry],
                        |row| {
                            Ok(Amount {
                                items: row.get(0)?,
                                bytes: row.get::<_, i64>(1)?.cast_unsigned(),
                                verified: row.get(2)?,
                                skipped: row.get(3)?,
                            })
                        },
                    )
                    .map_err(fail)?;
                let ids = (operation.id, operation.entry);
                close(db, ids, End::Interrupted, amount, binless)
                    .map(drop)
                    .map_err(fail)
            } else {
                db.execute(
                    "UPDATE operations SET owner = NULL WHERE id = ?1",
                    [operation.id],
                )
                .map(drop)
                .map_err(fail)
            }
        })?;
        Ok(complete)
    }

    /// The drive may not have stored the names of the latest copies before the power failed. Those
    /// that are gone, alone or from a new folder, were not made. Returns whether all could be
    /// looked for.
    fn forget_lost(&self, operation: &Unfinished, disk: &mut Reachable<'_>) -> Result<bool> {
        if operation.step != DO && operation.step != AGAIN {
            // Undoing and redoing give items other names, which cannot get lost alone.
            return Ok(true);
        }
        let mut before = i64::MAX;
        let mut intact = 0;
        while intact < CERTAIN {
            let latest: Vec<(i64, Effect, Option<u64>)> = select(
                &self.0.lock(),
                &format!(
                    "SELECT {}, e.id, e.volume FROM effects e WHERE e.operation = ?1
                     AND +e.kind = ?2 AND e.settled = 1 AND e.reversed = 0 AND e.id < ?3
                     ORDER BY e.id DESC LIMIT 256",
                    store::COLUMNS
                ),
                params![operation.id, store::CREATED, before],
                |row| {
                    let volume = row.get::<_, Option<i64>>(7)?.map(i64::cast_unsigned);
                    Ok((row.get(6)?, store::effect(row, 0)?, volume))
                },
            )?;
            let Some((last, ..)) = latest.last() else {
                break;
            };
            before = *last;
            for (id, effect, volume) in latest {
                let Effect::Created { path, stamp, .. } = &effect else {
                    continue;
                };
                let Ok(there) = disk.facts(path, volume) else {
                    return Ok(false);
                };
                let mut left = there.map(|_| *stamp);
                if there.is_some_and(|facts| facts.is_folder()) {
                    let Ok(found) = disk.left_in(path, &operation.prefix) else {
                        return Ok(false);
                    };
                    // Otherwise somebody changed it.
                    left = left.map(|all| if found.items < all.items { found } else { all });
                }
                if left == Some(*stamp) {
                    intact += stamp.items;
                    continue;
                }
                intact = 0;
                self.0.write(|db| match left {
                    Some(left) => keep(db, id, left).map_err(fail),
                    None => settle(db, operation.entry, operation.step, id, None).map_err(fail),
                })?;
            }
        }
        Ok(true)
    }

    /// When a folder went back only in part, what moved it can be undone again.
    fn keep_rest(
        &self,
        operation: &Unfinished,
        disk: &mut Reachable<'_>,
        from: &Path,
        to: &Path,
    ) -> Result<bool> {
        if operation.step != UNDO && operation.step != REDO {
            return Ok(true);
        }
        let there = match disk.facts(from, None) {
            Ok(there) => there,
            Err(Unreachable) => return Ok(false),
        };
        if !there.is_some_and(|facts| facts.is_folder()) {
            return Ok(true);
        }
        let earlier = "FROM effects e JOIN operations o ON o.id = e.operation
             WHERE o.entry = ?1 AND (o.step = 1) = ?2";
        let undone = operation.step == REDO;
        let own: HashSet<Vec<u16>> = select(
            &self.0.lock(),
            &format!("SELECT iif(e.kind = 1, e.other, e.path) {earlier} AND e.kind IN (0, 1)"),
            params![operation.entry, undone],
            |row| {
                let path = store::from_blob(&row.get::<_, Vec<u8>>(0)?);
                Ok(names::key(path.as_os_str()))
            },
        )?
        .into_iter()
        .collect();
        let Ok(stamp) = stamp_without(disk.disk, from, &own, &mut || Ok(())) else {
            return Ok(false);
        };
        self.0.write(|db| {
            let effect: Option<i64> = db
                .query_row(
                    &format!(
                        "SELECT e.id {earlier} AND e.kind = 1 AND e.path = ?3 AND e.other = ?4
                         ORDER BY e.id DESC LIMIT 1"
                    ),
                    params![
                        operation.entry,
                        undone,
                        store::to_blob(to),
                        store::to_blob(from)
                    ],
                    |row| row.get(0),
                )
                .optional()
                .map_err(fail)?;
            effect.map_or(Ok(()), |effect| keep(db, effect, stamp).map_err(fail))
        })?;
        Ok(true)
    }

    /// Brings items back to their places in the recycle bin, with their records, which Windows may
    /// have deleted meanwhile. Returns whether all are there.
    fn put_back(&self, operation: i64, disk: &dyn Disk) -> Result<bool> {
        let places = select(
            &self.0.lock(),
            "SELECT place, volume, record FROM aside WHERE operation = ?1",
            [operation],
            |row| {
                let place = store::from_blob(&row.get::<_, Vec<u8>>(0)?);
                Ok(Aside {
                    place,
                    volume: row.get::<_, Option<i64>>(1)?.map(i64::cast_unsigned),
                    record: row.get(2)?,
                })
            },
        )?;
        let mut disk = Reachable::new(disk);
        let mut back = |item: &Aside| -> Found<()> {
            let waits = aside(&item.place);
            if disk.facts(&waits, item.volume)?.is_some() {
                disk.rename(&waits, &item.place)?;
            } else if disk.facts(&item.place, item.volume)?.is_none() {
                return Ok(());
            }
            recycle::remember(&item.place, item.record.as_deref());
            Ok(())
        };
        // Those on other drives, too.
        let left = places.iter().filter(|item| back(item).is_err()).count();
        Ok(left == 0)
    }

    /// Whether the operation has an effect of this kind about what was at `path`: that it went to
    /// the recycle bin, or is lost.
    fn has_left(&self, operation: i64, path: &Path, kind: i64) -> Result<bool> {
        self.0
            .lock()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM effects WHERE operation = ?1 AND path = ?2
                 AND kind = ?3 AND settled = 1)",
                params![operation, store::to_blob(path), kind],
                |row| row.get(0),
            )
            .map_err(fail)
    }
}

/// A disk that tells an item that is gone from a drive that is not connected.
struct Reachable<'a> {
    disk: &'a dyn Disk,
    /// On which volumes folders are, or were; `None` when that cannot be read.
    volumes: HashMap<PathBuf, Option<Option<u64>>>,
    /// Keys of what the operation brought somewhere.
    arrivals: HashSet<Vec<u16>>,
    /// Keys of what it took away from somewhere. Another folder can have the name now.
    left: HashSet<Vec<u16>>,
    /// Folders that waited and got to another place than the one that was planned.
    elsewhere: Vec<(PathBuf, PathBuf)>,
    /// The names in folders as they are written there, until something is renamed.
    names: HashMap<PathBuf, HashSet<OsString>>,
}

impl<'a> Reachable<'a> {
    fn new(disk: &'a dyn Disk) -> Self {
        Self {
            disk,
            volumes: HashMap::new(),
            arrivals: HashSet::new(),
            left: HashSet::new(),
            elsewhere: vec![],
            names: HashMap::new(),
        }
    }

    /// Puts the changes in an order in which each finds decided what it depends on.
    fn sort(&mut self, open: &mut [Open]) {
        let waiting: Vec<bool> = open
            .iter()
            .map(|open| self.waits(open).is_ok_and(|waits| waits.is_some()))
            .collect();
        let key = |path: &Path| names::key(path.as_os_str());
        let mut arriving = HashSet::new();
        let mut ids = HashSet::new();
        for (open, _) in open.iter().zip(waiting).filter(|(_, waits)| *waits) {
            if let Effect::Moved { to, .. } = &open.effect {
                arriving.insert(key(to));
                ids.insert(open.id);
            }
        }
        let inside = |path: &Path| {
            !arriving.is_empty() && names::folders(&key(path)).any(|above| arriving.contains(above))
        };
        open.sort_by_cached_key(|open| match &open.effect {
            // Decides about the item that takes its place.
            Effect::Recycled { .. } => (0, 0),
            // Goes back only into the same folder, so those above come first.
            Effect::Moved { from, to, .. } if from == to || ids.contains(&open.id) => {
                (2, from.as_os_str().len())
            }
            // Is there only when the folder is.
            Effect::Moved { to: path, .. } | Effect::Created { path, .. } if inside(path) => (3, 0),
            _ => (1, 0),
        });
    }

    /// Notes what matters for changes that are looked at later.
    fn remember(&mut self, open: &Open, effect: Option<&Effect>) {
        if let Some(Effect::Moved { from: path, .. } | Effect::FolderRemoved { path, .. }) = effect
        {
            self.left.insert(names::key(path.as_os_str()));
        }
        if let (Effect::Moved { from, to, .. }, Some(_)) = (&open.effect, &open.through) {
            let now = match effect {
                Some(Effect::Moved { to, .. }) => to,
                _ => from,
            };
            if now != to {
                self.elsewhere.push((to.clone(), now.clone()));
            }
        }
    }

    /// Finds an item in a folder that got to another place.
    fn follow(&self, open: &mut Open) {
        if let Effect::Moved { to: path, .. } | Effect::Created { path, .. } = &mut open.effect {
            let below = |(planned, now): &(PathBuf, PathBuf)| {
                let below = path.strip_prefix(planned).ok()?;
                (!below.as_os_str().is_empty()).then(|| now.join(below))
            };
            if let Some(now) = self.elsewhere.iter().find_map(below) {
                *path = now;
            }
        }
    }

    /// `volume` is where the item was; without it any drive with the same letter counts.
    fn facts(&mut self, path: &Path, volume: Option<u64>) -> Found<Option<Facts>> {
        match self.disk.facts(path) {
            Ok(facts) => Ok(Some(facts)),
            Err(error) => self.missing(&error, path, volume).map(|()| None),
        }
    }

    /// Succeeds when `path` does not exist on a drive that is there.
    fn missing(&mut self, error: &io::Error, path: &Path, volume: Option<u64>) -> Found<()> {
        if !is_gone(error.kind()) {
            return Err(Unreachable);
        }
        let folder = path.parent().unwrap_or(path);
        let found = if let Some(known) = self.volumes.get(folder) {
            *known
        } else {
            // The folder can be gone, too. On a drive that is not there everything is.
            let root = path.ancestors().last().unwrap_or(path);
            let connected = self.disk.facts(root).is_ok();
            let folders = folder.ancestors().filter(|_| connected);
            let mut above = folders.map(|above| self.disk.facts(above));
            let gone = |found: &io::Result<Facts>| {
                let error = found.as_ref().err();
                error.is_some_and(|error| is_gone(error.kind()))
            };
            let nearest = above.find(|found| !gone(found));
            let found = nearest.and_then(io::Result::ok);
            let found = found.map(|facts| facts.id.map(|id| id.volume));
            self.volumes.insert(folder.to_owned(), found);
            found
        };
        match (found, volume) {
            // Another drive has the letter now, or the mounted one is gone.
            (Some(Some(found)), Some(volume)) if found != volume => Err(Unreachable),
            (Some(_), _) => Ok(()),
            (None, _) => Err(Unreachable),
        }
    }

    /// Whether an item that is there has its name in exactly this letter case.
    fn is_written(&mut self, path: &Path) -> Found<bool> {
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
            return Ok(false);
        };
        if !self.names.contains_key(folder) {
            let there = self.disk.list_followed(folder).map_err(|_| Unreachable)?;
            let names = there.into_iter().map(|(name, _)| name).collect();
            self.names.insert(folder.to_owned(), names);
        }
        Ok(self.names[folder].contains(name))
    }

    /// Finds out what became of an announced change, and brings an item that waits under its
    /// temporary name to a proper one.
    fn outcome(
        &mut self,
        open: &Open,
        operation: &Unfinished,
        replaced: bool,
    ) -> Found<Option<Effect>> {
        let volume = open.volume;
        let effect = || Some(open.effect.clone());
        match &open.effect {
            Effect::Created {
                path: to, stamp, ..
            }
            | Effect::Moved { to, stamp, .. }
                if stamp.items == 0 =>
            {
                self.filled(open, to, &operation.prefix, replaced)
            }
            Effect::FolderRemoved { path, .. } => {
                // Something else may have its name already.
                let there = self.facts(path, volume)?;
                let there = there.is_some_and(|facts| open.item.is_none_or(|item| item.is(&facts)));
                Ok(effect().filter(|_| open.taken && !there))
            }
            Effect::Attributes {
                path,
                before,
                after,
            } => {
                let found = self.facts(path, None)?;
                let changed = before ^ after;
                let done = found.is_some_and(|f| (f.attributes ^ after) & changed == 0);
                Ok(effect().filter(|_| done))
            }
            // Is settled when it is recorded.
            Effect::Replaced { .. } => Ok(effect()),
            Effect::Recycled { path, .. } => {
                let there = self.facts(path, volume)?;
                let still = |facts: Facts| open.item.is_some_and(|item| item.is(&facts));
                if !open.taken || there.is_some_and(still) {
                    return Ok(None);
                }
                let bin = self.in_bin(path, operation)?;
                if bin.is_none() && there.is_some() && open.item.is_none() {
                    // Nobody knows what it was, so it is taken for the same.
                    return Ok(None);
                }
                // Stays unknown when it is no longer in the recycle bin.
                Ok(Some(Effect::Recycled {
                    path: path.clone(),
                    bin: bin.unwrap_or_default(),
                }))
            }
            Effect::Created {
                path,
                source,
                stamp,
            } => {
                let there = self.facts(path, volume)?;
                let ours = there.is_some_and(|facts| match &open.through {
                    Some(_) => open.is_item(&facts, stamp.bytes),
                    None => open.is_new(&facts, replaced),
                });
                if !ours {
                    let waits = self.waits(open)?;
                    let (Some(through), None) = (waits, there) else {
                        return Ok(None);
                    };
                    let name = through.file_name().unwrap_or_default();
                    if name
                        .as_encoded_bytes()
                        .starts_with(operation.prefix.as_bytes())
                    {
                        self.rename(through, path)?;
                    } else if self.disk.unrecycle(through, path).is_err() {
                        // It stays in the recycle bin, where the earlier operation put it.
                        return Ok(None);
                    }
                }
                self.created(path, source.clone()).map(Some)
            }
            Effect::Moved { from, to, stamp } => {
                if let Some(through) = self.waits(open)? {
                    return self.leave(open, through, from, to, replaced);
                }
                let there = self.facts(to, volume)?;
                if !there.is_some_and(|facts| open.is_item(&facts, stamp.bytes)) {
                    return Ok(None);
                }
                if from == to {
                    // Into another folder that has the name of the old one now.
                    return Ok(effect().filter(|_| self.folder_left(from)));
                }
                if names::key(from.as_os_str()) == names::key(to.as_os_str()) {
                    let written = self.is_written(to)?;
                    // Only the letter case changes, so both names lead to the same item.
                    return Ok(effect().filter(|_| written));
                }
                // Without an identity both can look like the item; then nothing was moved.
                let original = self.facts(from, None)?;
                let original = original.filter(|facts| {
                    if open.complete {
                        facts.is_folder() || facts.size == stamp.bytes
                    } else {
                        open.is_item(facts, stamp.bytes)
                    }
                });
                match original {
                    None => Ok(effect()),
                    // Copied to another drive; the original was not deleted yet.
                    Some(_) if open.complete => self.created(to, Some(from.clone())).map(Some),
                    Some(_) => Ok(None),
                }
            }
        }
    }

    /// A new folder that was being filled gets the stamp of what is complete in it.
    fn filled(
        &mut self,
        open: &Open,
        to: &Path,
        prefix: &str,
        replaced: bool,
    ) -> Found<Option<Effect>> {
        let there = self.facts(to, open.volume)?;
        let Some(facts) = there.filter(Facts::is_folder) else {
            return Ok(None);
        };
        let new = open.is_new(&facts, replaced);
        if new || open.item.is_none() {
            // Also in doubt: only this operation uses the prefix.
            self.clean_below(to, prefix)?;
        }
        if !new {
            return Ok(None);
        }
        let mut effect = open.effect.clone();
        if let Effect::Created { stamp, .. } | Effect::Moved { stamp, .. } = &mut effect {
            // The source of a move may still be there with what was not moved yet.
            *stamp = self.stamp(to)?;
        }
        Ok(Some(effect))
    }

    /// What is left of a new folder, after everything in it that has a temporary name is deleted.
    fn left_in(&self, folder: &Path, prefix: &str) -> Found<Stamp> {
        self.clean_below(folder, prefix)?;
        self.stamp(folder)
    }

    /// Deletes unfinished copies in a new folder and all folders in it.
    fn clean_below(&self, folder: &Path, prefix: &str) -> Found<()> {
        let mut folders = vec![folder.to_owned()];
        while let Some(folder) = folders.pop() {
            for (name, facts) in self.disk.list(&folder).map_err(|_| Unreachable)? {
                let path = folder.join(&name);
                if name.as_encoded_bytes().starts_with(prefix.as_bytes()) {
                    self.delete(&path, &facts).map_err(|_| Unreachable)?;
                } else if facts.is_folder() {
                    folders.push(path);
                }
            }
        }
        Ok(())
    }

    /// The place of an item in the recycle bin, or `None` when it is not there.
    fn in_bin(&self, path: &Path, operation: &Unfinished) -> Found<Option<PathBuf>> {
        let since = since_1601(operation.at_ms);
        self.disk.recycled(path, since).map_err(|_| Unreachable)
    }

    /// The temporary name, if the item or its copy is there.
    fn waits<'o>(&mut self, open: &'o Open) -> Found<Option<&'o Path>> {
        let Some(through) = open.through.as_deref() else {
            return Ok(None);
        };
        let facts = self.facts(through, open.volume)?;
        Ok(facts.map(|_| through))
    }

    /// Whether a folder above an old path is no longer the one in which the item was.
    fn folder_left(&self, from: &Path) -> bool {
        let own = names::key(from.as_os_str());
        names::folders(&own).any(|folder| self.left.contains(folder))
    }

    /// Ends a move that stopped at its temporary name.
    fn leave(
        &mut self,
        open: &Open,
        through: &Path,
        from: &Path,
        to: &Path,
        replaced: bool,
    ) -> Found<Option<Effect>> {
        let free_to = self.facts(to, None)?.is_none();
        if open.complete {
            // A copy. It is needed when the original or what it replaces is gone.
            let original = self.facts(from, None)?.is_some();
            if original && !(replaced && free_to) {
                return Ok(None);
            }
            let to = self.rename_near(through, to)?;
            return if original {
                self.created(&to, Some(from.to_owned())).map(Some)
            } else {
                Ok(Some(open.moved_to(to)))
            };
        }
        if !self.folder_left(from)
            && self.facts(from, None)?.is_none()
            && self.rename(through, from).is_ok()
        {
            return Ok(None);
        }
        // Another item has the old name already, as in the middle of an exchange, or the folder
        // of the old name moved away. The folder of the new one may not be there yet.
        let beside = through.with_file_name(from.file_name().unwrap_or_default());
        self.rename_near(through, to)
            .or_else(|_| self.rename_near(through, &beside))
            .map(|to| Some(open.moved_to(to)))
    }

    fn rename(&mut self, from: &Path, to: &Path) -> Found<()> {
        self.names.clear();
        self.disk.rename(from, to).map_err(|_| Unreachable)
    }

    /// Renames to `to`, or to the next free name when that is taken.
    fn rename_near(&mut self, from: &Path, to: &Path) -> Found<PathBuf> {
        self.names.clear();
        let name = to.file_name().ok_or(Unreachable)?;
        let folder = self.disk.facts(from).is_ok_and(|facts| facts.is_folder());
        let others = (2..1000).map(|n| to.with_file_name(names::numbered(name, folder, n)));
        for to in std::iter::once(to.to_owned()).chain(others) {
            match self.disk.rename(from, &to) {
                Ok(()) => return Ok(to),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => break,
            }
        }
        Err(Unreachable)
    }

    fn stamp(&self, path: &Path) -> Found<Stamp> {
        stamp_without(self.disk, path, &self.arrivals, &mut || Ok(())).map_err(|_| Unreachable)
    }

    fn created(&self, path: &Path, source: Option<PathBuf>) -> Found<Effect> {
        Ok(Effect::Created {
            path: path.to_owned(),
            source,
            stamp: self.stamp(path)?,
        })
    }

    /// Deletes what the operation left in a folder under temporary names.
    fn clean(
        &mut self,
        folder: &Path,
        volume: Option<u64>,
        prefix: &str,
        open: &[Open],
    ) -> Found<()> {
        let entries = match self.disk.list_followed(folder) {
            Ok(entries) => entries,
            Err(error) => return self.missing(&error, folder, volume),
        };
        let mut result = Ok(());
        for (name, _) in entries {
            if !name.as_encoded_bytes().starts_with(prefix.as_bytes()) {
                continue;
            }
            let path = folder.join(&name);
            if let Some(name) = names::waited(prefix, &name) {
                // An item that has left this name already, but the disk lost that.
                result = result.and(self.rename_near(&path, &folder.join(name)).map(drop));
                continue;
            }
            let Ok(facts) = self.disk.facts(&path) else {
                result = Err(Unreachable);
                continue;
            };
            // The only copy of an item is never deleted, even if it was announced wrongly.
            let item = open
                .iter()
                .filter(|open| !open.complete)
                .filter_map(|open| open.item?.id)
                .any(|id| facts.id == Some(id));
            if !item && self.delete(&path, &facts).is_err() {
                result = Err(Unreachable);
            }
        }
        result
    }

    fn delete(&self, path: &Path, facts: &Facts) -> Result<()> {
        let failed = |error: io::Error| crate::paths::failed(&error, path);
        if !facts.is_folder() {
            return match self.disk.remove_file(path, facts) {
                Err(error) if error.code == ErrorCode::NotFound => Ok(()),
                result => result,
            };
        }
        for (name, facts) in self.disk.list(path).map_err(failed)? {
            self.delete(&path.join(name), &facts)?;
        }
        self.disk.remove_folder(path).map_err(failed)
    }
}

impl Open {
    /// Whether this is a folder into which items were brought one by one.
    fn is_filled(&self) -> bool {
        matches!(
            &self.effect,
            Effect::Created { stamp, .. } | Effect::Moved { stamp, .. } if stamp.items == 0
        )
    }

    /// Whether this is the item that was announced. When it could not be read then, the size
    /// has to do.
    fn is_item(&self, facts: &Facts, size: u64) -> bool {
        match self.item {
            Some(item) => item.is(facts),
            None => facts.is_folder() || facts.size == size,
        }
    }

    /// Whether this came after the announcement, and not what had the name already, so that
    /// creating the new item failed. Dates tell nothing about that: the drive can be on another
    /// computer with another clock. `replaced` says that the earlier item left.
    fn is_new(&self, facts: &Facts, replaced: bool) -> bool {
        !self.taken || self.item.map_or(replaced, |item| !item.is(facts))
    }

    fn moved_to(&self, to: PathBuf) -> Effect {
        match &self.effect {
            Effect::Moved { from, stamp, .. } => Effect::Moved {
                from: from.clone(),
                to,
                stamp: *stamp,
            },
            other => other.clone(),
        }
    }
}
