//! Removes originals that nothing can be restored with any more.
//!
//! An original stays as long as a file may belong to it: one that was made of it, that
//! somebody has changed since, or whose place is not known. It also stays while its file is in
//! the recycle bin, or while an edit can be undone or done again, which ends with the
//! application. Whatever cannot be found out keeps it.
//!
//! Two things the user decides: a picture that is deleted here for good takes its original with
//! it, unless another file needs that, and [`Originals::clear`] removes everything.

use super::following::is_gone;
use super::{BACKUP, DATABASE, Originals, SESSION, names_in, now_ms, place_of};
use gf_contracts::{ErrorCode, ErrorInfo, path_from_text};
use rusqlite::{Connection, params};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// A file that was deleted a moment ago may not be in the list of the recycle bin yet.
const JUST_NOW: i64 = 24 * 60 * 60 * 1000;

/// A line about a deleted file.
struct Deleted {
    id: i64,
    place: String,
    length: u64,
}

/// How many originals there are, and how much space they take.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub count: u64,
    pub bytes: u64,
}

impl Originals {
    /// `recycled` returns the places of everything in the recycle bin, see `place_of`, and
    /// `None` when it does not know them. Takes a while, so it is for when nothing else is to
    /// be done.
    pub fn clean(&self, recycled: impl FnOnce() -> Option<HashSet<String>>) {
        if !self.is_alone() {
            return;
        }
        let mut gone = self.deleted(2, now_ms() - JUST_NOW);
        if !gone.is_empty() {
            match recycled() {
                Some(bin) => gone.retain(|one| {
                    let mut at = Path::new(&one.place).ancestors();
                    !at.any(|at| at.to_str().is_some_and(|at| bin.contains(at)))
                }),
                None => gone.clear(),
            }
        }
        gone.extend(self.deleted(3, i64::MAX));
        self.remove_without(&gone);
    }

    /// Whether no other run of the application may need what this one does not know about.
    fn is_alone(&self) -> bool {
        self.exist() && self.with(|_| Ok(())).is_ok() && self.lock().session.is_some()
    }

    /// Files that were deleted until this time and are not there again.
    fn deleted(&self, state: i32, until: i64) -> Vec<Deleted> {
        let deleted = self.with(|database| {
            let mut find = database.prepare(
                "SELECT id, place, length FROM files
                 WHERE state = ?1 AND place IS NOT NULL AND ended <= ?2",
            )?;
            let lines = find.query_map(params![state, until], |row| {
                Ok(Deleted {
                    id: row.get(0)?,
                    place: row.get(1)?,
                    length: row.get::<_, i64>(2)?.cast_unsigned(),
                })
            })?;
            lines.collect::<rusqlite::Result<Vec<_>>>()
        });
        let mut deleted = deleted.unwrap_or_default();
        deleted.retain(|one| !is_back(Path::new(&one.place), one.length));
        deleted
    }

    /// Removes every original that no file needs but these.
    fn remove_without(&self, gone: &[Deleted]) {
        let gone: HashSet<i64> = gone.iter().map(|one| one.id).collect();
        let _ = self.change(|database| {
            // One of them may be the copy of an edited file.
            if Self::has_new(database)? {
                return Ok(());
            }
            // Nothing is looked up meanwhile, because the database is locked.
            let used = self.used().keys().copied().collect();
            forget_unneeded(database, used, &gone)
        });
        self.remove_unused();
    }

    /// The files and folders at these paths were deleted for good, and `ended` are the lines
    /// about them, see [`Originals::follow`]. What was done to them cannot be undone any more.
    pub fn purge(&self, removed: &[String], ended: &[i64]) {
        let removed = removed.iter().map(|path| place_of(&path_from_text(path)));
        let removed: HashSet<_> = removed.collect();
        let is_purged = |place: &String| {
            let mut at = Path::new(place).ancestors();
            at.any(|at| at.to_str().is_some_and(|at| removed.contains(at)))
                && is_gone(Path::new(place))
        };
        let _ = self.change(|database| {
            let mut mark =
                database.prepare("UPDATE files SET state = 3 WHERE id = ?1 AND state = 2")?;
            for id in ended {
                mark.execute([id])?;
            }
            self.used().retain(|_, places| {
                places.retain(|place| !is_purged(place));
                !places.is_empty()
            });
            Ok(())
        });
        self.remove_purged();
    }

    /// Removes the originals of files that were deleted for good. Those that have to wait go
    /// with the next cleaning.
    pub fn remove_purged(&self) {
        if !self.is_alone() {
            return;
        }
        let gone = self.deleted(3, i64::MAX);
        if !gone.is_empty() {
            self.remove_without(&gone);
        }
    }

