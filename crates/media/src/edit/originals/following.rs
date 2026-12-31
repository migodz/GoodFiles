//! Keeps up with the files that `ops` moves, deletes, restores and copies.

use super::{Originals, now_ms, place_of, put};
use crate::edit::disk::Target;
use gf_contracts::ops::ItemsChanged;
use gf_contracts::{ErrorCode, path_from_text};
use gf_runtime::CancelToken;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Who looks through new files. One at a time, and at most one more who waits for it.
#[derive(Default)]
pub(super) struct Looking {
    now: Mutex<()>,
    waiting: AtomicBool,
}

/// Those of the lines whose file is at the place or in the folder of this name. The part of
/// the place that follows the name is the same after the folder has moved.
fn lines_at(database: &Connection, place: &str, state: i32) -> rusqlite::Result<Vec<Line>> {
    // The names in a folder are between the separator and the character after it.
    let (separator, after) = if cfg!(windows) {
        ('\\', ']')
    } else {
        ('/', '0')
    };
    let place = place.trim_end_matches(separator);
    let mut find = database.prepare_cached(
        "SELECT id, place, ended FROM files
         WHERE state = ?1 AND (place = ?2 OR place > ?3 AND place < ?4) ORDER BY id",
    )?;
    let inside = (format!("{place}{separator}"), format!("{place}{after}"));
    let found = find.query_map(params![state, place, inside.0, inside.1], |row| {
        let whole: String = row.get(1)?;
        Ok(Line {
            id: row.get(0)?,
            rest: whole[place.len()..].to_owned(),
            ended: row.get::<_, Option<i64>>(2)?.unwrap_or(0),
        })
    })?;
    found.collect()
}

struct Line {
    id: i64,
    rest: String,
    ended: i64,
}

fn place_of_text(text: &str) -> String {
    place_of(&path_from_text(text))
}

/// Nothing was here before, so whatever was known about this place is somewhere else.
fn clear(database: &Connection, place: &str) -> rusqlite::Result<()> {
    database.execute(
        "UPDATE files SET place = NULL WHERE place = ?1 AND state = 0",
        [place],
    )?;
    Ok(())
}

/// Everything in one event has happened at the same time. Returns the lines about files that
/// were deleted.
fn apply(database: &Connection, changed: &ItemsChanged) -> rusqlite::Result<Vec<i64>> {
    let moved = changed.moved.iter();
    let moved = moved.map(|one| (place_of_text(&one.from), Some(place_of_text(&one.to))));
    let removed = changed.removed.iter().map(|one| (place_of_text(one), None));
    let mut left: Vec<_> = moved.chain(removed).collect();
    // What has happened to a file itself counts more than what has happened to its folder.
    left.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));
    let (mut arrived, mut ended) = (vec![], vec![]);
    for (from, to) in &left {
        for line in lines_at(database, from, 0)? {
            // So that those that arrive at the same place are not mistaken for it.
            match to {
                Some(to) => {
                    database.execute("UPDATE files SET place = NULL WHERE id = ?1", [line.id])?;
                    arrived.push((line.id, format!("{to}{}", line.rest)));
                }
                None => {
                    database.execute(
                        "UPDATE files SET state = 2, ended = ?2 WHERE id = ?1",
                        params![line.id, now_ms()],
                    )?;
                    ended.push(line.id);
                }
            }
        }
    }
    for restored in &changed.restored {
        let (from, to) = (place_of_text(&restored.from), place_of_text(&restored.to));
        let lines = lines_at(database, &from, 2)?;
        // Several files can have been deleted at the same place, one after another.
        let away = |line: &Line| match restored.deleted_ms {
            Some(time) => line.ended.abs_diff(time),
            None => line.ended.abs_diff(i64::MAX),
        };
        let nearest = lines.iter().map(away).min();
        for line in lines.iter().filter(|line| Some(away(line)) == nearest) {
            arrived.push((line.id, format!("{to}{}", line.rest)));
        }
    }
    let to = changed.moved.iter().map(|one| &one.to);
    let to = to.chain(changed.restored.iter().map(|one| &one.to));
    for path in to.chain(&changed.created) {
        clear(database, &place_of_text(path))?;
    }
    for (_, place) in &arrived {
        clear(database, place)?;
    }
    for (id, place) in &arrived {
        database.execute(
            "UPDATE files SET place = ?2, state = 0, ended = NULL WHERE id = ?1",
            params![id, place],
        )?;
    }
    let mut note = database.prepare_cached("INSERT OR IGNORE INTO created VALUES (?1)")?;
    for path in &changed.created {
        note.execute([path])?;
    }
    Ok(ended)
}

