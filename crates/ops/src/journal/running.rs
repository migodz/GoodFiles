//! The record of an operation while it is carried out.

use super::store::{self, Stored};
use super::{AGAIN, Amount, DO, End, Inner, Known, REDO, UNDO, fail};
use crate::disk::{Disk, Facts, FileId};
use crate::effects::{Aside, Effect, Recorder, Stamp};
use crate::names::waited;
use crate::room::aside;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// An operation that is being carried out.
pub struct Running {
    pub(super) journal: Arc<Inner>,
    pub(super) disk: Arc<dyn Disk>,
    pub(super) id: i64,
    pub(super) entry: i64,
    pub(super) step: i64,
    pub(super) prefix: String,
    pub(super) finished: bool,
}

impl Running {
    /// The entry that this makes, undoes or redoes.
    pub fn entry(&self) -> u64 {
        self.entry.cast_unsigned()
    }

    /// Ends the operation, whose entry shows `end` and `amount` from now on when this is no
    /// undo or redo. Returns whether the entry can be undone now.
    ///
    /// Announced changes that were not settled, and items that are still beside the recycle bin,
    /// leave the operation unfinished, as a crash would, and the next
    /// [`Journal::recover`](super::Journal::recover) settles them.
    pub fn conclude(self, end: End, amount: Amount) -> Result<bool> {
        let binless = self.is_binless();
        self.close(end, amount, binless)
    }

    fn is_binless(&self) -> bool {
        // Its drives were there a moment ago.
        matches!(self.step, DO | AGAIN)
            && self.journal.is_binless(self.entry, &*self.disk, |_| true)
    }

    fn close(mut self, end: End, amount: Amount, binless: bool) -> Result<bool> {
        let done = self.journal.write(|db| {
            let open: bool = db
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM effects WHERE operation = ?1 AND settled = 0)
                     OR EXISTS (SELECT 1 FROM aside WHERE operation = ?1)",
                    [self.id],
                    |row| row.get(0),
                )
                .map_err(fail)?;
            if open {
                return Err(ErrorCode::Internal.into());
            }
            let ids = (self.id, self.entry);
            let can_undo = super::close(db, ids, end, amount, binless).map_err(fail)?;
            if self.step == DO {
                // Nothing happened, so there is nothing to tell.
                db.execute(
                    "DELETE FROM operations WHERE id = ?1 AND empty = 1 AND transfer = 0",
                    [self.id],
                )
                .map_err(fail)?;
            }
            Ok(can_undo)
        })?;
        self.finished = true;
        Ok(done)
    }

    #[cfg(test)]
    pub fn finish(self, end: End, items: u32) -> Result<bool> {
        self.finish_unless(end, items, || false)
    }

    /// Writes nothing when the power failed while the disk was asked.
    #[cfg(test)]
    pub fn finish_unless(
        self,
        end: End,
        items: u32,
        failed: impl FnOnce() -> bool,
    ) -> Result<bool> {
        let amount = Amount {
            items,
            ..Amount::default()
        };
        let binless = self.is_binless();
        if failed() {
            return Err(ErrorCode::Internal.into());
        }
        self.close(end, amount, binless)
    }

    /// Forgets an operation that has written nothing.
    pub fn withdraw(mut self) -> Result<()> {
        self.journal.write(|db| {
            db.execute("DELETE FROM operations WHERE id = ?1", [self.id])
                .map_err(fail)
                .map(drop)
        })?;
        self.finished = true;
        Ok(())
    }

    fn has_changed(&self, db: &Connection) -> Result<()> {
        db.prepare_cached("UPDATE operations SET changed = 1 WHERE id = ?1")
            .and_then(|mut mark| mark.execute([self.id]))
            .map_err(fail)
            .map(drop)
    }

    /// What has the name `path`, and whether something may have it.
    fn look(&self, path: &Path) -> (Option<Facts>, bool) {
        match self.disk.facts(path) {
            Ok(facts) => (Some(facts), true),
            Err(e) => (None, !is_gone(e.kind())),
        }
    }

    fn row<'a>(&self, effect: &Effect, through: Option<&'a Path>) -> Result<Announced<'a>> {
        let mut row = Announced {
            effect: Stored::new(effect),
            through,
            complete: false,
            taken: false,
            volume: None,
            item: None,
        };
        let waiting = through.map(|path| {
            let there = self.disk.facts(path);
            // An item of the recycle bin may be beside it for now.
            there.or_else(|e| self.disk.facts(&aside(path)).map_err(|_| e))
        });
        row.item = match waiting {
            Some(Ok(facts)) => {
                // Or the item itself, which waits there already and gets another place now.
                let name = through.and_then(Path::file_name).unwrap_or_default();
                row.complete = waited(&self.prefix, name).is_none();
                Some(facts)
            }
            // Whether that is a complete copy must not be recorded wrongly.
            Some(Err(e)) if !is_gone(e.kind()) => return Err(ErrorInfo::from_io(&e)),
            _ => match effect {
                // This is what has the name of the new item until now.
                Effect::Created { path: to, .. } => self.arrival(&mut row, to),
                Effect::Moved { to, stamp, .. } if stamp.items == 0 => self.arrival(&mut row, to),
                Effect::Moved { from: path, .. }
                | Effect::Recycled { path, .. }
                | Effect::FolderRemoved { path, .. } => {
                    let (there, taken) = self.look(path);
                    row.taken = taken;
                    there
                }
                Effect::Attributes { .. } | Effect::Replaced { .. } => None,
            },
        };
        let id = row.item.and_then(|facts| facts.id);
        row.volume = row.volume.or(id.map(|id| id.volume));
        Ok(row)
    }

    fn arrival(&self, row: &mut Announced<'_>, to: &Path) -> Option<Facts> {
        let (there, taken) = self.look(to);
        row.taken = taken;
        if there.is_none() {
            // Only the drive is known yet, from the folder above.
            let above = to.parent().and_then(|p| self.disk.facts(p).ok());
            row.volume = above.and_then(|facts| facts.id).map(|id| id.volume);
        }
        there
    }
}

