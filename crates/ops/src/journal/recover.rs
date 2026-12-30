//! Finds operations that a crash or power failure ended, and brings files and journal to an
//! orderly state: every item has its proper name, and the journal says what happened.

use super::{
    End, Journal, REDO, UNDO, close, fail, keep, lock_file, open_lock, select, settle, store,
};
use crate::disk::{Disk, Facts, FileId, since_1601};
use crate::effects::{Effect, Stamp};
use crate::names;
use crate::stamp::stamp_without;
use gf_contracts::ErrorCode;
use gf_runtime::Result;
use rusqlite::{OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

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
    at_ms: i64,
    prefix: String,
}

/// An announced effect that was not settled.
struct Open {
    id: i64,
    effect: Effect,
    through: Option<PathBuf>,
    /// The temporary name holds a copy, not the item itself.
    complete: bool,
    item: Option<FileId>,
    /// Drive of the item.
    volume: Option<u64>,
}

impl Journal {
    /// Settles and cleans up what other copies of the application left unfinished when they
    /// ended, and operations of this one that were dropped. Leaves running ones alone. Can be
    /// called again, for example when a drive was connected.
    pub fn recover(&self) -> Result<Recovered> {
        self.recover_on(&*self.0.disk)
    }

    /// Like [`Journal::recover`], for what can only be reached in another way, such as with
    /// more rights.
    pub fn recover_on(&self, disk: &dyn Disk) -> Result<Recovered> {
        let mut result = Recovered::default();
        for operation in self.abandoned()? {
            if self.recover_one(&operation, disk)? {
                result.finished += 1;
            } else {
                result.waiting += 1;
            }
        }
        Ok(result)
    }

    /// Takes over operations whose owner is gone, so that no other process works on them.
    fn abandoned(&self) -> Result<Vec<Unfinished>> {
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
            found.extend(self.0.write(|db| {
                db.prepare(
                    "UPDATE operations SET owner = ?1 WHERE state = 0 AND owner IS ?2
                     RETURNING id, entry, step, at_ms, prefix",
                )
                .and_then(|mut take| {
                    take.query_map(params![self.0.owner, owner], |row| {
                        Ok(Unfinished {
                            id: row.get(0)?,
                            entry: row.get(1)?,
                            step: row.get(2)?,
                            at_ms: row.get(3)?,
                            prefix: row.get(4)?,
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
                })
                .map_err(fail)
            })?);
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
        let mut open: Vec<Open> = select(
            &self.0.lock(),
            &format!(
                "SELECT {}, e.id, e.through, e.complete, e.volume, e.file FROM effects e
                 WHERE e.operation = ?1 AND e.settled = 0 ORDER BY e.id",
                store::COLUMNS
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
                    item: store::file_id(row, 9)?,
                    volume: row.get::<_, Option<i64>>(9)?.map(i64::cast_unsigned),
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
            let replaced = match &open.effect {
                Effect::Created { path: to, .. } | Effect::Moved { to, .. } => {
                    self.is_recycled(operation.id, to)?
                }
                _ => false,
            };
            match disk.outcome(open, operation, replaced) {
                Ok(effect) => {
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
        self.0.write(|db| {
            if complete {
                let items: u32 = db
                    .query_row(
                        "SELECT count(*) FROM effects WHERE operation = ?1",
                        [operation.id],
                        |row| row.get(0),
                    )
                    .map_err(fail)?;
                close(db, operation.id, operation.entry, End::Interrupted, items)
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

    /// Whether the operation moved what was at `path` to the recycle bin.
    fn is_recycled(&self, operation: i64, path: &Path) -> Result<bool> {
        self.0
            .lock()
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM effects WHERE operation = ?1 AND path = ?2
                 AND kind = ?3 AND settled = 1)",
                params![operation, store::to_blob(path), store::RECYCLED],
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
}

impl<'a> Reachable<'a> {
    fn new(disk: &'a dyn Disk) -> Self {
        Self {
            disk,
            volumes: HashMap::new(),
            arrivals: HashSet::new(),
            left: HashSet::new(),
            elsewhere: vec![],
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
        if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) {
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
                let kind = found.as_ref().map_err(io::Error::kind);
                matches!(kind, Err(ErrorKind::NotFound | ErrorKind::NotADirectory))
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
                self.filled(open, to, operation)
            }
            Effect::FolderRemoved { path, .. } => {
                // Something else may have its name already.
                let there = self.facts(path, volume)?;
                let there = there.is_some_and(|facts| open.is_item(&facts, facts.size));
                Ok(effect().filter(|_| !there))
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
            Effect::Recycled { path, .. } => {
                if let Some(through) = self.waits(open)? {
                    // It was about to be deleted for good.
                    self.rename_near(through, path)?;
                    return Ok(None);
                }
                let there = self.facts(path, volume)?;
                if there.is_some_and(|facts| open.is_item(&facts, facts.size)) {
                    return Ok(None);
                }
                // Stays unknown when it is no longer in the recycle bin.
                let bin = self.disk.recycled(path, since_1601(operation.at_ms));
                let bin = bin.unwrap_or_default();
                Ok(Some(Effect::Recycled {
                    path: path.clone(),
                    bin,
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
                    None => {
                        let was_there = open.item.is_some() && open.item == facts.id;
                        !was_there && operation.may_have_created(&facts)
                    }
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
                // Without an identity both can look like the item; then nothing was moved.
                let original = self.facts(from, None)?;
                let original = original
                    .filter(|facts| facts.is_folder() || facts.size == stamp.bytes)
                    .filter(|_| open.complete || open.item.is_none());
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
    fn filled(&mut self, open: &Open, to: &Path, operation: &Unfinished) -> Found<Option<Effect>> {
        let there = self.facts(to, open.volume)?;
        if !there.is_some_and(|facts| facts.is_folder() && operation.may_have_created(&facts)) {
            return Ok(None);
        }
        self.clean_below(to, &operation.prefix)?;
        let mut effect = open.effect.clone();
        if let Effect::Created { stamp, .. } | Effect::Moved { stamp, .. } = &mut effect {
            // The source of a move may still be there with what was not moved yet.
            *stamp = self.stamp(to)?;
        }
        Ok(Some(effect))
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

    fn rename(&self, from: &Path, to: &Path) -> Found<()> {
        self.disk.rename(from, to).map_err(|_| Unreachable)
    }

    /// Renames to `to`, or to the next free name when that is taken.
    fn rename_near(&self, from: &Path, to: &Path) -> Found<PathBuf> {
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
        let entries = match self.disk.list(folder) {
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
                .any(|open| !open.complete && open.item.is_some() && open.item == facts.id);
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

/// Some file systems store dates only to two seconds.
const TOLERANCE_MS: i64 = 2000;

impl Unfinished {
    /// False for an item that was there before, so that creating this one failed.
    fn may_have_created(&self, facts: &Facts) -> bool {
        facts.created_ms() + TOLERANCE_MS >= self.at_ms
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

    /// Whether this is the item that was announced. File systems without identities have
    /// to do with the size.
    fn is_item(&self, facts: &Facts, size: u64) -> bool {
        match (self.item, facts.id) {
            (Some(item), Some(id)) => item == id,
            _ => facts.is_folder() || facts.size == size,
        }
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