    pub fn usage(&self) -> Result<Usage, ErrorInfo> {
        if !self.exist() {
            return Ok(Usage::default());
        }
        self.with(|database| {
            let question = "SELECT count(*), coalesce(sum(length), 0) FROM originals";
            database.query_row(question, [], |row| {
                Ok(Usage {
                    count: row.get::<_, i64>(0)?.cast_unsigned(),
                    bytes: row.get::<_, i64>(1)?.cast_unsigned(),
                })
            })
        })
    }

    /// Removes all originals and everything that is known about them, and says how much that
    /// was. Nothing may be saved meanwhile, see `Tasks::clear`. Fails with `inUse` when another
    /// run of the application may be saving.
    pub fn clear(&self) -> Result<Usage, ErrorInfo> {
        if !self.exist() {
            return Ok(Usage::default());
        }
        let before = self.usage()?;
        if !self.is_alone() {
            return Err(ErrorCode::InUse.into());
        }
        self.change(|database| {
            // What a crash has left beside a file is still put in order.
            database.execute_batch(
                "UPDATE pending SET file = NULL;
                 DELETE FROM files;
                 DELETE FROM created;
                 INSERT OR IGNORE INTO unused SELECT name FROM originals;
                 UPDATE originals SET previous = NULL;
                 DELETE FROM originals;",
            )?;
            self.used().clear();
            Ok(())
        })?;
        let left = self.remove_unused();
        // Nothing stays in unused parts of the database, nor in the backup, which knew them all.
        let _ = self
            .with(|database| database.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);"));
        self.back_up();
        // What no database knows any more: from before a damaged one was replaced.
        let own = |path: &PathBuf| {
            let name = path.file_name().and_then(|name| name.to_str());
            let kept = |name: &str| name.starts_with(DATABASE) || [BACKUP, SESSION].contains(&name);
            !name.is_some_and(kept)
        };
        let rest = names_in(&self.folder).into_iter().filter(own);
        for file in rest.chain(names_in(&self.undo_folder())) {
            let _ = std::fs::remove_file(file);
        }
        Ok(Usage {
            bytes: before.bytes.saturating_sub(left),
            ..before
        })
    }

    /// Returns the length of those that cannot be removed now. They go with the next cleaning.
    fn remove_unused(&self) -> u64 {
        let mut left = 0;
        let unused = self.with(|database| {
            let mut find = database.prepare("SELECT name FROM unused")?;
            let names = find.query_map([], |row| row.get(0))?;
            names.collect::<rusqlite::Result<Vec<String>>>()
        });
        for name in unused.unwrap_or_default() {
            // Whatever the database says, nothing outside of the folder is removed.
            let mut parts = Path::new(&name).components();
            let plain = matches!(parts.next(), Some(Component::Normal(_)));
            let file = self.folder.join(&name);
            if plain && parts.next().is_none() {
                let _ = std::fs::remove_file(&file);
            }
            if !plain || is_gone(&file) {
                let _ = self.change_quietly(|database| {
                    database.execute("DELETE FROM unused WHERE name = ?1", [&name])
                });
            } else {
                left += std::fs::symlink_metadata(&file).map_or(0, |file| file.len());
            }
        }
        left
    }
}

/// Whether the file may be there again, without anybody having said so.
fn is_back(place: &Path, length: u64) -> bool {
    match std::fs::metadata(place) {
        Ok(found) => found.is_dir() || found.len() == length,
        Err(_) => !is_gone(place),
    }
}

fn forget_unneeded(
    database: &Connection,
    mut needed: HashSet<i64>,
    gone: &HashSet<i64>,
) -> rusqlite::Result<()> {
    let mut find = database.prepare(
        "SELECT id, original FROM files WHERE state != 1
         UNION ALL
         SELECT NULL, original FROM pending JOIN files ON files.id = pending.file",
    )?;
    let lines = find.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    for line in lines {
        let (file, original): (Option<i64>, i64) = line?;
        if file.is_none_or(|file| !gone.contains(&file)) {
            needed.insert(original);
        }
    }
    // An original was made after those before it, so it comes first.
    let mut find =
        database.prepare("SELECT id, name, previous, pinned FROM originals ORDER BY id DESC")?;
    let originals = find.query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?;
    let mut unneeded = vec![];
    for original in originals {
        let (id, name, previous, pinned): (i64, String, Option<i64>, bool) = original?;
        if pinned || needed.contains(&id) {
            needed.extend(previous);
        } else {
            unneeded.push((id, name));
        }
    }
    for (id, name) in unneeded {
        database.execute("DELETE FROM files WHERE original = ?1", [id])?;
        database.execute("DELETE FROM originals WHERE id = ?1", [id])?;
        // Listed until the file is gone, also after a crash.
        database.execute("INSERT OR IGNORE INTO unused VALUES (?1)", params![name])?;
    }
    Ok(())
}
