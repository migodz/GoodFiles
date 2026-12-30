//! Removes originals that nothing can be restored with any more.
//!
//! An original stays as long as a file may belong to it: one that was made of it, that
//! somebody has changed since, or whose place is not known. It also stays while its file is in
//! the recycle bin, or while an edit can be undone or done again, which ends with the
//! application. Whatever cannot be found out keeps it.

use super::following::is_gone;
use super::{Originals, names_in, now_ms};
use rusqlite::{Connection, params};
use std::collections::HashSet;
use std::path::{Component, Path};

/// A file that was deleted a moment ago may not be in the list of the recycle bin yet.
const JUST_NOW: i64 = 24 * 60 * 60 * 1000;

/// A line about a deleted file.
struct Deleted {
    id: i64,
    place: String,
    length: u64,
}

impl Originals {
    /// `recycled` returns the places of everything in the recycle bin, see `place_of`, and
    /// `None` when it does not know them. Takes a while, so it is for when nothing else is to
    /// be done.
    pub fn clean(&self, recycled: impl FnOnce() -> Option<HashSet<String>>) {
        // Another run may need what this one does not know about.
        if !self.exist() || self.with(|_| Ok(())).is_err() || self.lock().session.is_none() {
            return;
        }
        let deleted = self.with(|database| {
            let mut find = database.prepare(
                "SELECT id, place, length FROM files
                 WHERE state = 2 AND place IS NOT NULL AND ended <= ?1",
            )?;
            let lines = find.query_map([now_ms() - JUST_NOW], |row| {
                Ok(Deleted {
                    id: row.get(0)?,
                    place: row.get(1)?,
                    length: row.get::<_, i64>(2)?.cast_unsigned(),
                })
            })?;
            lines.collect::<rusqlite::Result<Vec<_>>>()
        });
        let mut gone = deleted.unwrap_or_default();
        gone.retain(|one| !is_back(Path::new(&one.place), one.length));
        if !gone.is_empty() {
            match recycled() {
                Some(bin) => gone.retain(|one| {
                    let mut at = Path::new(&one.place).ancestors();
                    !at.any(|at| at.to_str().is_some_and(|at| bin.contains(at)))
                }),
                None => gone.clear(),
            }
        }
        let gone: HashSet<i64> = gone.iter().map(|one| one.id).collect();
        let _ = self.change(|database| {
            // One of them may be the copy of an edited file.
            if Self::has_new(database)? {
                return Ok(());
            }
            // Nothing is looked up meanwhile, because the database is locked.
            forget_unneeded(database, self.used().clone(), &gone)
        });
        self.remove_unused();
    }

    fn remove_unused(&self) {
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
            }
        }
    }

    /// Bytes that the originals and everything else about edited pictures take up.
    #[cfg_attr(not(test), expect(dead_code, reason = "the settings will show it"))]
    pub fn size(&self) -> u64 {
        let files = names_in(&self.folder).into_iter();
        let files = files.chain(names_in(&self.undo_folder()));
        let length = |file| {
            std::fs::symlink_metadata(file)
                .ok()
                .filter(|one| one.is_file())
        };
        files.filter_map(length).map(|file| file.len()).sum()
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