/// An effect as it is written when it is announced.
struct Announced<'a> {
    effect: Stored,
    through: Option<&'a Path>,
    complete: bool,
    taken: bool,
    volume: Option<u64>,
    item: Option<Facts>,
}

pub(super) fn is_gone(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::NotFound | ErrorKind::NotADirectory)
}

impl Recorder for Running {
    fn prefix(&self) -> &str {
        &self.prefix
    }

    fn staging(&self, folder: &Path) -> Result<()> {
        let id = self.disk.facts(folder).ok().and_then(|f| f.id);
        self.journal.write(|db| {
            db.prepare_cached("INSERT OR IGNORE INTO staging VALUES (?1, ?2, ?3)")
                .and_then(|mut insert| {
                    let volume = id.map(|FileId { volume, .. }| volume.cast_signed());
                    insert.execute(params![self.id, store::to_blob(folder), volume])
                })
                .map_err(fail)
                .map(drop)
        })
    }

    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        // Files are looked up before the database is locked.
        let rows = changes
            .iter()
            .map(|(effect, through)| self.row(effect, through.as_deref()))
            .collect::<Result<Vec<_>>>()?;
        // Nothing happens before all are stored. What a crash leaves of them did not happen.
        let (ids, result) = self.journal.write_parts(&rows, |db, row| {
            let known = row.item.as_ref().map(Known::of);
            let id = known.and_then(|known| known.id);
            db.prepare_cached(
                "INSERT INTO effects (operation, kind, path, other, a, b, digest, through,
                     complete, taken, volume, file, folder, size, date)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            )
            .and_then(|mut insert| {
                insert.insert(params![
                    self.id,
                    row.effect.kind,
                    row.effect.path,
                    row.effect.other,
                    row.effect.a,
                    row.effect.b,
                    row.effect.digest,
                    row.through.map(store::to_blob),
                    row.complete,
                    row.taken,
                    row.volume.map(u64::cast_signed),
                    id.map(|id| id.file.to_le_bytes()),
                    known.map(|known| known.folder),
                    known.map(|known| known.size.cast_signed()),
                    known.map(|known| known.date),
                ])
            })
            .map(i64::cast_unsigned)
            .map_err(fail)
        });
        if result.is_err() {
            // None of them will happen. Should this fail, too, the next recovery finds that out.
            let _ = self.journal.write_parts(&ids, |db, id| {
                db.prepare_cached("DELETE FROM effects WHERE id = ?1")
                    .and_then(|mut delete| delete.execute([id.cast_signed()]))
                    .map_err(fail)
            });
        }
        result.map(|()| ids)
    }

    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
        // The disk is changed already. Those that a crash leaves are compared with it like all
        // others that were not settled.
        let (_, result) = self.journal.write_parts(results, |db, (id, effect)| {
            settle(db, self.entry, self.step, id.cast_signed(), effect.as_ref()).map_err(fail)
        });
        result
    }

    fn reversed(&self, effects: &[u64]) -> Result<()> {
        if effects.is_empty() {
            return self.journal.write(|db| self.has_changed(db));
        }
        let mut first = true;
        let (_, result) = self.journal.write_parts(effects, |db, effect| {
            if std::mem::take(&mut first) {
                self.has_changed(db)?;
            }
            db.prepare_cached("UPDATE effects SET reversed = 1 WHERE id = ?1")
                .and_then(|mut mark| mark.execute([effect.cast_signed()]))
                .map_err(fail)
        });
        result
    }

    fn kept(&self, effect: u64, stamp: Stamp) -> Result<()> {
        self.journal.write(|db| {
            keep(db, effect.cast_signed(), stamp).map_err(fail)?;
            self.has_changed(db)
        })
    }

    fn set_aside(&self, places: &[Aside]) -> Result<()> {
        self.journal.write(|db| {
            let mut insert = db
                .prepare_cached("INSERT OR IGNORE INTO aside VALUES (?1, ?2, ?3, ?4)")
                .map_err(fail)?;
            for item in places {
                let volume = item.volume.map(u64::cast_signed);
                let place = store::to_blob(&item.place);
                insert
                    .execute(params![self.id, place, volume, item.record])
                    .map_err(fail)?;
            }
            Ok(())
        })
    }

    fn nothing_aside(&self) -> Result<()> {
        self.journal.write(|db| {
            db.execute("DELETE FROM aside WHERE operation = ?1", [self.id])
                .map_err(fail)
                .map(drop)
        })
    }

    fn refine(&self, effect: u64, parts: &[Effect]) -> Result<Vec<u64>> {
        self.journal.write(|db| {
            let operation: i64 = db
                .query_row(
                    "DELETE FROM effects WHERE id = ?1 AND settled = 1 RETURNING operation",
                    [effect.cast_signed()],
                    |row| row.get(0),
                )
                .map_err(fail)?;
            let mut insert = db
                .prepare_cached(
                    "INSERT INTO effects (operation, kind, path, other, a, b, digest, settled)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
                )
                .map_err(fail)?;
            parts
                .iter()
                .map(|part| {
                    let row = Stored::new(part);
                    insert
                        .insert(params![
                            operation, row.kind, row.path, row.other, row.a, row.b, row.digest
                        ])
                        .map(i64::cast_unsigned)
                        .map_err(fail)
                })
                .collect()
        })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.finished {
            self.journal.release(self.id);
        }
    }
}