impl Originals {
    /// Notes where the files are now. Only what the database knows is looked at, so this
    /// returns soon; new files are left for [`Originals::look_at_new`]. When noting fails, an
    /// original is not found by the path any more, but it is also not removed. Returns what
    /// [`Originals::purge`] needs if the files were deleted for good.
    pub fn follow(&self, changed: &ItemsChanged) -> Vec<i64> {
        if !self.exist() {
            return vec![];
        }
        let any = self.with(|database| {
            database.query_row("SELECT EXISTS (SELECT 1 FROM files)", [], |row| row.get(0))
        });
        if any != Ok(true) {
            return vec![];
        }
        let ended = self.change(|database| apply(database, changed));
        ended.unwrap_or_default()
    }

    /// Finds the copies of edited files among what `ops` has created: they need the original
    /// too. Goes through whole folders.
    pub fn look_at_new(&self, cancel: &CancelToken) {
        if !self.exist() || self.looking.waiting.swap(true, Ordering::SeqCst) {
            return;
        }
        let _now = self.looking.now.lock().unwrap_or_else(|e| e.into_inner());
        self.looking.waiting.store(false, Ordering::SeqCst);
        let created = self.with(|database| {
            let mut find = database.prepare("SELECT path FROM created")?;
            let paths = find.query_map([], |row| row.get(0))?;
            paths.collect::<rusqlite::Result<Vec<String>>>()
        });
        for path in created.unwrap_or_default() {
            if self.look_through(&path_from_text(&path), cancel) {
                let _ = self.change_quietly(|database| {
                    database.execute("DELETE FROM created WHERE path = ?1", [&path])
                });
            }
        }
    }

    /// Whether everything below this path was looked at.
    fn look_through(&self, path: &Path, cancel: &CancelToken) -> bool {
        let lengths = self.with(|database| {
            let mut find = database.prepare("SELECT DISTINCT length FROM files")?;
            let lengths = find.query_map([], |row| row.get(0))?;
            lengths.collect::<rusqlite::Result<HashSet<i64>>>()
        });
        let Ok(lengths) = lengths else {
            return false;
        };
        let mut left = vec![path.to_owned()];
        while let Some(path) = left.pop() {
            if cancel.is_cancelled() {
                return false;
            }
            // Not behind links: what they lead to was there before.
            let found = match std::fs::symlink_metadata(&path) {
                Ok(found) => found,
                Err(_) if is_gone(&path) => continue,
                Err(_) => return false,
            };
            if found.is_dir() {
                let Ok(entries) = std::fs::read_dir(&path) else {
                    return false;
                };
                for entry in entries {
                    match entry {
                        Ok(entry) => left.push(entry.path()),
                        Err(_) => return false,
                    }
                }
            } else if found.is_file()
                && lengths.contains(&found.len().cast_signed())
                && !self.look_at_copy(&path, found.len(), cancel)
            {
                return false;
            }
        }
        true
    }

    fn look_at_copy(&self, path: &Path, length: u64, cancel: &CancelToken) -> bool {
        let contents = Target::for_preview(path).and_then(|mut file| file.contents(cancel));
        let hash = match &contents {
            Ok(contents) => Some(contents.hash),
            Err(error) if error.code == ErrorCode::Cancelled => return false,
            Err(_) if is_gone(path) => return true,
            // Such as one that is only in the cloud. The length is all that is known, and an
            // original too many does no harm.
            Err(_) => None,
        };
        let noted = self.change_quietly(|database| {
            let mut find = database.prepare(
                "SELECT max(id) FROM files WHERE length = ?1 AND (?2 IS NULL OR hash = ?2)
                 GROUP BY original, hash",
            )?;
            let same = find.query_map(params![length.cast_signed(), hash], |row| row.get(0))?;
            for file in same.collect::<rusqlite::Result<Vec<i64>>>()? {
                put(database, file, &place_of(path))?;
            }
            Ok(())
        });
        noted.is_ok()
    }

    /// Whether new files are waiting for [`Originals::look_at_new`].
    pub(super) fn has_new(database: &Connection) -> rusqlite::Result<bool> {
        let found = database.query_row("SELECT 1 FROM created LIMIT 1", [], |_| Ok(()));
        Ok(found.optional()?.is_some())
    }
}

/// Whether there is certainly nothing at this path. A drive that is not connected tells
/// nothing about its files.
pub(super) fn is_gone(path: &Path) -> bool {
    let found = std::fs::symlink_metadata(path);
    let missing = found.is_err_and(|error| {
        matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
        )
    });
    missing && path.ancestors().last().is_some_and(Path::is_dir)
}