/// Settles one effect. When an undo or redo made it, the effect that it takes back is marked
/// in the same transaction.
pub(super) fn settle(
    db: &Connection,
    entry: i64,
    step: i64,
    id: i64,
    effect: Option<&Effect>,
) -> rusqlite::Result<()> {
    let Some(effect) = effect else {
        return db
            .prepare_cached("DELETE FROM effects WHERE id = ?1")?
            .execute([id])
            .map(drop);
    };
    let row = Stored::new(effect);
    let values = params![id, row.kind, row.path, row.other, row.a, row.b, row.digest];
    // Mostly it turned out as announced, and then the indexes can stay as they are.
    let as_announced = db
        .prepare_cached(
            "UPDATE effects SET a = ?5, b = ?6, digest = ?7, settled = 1, through = NULL,
             volume = iif(+kind = 0, volume, NULL), file = NULL, folder = NULL, size = NULL,
             date = NULL WHERE id = ?1 AND +kind = ?2 AND path = ?3 AND other IS ?4",
        )?
        .execute(values)?;
    if as_announced == 0 {
        db.prepare_cached(
            "UPDATE effects SET kind = ?2, path = ?3, other = ?4, a = ?5, b = ?6, digest = ?7,
             settled = 1, through = NULL, volume = iif(+?2 = 0, volume, NULL), file = NULL,
             folder = NULL, size = NULL, date = NULL WHERE id = ?1",
        )?
        .execute(values)?;
    }
    if row.kind == store::MOVED && step != DO {
        join_moves(db, entry, step, id, &row)?;
    }
    if step == DO || step == AGAIN {
        return Ok(());
    }
    let (kind, path, other) = match row.kind {
        // Also the removal of a folder, below.
        store::CREATED => (store::RECYCLED, &row.path, None),
        store::RECYCLED | store::FOLDER_REMOVED => (store::CREATED, &row.path, None),
        store::MOVED => (
            store::MOVED,
            row.other.as_ref().unwrap_or(&row.path),
            Some(&row.path),
        ),
        _ => (row.kind, &row.path, None),
    };
    let also = if row.kind == store::CREATED {
        store::FOLDER_REMOVED
    } else {
        kind
    };
    // SQLite compiles a query again whenever a value is bound that could change its plan: one for
    // a plain `kind`, on which an index depends, or a 0 or 1 that is compared alone.
    let reversed = db
        .prepare_cached(
            "UPDATE effects SET reversed = 1 WHERE id = (
                 SELECT e.id FROM effects e JOIN operations o ON o.id = e.operation
                 WHERE e.path = ?1 AND e.other IS coalesce(?2, e.other)
                 AND +e.kind IN (?3, ?6)
                 AND e.reversed = 0 AND o.entry = ?4 AND (o.step = 1) = (?5 = 1)
                 ORDER BY e.id DESC LIMIT 1)",
        )?
        .execute(params![path, other, kind, entry, step == REDO, also])?;
    if reversed == 0 && row.kind == store::MOVED {
        // The item got another name than the one that it had before, from which the next
        // attempt can start.
        db.prepare_cached(&format!(
            "UPDATE effects SET other = ?4 WHERE id = ({MOVED_TO} AND (o.step = 1) = (?3 = 1)
             ORDER BY e.id DESC LIMIT 1)"
        ))?
        .execute(params![row.path, entry, step == REDO, row.other])?;
    }
    Ok(())
}

/// See [`Recorder::kept`].
pub(super) fn keep(db: &Connection, effect: i64, stamp: Stamp) -> rusqlite::Result<()> {
    let stamp = store::stamp(stamp);
    db.prepare_cached("UPDATE effects SET reversed = 0, a = ?2, b = ?3, digest = ?4 WHERE id = ?1")?
        .execute(params![effect, stamp.0, stamp.1, stamp.2])
        .map(drop)
}

/// The effect of an entry that moved an item to a path.
const MOVED_TO: &str = "SELECT e.id FROM effects e JOIN operations o ON o.id = e.operation
    WHERE e.other = ?1 AND e.kind = 1 AND e.reversed = 0 AND o.entry = ?2";

/// Makes one move of two when an earlier attempt had brought the item only to another name.
/// All effects that are taken back together have to be independent of their order.
fn join_moves(
    db: &Connection,
    entry: i64,
    step: i64,
    id: i64,
    row: &Stored,
) -> rusqlite::Result<()> {
    // Spares looking for the path of every item in the first attempt.
    let is_first = db
        .prepare_cached(
            "SELECT NOT EXISTS (SELECT 1 FROM operations WHERE entry = ?1
             AND (step = 1) = (?2 = 1) AND id < (SELECT operation FROM effects WHERE id = ?3))",
        )?
        .query_row(params![entry, step == UNDO, id], |row| row.get(0))?;
    if is_first {
        return Ok(());
    }
    let earlier: Option<(i64, Vec<u8>)> = db
        .prepare_cached(&format!(
            "SELECT id, path FROM effects WHERE id = ({MOVED_TO} AND (o.step = 1) = (?3 = 1)
             AND o.id < (SELECT operation FROM effects WHERE id = ?4)
             ORDER BY e.id DESC LIMIT 1)"
        ))?
        .query_row(params![row.path, entry, step == UNDO, id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    let Some((earlier, from)) = earlier else {
        return Ok(());
    };
    db.prepare_cached("UPDATE effects SET path = ?2 WHERE id = ?1")?
        .execute(params![id, from])?;
    db.prepare_cached("DELETE FROM effects WHERE id = ?1")?
        .execute([earlier])
        .map(drop)
}
