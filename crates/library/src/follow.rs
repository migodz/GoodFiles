//! How everything that is stored for a path follows the file. Knows only the database; `look`
//! looks at the files.
//!
//! A row whose file was deleted waits for it. It comes back when GoodFiles says so, or when the
//! very same file is at its old path again, and for no other reason.

use crate::DAY_MS;
use crate::changes::Changes;
use crate::identity::Identity;
use crate::paths;
use crate::store::Done;
use gf_contracts::ops::{ItemsChanged, PathChange, RestoredItem};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Tables with one row for a path.
pub const TABLES: [&str; 4] = ["items", "favorites", "hidden", "recent"];

/// What was removed or missing for this long does not come back.
const KEEP_DAYS: u32 = 90;

/// A deletion is reported a little later than the time that the recycle bin has for it.
const REPORTED_MS: u64 = 10_000;

/// Rows of files that are there or missing, rows of those that were removed, and rows of files
/// that are not at their path for either reason.
const LIVE: &str = "removed_ms IS NULL";
const REMOVED: &str = "removed_ms IS NOT NULL";
const AWAY: &str = "(removed_ms IS NOT NULL OR missing_ms IS NOT NULL)";

/// Selects a path (`?1`) and everything below it (`?2` to `?3`). In two parts, because SQLite
/// would read the whole table for both at once.
fn within(columns: &str, table: &str, rows: &str) -> String {
    format!(
        "SELECT {columns} FROM {table} WHERE key = ?1 AND {rows}
         UNION ALL SELECT {columns} FROM {table} WHERE key > ?2 AND key < ?3 AND {rows}"
    )
}

fn at(columns: &str, table: &str) -> String {
    format!("SELECT {columns} FROM {table} WHERE key = ?1 AND {LIVE}")
}

/// A row and what is known about its file.
#[derive(Debug, Clone)]
pub struct Look {
    pub id: i64,
    pub path: String,
    pub key: String,
    pub identity: Identity,
    pub removed_ms: Option<i64>,
    pub missing_ms: Option<i64>,
    pub unseen: bool,
    /// When the user last changed what is stored.
    changed_ms: Option<i64>,
    /// When the file was recognised at this path.
    pub seen_ms: Option<i64>,
    /// Path from which an application seems to have put the file aside.
    pub origin: Option<String>,
}

fn look_columns(table: &str) -> String {
    let changed = if table == "recent" {
        "opened_ms"
    } else {
        "changed_ms"
    };
    format!(
        "id, path, key, volume, file, created_ns, removed_ms, missing_ms, unseen, {changed},
         seen_ms, origin, folder"
    )
}

fn look(row: &Row<'_>) -> rusqlite::Result<Look> {
    let volume: Option<i64> = row.get(3)?;
    let file: Option<Vec<u8>> = row.get(4)?;
    Ok(Look {
        id: row.get(0)?,
        path: row.get(1)?,
        key: row.get(2)?,
        identity: Identity {
            file: volume.zip(file),
            created_ns: row.get(5)?,
            folder: row.get(12)?,
        },
        removed_ms: row.get(6)?,
        missing_ms: row.get(7)?,
        unseen: row.get(8)?,
        changed_ms: row.get(9)?,
        seen_ms: row.get(10)?,
        origin: row.get(11)?,
    })
}

/// Rows of a path and of everything below it.
fn find(data: &Connection, table: &str, key: &str, rows: &str) -> Done<Vec<Look>> {
    let (from, to) = paths::below(key);
    let mut find = data.prepare_cached(&within(&look_columns(table), table, rows))?;
    let found = find.query_map([key, &from, &to], look)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

pub fn rows_within(data: &Connection, table: &str, key: &str) -> Done<Vec<Look>> {
    find(data, table, key, LIVE)
}

/// Rows of these paths and of everything below them, each once.
fn find_all<'a>(
    data: &Connection,
    table: &str,
    keys: impl IntoIterator<Item = &'a String>,
    rows: &str,
) -> Done<Vec<Look>> {
    let mut found = HashMap::new();
    for key in keys {
        let rows = find(data, table, key, rows)?;
        found.extend(rows.into_iter().map(|row| (row.id, row)));
    }
    Ok(found.into_values().collect())
}

/// The row of a path that is not removed.
fn row_at(data: &Connection, table: &str, key: &str) -> Done<Option<Look>> {
    let mut find = data.prepare_cached(&at(&look_columns(table), table))?;
    Ok(find.query_row([key], look).optional()?)
}

/// New paths by the keys of the old ones.
type Paths<'a> = HashMap<String, &'a str>;

fn paths_of(changes: &[PathChange]) -> Paths<'_> {
    changes
        .iter()
        .map(|change| (paths::key(&change.from), change.to.as_str()))
        .filter(|(from, to)| !from.is_empty() && !paths::key(to).is_empty())
        .collect()
}

/// Whether what has moved from one key to the other is a folder, as far as is known.
fn is_folder(data: &Connection, from: &str, to: &str) -> Done<bool> {
    let mut has_contents = false;
    for key in [from, to] {
        for table in TABLES {
            for row in rows_within(data, table, key)? {
                if row.key != key {
                    has_contents = true;
                } else if let Some(folder) = row.identity.folder {
                    return Ok(folder);
                }
            }
        }
    }
    Ok(has_contents)
}

/// Rows of files that were in a folder already when the rest of it has arrived there, by their
/// keys: the operation has made that folder and moved single items before. Were it another one
/// that was replaced, it would be among those that were `removed`. Rows with the numbers `ids`
/// have moved themselves.
fn arrived_before(
    data: &Connection,
    table: &str,
    moves: &Paths,
    removed: &HashSet<String>,
    ids: &HashSet<i64>,
) -> Done<HashMap<String, Look>> {
    let mut found = HashMap::new();
    for (from, to) in moves {
        let to = paths::key(to);
        for row in rows_within(data, table, &to)? {
            if !ids.contains(&row.id)
                && !is_in(&row.key, removed)
                && (row.key != to || is_folder(data, from, &to)?)
            {
                found.insert(row.key.clone(), row);
            }
        }
    }
    Ok(found)
}

/// Everything that comes back, for each of the `TABLES`.
fn returning(data: &Connection, restored: &[RestoredItem]) -> Done<[Vec<Move>; TABLES.len()]> {
    let mut back = [const { vec![] }; TABLES.len()];
    let mut items: HashMap<String, Vec<&RestoredItem>> = HashMap::new();
    for item in restored {
        let from = paths::key(&item.from);
        if !from.is_empty() && !paths::key(&item.to).is_empty() {
            items.entry(from).or_default().push(item);
        }
    }
    let mut rows: HashMap<String, Vec<(usize, Look)>> = HashMap::new();
    for (i, table) in TABLES.into_iter().enumerate() {
        for row in find_all(data, table, items.keys(), REMOVED)? {
            if let Some((from, ())) = nearest(&row.key, |key| items.contains_key(key).then_some(()))
            {
                rows.entry(from.to_owned()).or_default().push((i, row));
            }
        }
    }
    for (from, mut rows) in rows {
        let items = items.remove(&from).unwrap_or_default();
        // What was deleted together has the same time in all tables, unlike what was deleted in
        // a folder before it.
        let known = rows.iter().filter_map(|(_, row)| row.removed_ms).collect();
        let mut times = times_of(&items, known);
        // The others get the last ones of those that are left.
        times.sort_unstable_by_key(|(_, time)| time.is_none());
        for (item, time) in times {
            let is_wanted = |row: &Look| time.is_none() || row.removed_ms == time;
            let (mut own, left): (Vec<_>, Vec<_>) =
                rows.into_iter().partition(|(_, row)| is_wanted(row));
            rows = left;
            own.sort_unstable_by_key(|(_, row)| (row.removed_ms, row.id));
            let mut seen = HashSet::new();
            for (i, row) in own.into_iter().rev() {
                if seen.insert((i, row.key.clone())) {
                    back[i].push(Move::to(row, &from, &item.to));
                } else {
                    rows.push((i, row));
                }
            }
        }
    }
    Ok(back)
}

/// When items that were deleted at the same path were reported as deleted, out of the times that
/// are `known`. The nearest ones belong together. Leaves out items of which nothing is known;
/// `None` stands for one that has no time.
fn times_of<'a>(
    items: &[&'a RestoredItem],
    mut known: BTreeSet<i64>,
) -> Vec<(&'a RestoredItem, Option<i64>)> {
    let mut pairs = vec![];
    for (i, item) in items.iter().enumerate() {
        let deleted = item.deleted_ms.into_iter();
        pairs.extend(deleted.flat_map(|deleted| {
            let near = known.iter().map(move |&at| (at.abs_diff(deleted), i, at));
            near.filter(|(apart, ..)| *apart <= REPORTED_MS)
        }));
    }
    pairs.sort_unstable();
    let mut times = HashMap::new();
    for (_, i, at) in pairs {
        if !times.contains_key(&i) && known.remove(&at) {
            times.insert(i, at);
        }
    }
    let items = items.iter().enumerate();
    items
        .map(|(i, item)| (*item, times.get(&i).copied()))
        .filter(|(item, time)| time.is_some() || item.deleted_ms.is_none())
        .collect()
}

/// Stores what happened to files in GoodFiles, reported at `at_ms`.
pub fn store(
    data: &Connection,
    event: &ItemsChanged,
    at_ms: i64,
    changes: &mut Changes,
) -> Done<()> {
    let moves = paths_of(&event.moved);
    let created: Vec<String> = event.created.iter().map(|path| paths::key(path)).collect();
    let removed: HashSet<String> = event.removed.iter().map(|path| paths::key(path)).collect();
    // What was deleted where something has arrived was deleted before that. Everything else was
    // deleted afterwards, such as a folder whose contents have moved.
    let targets = moves.values().map(|to| paths::key(to));
    let new: HashSet<String> = targets.chain(created.iter().cloned()).collect();
    let restored = event.restored.iter().map(|item| paths::key(&item.to));
    let back: HashSet<String> = restored.filter(|to| !to.is_empty()).collect();
    let arrived: HashSet<String> = new.union(&back).cloned().collect();
    let mut above = HashSet::new();
    for target in &arrived {
        let mut folder = target.as_str();
        while !folder.is_empty() && above.insert(folder) {
            folder = paths::parent(folder);
        }
    }
    let (replaced, deleted): (Vec<&String>, Vec<&String>) = removed
        .iter()
        .partition(|key| above.contains(key.as_str()) || is_in(key, &arrived));
    // What the user wrote about a target while files were on their way there is for the one that
    // has arrived.
    let is_meant_for_new =
        |row: &Look| row.changed_ms > Some(event.started_ms) && !is_in(&row.key, &removed);

    let returning = returning(data, &event.restored)?;
    for (table, mut returning) in TABLES.into_iter().zip(returning) {
        let mut moving = find_all(data, table, moves.keys(), LIVE)?;
        // What was deleted in a folder that has moved did not move along.
        moving.retain(|row| belongs(&row.key, |key| moves.contains_key(key), &removed));
        let ids: HashSet<i64> = moving.iter().map(|row| row.id).collect();
        let before = arrived_before(data, table, &moves, &removed, &ids)?;
        let is_same = |own: &Look, there: &Look| {
            own.identity.has_number_of(&there.identity)
                || (!ids.contains(&there.id) && is_meant_for_new(there))
                || before.contains_key(&there.key)
        };
        let moving = moving.into_iter().filter_map(|row| Move::new(row, &moves));
        let moving = moving.filter(|m| m.path != m.row.path).collect();
        relocate(data, table, moving, is_same, at_ms, changes)?;
        // Nothing else that was there before is there any more. A favorite or recent item that
        // leads to the new file does no harm.
        let below = new.iter().filter(|_| table == "items");
        for key in below.chain(replaced.iter().copied()) {
            for row in rows_within(data, table, key)? {
                let leads_there = table != "items" && arrived.contains(&row.key);
                let stays = leads_there || before.contains_key(&row.key);
                if !stays && !ids.contains(&row.id) && !is_meant_for_new(&row) {
                    replace(data, table, &row, at_ms, changes)?;
                }
            }
        }
        // Other files have arrived in a folder that is back.
        returning.retain(|m| belongs(&m.key, |key| back.contains(key), &new));
        relocate(data, table, returning, |_, _| true, at_ms, changes)?;
    }
    remove(data, &deleted, at_ms, changes)?;
    for table in TABLES {
        // Mostly there are none, and an operation can create very many files.
        if (created.is_empty() && back.is_empty())
            || !data.prepare_cached(&any_away(table))?.exists([])?
        {
            continue;
        }
        for key in created.iter().chain(&back) {
            for row in find(data, table, key, AWAY)? {
                look_soon(data, table, &row)?;
            }
        }
    }
    Ok(())
}

/// Something is where a file was missing or has been deleted. It can be that file.
fn look_soon(data: &Connection, table: &str, row: &Look) -> Done<()> {
    data.prepare_cached(&format!("UPDATE {table} SET unseen = 1 WHERE id = ?1"))?
        .execute([row.id])?;
    Ok(())
}

fn is_in(key: &str, folders: &HashSet<String>) -> bool {
    nearest(key, |key| folders.contains(key).then_some(())).is_some()
}

/// What `ask` answers for the item or else for the nearest folder that it is in.
fn nearest<'a, T>(key: &'a str, ask: impl Fn(&'a str) -> Option<T>) -> Option<(&'a str, T)> {
    let mut folder = key;
    while !folder.is_empty() {
        if let Some(answer) = ask(folder) {
            return Some((folder, answer));
        }
        folder = paths::parent(folder);
    }
    None
}

/// Whether the item, or else the nearest folder around it that either of them knows, is `one`
/// and not one of the `others`: what is said about the item itself counts more.
fn belongs(key: &str, one: impl Fn(&str) -> bool, others: &HashSet<String>) -> bool {
    let which = |key: &str| (one(key) || others.contains(key)).then(|| one(key));
    nearest(key, which).is_some_and(|(_, is_one)| is_one)
}

/// A row that gets another path or comes back.
struct Move {
    row: Look,
    path: String,
    key: String,
    /// The item itself has moved, not a folder around it.
    itself: bool,
    /// See `Look::origin`.
    origin: Option<String>,
}

impl Move {
    /// Where the row is after the nearest folder around it has moved.
    fn new(row: Look, moves: &Paths) -> Option<Self> {
        let (from, to) = nearest(&row.key, |key| moves.get(key).copied())?;
        let from = from.to_owned();
        Some(Self::to(row, &from, to))
    }

    /// `from` is the key of the item or of a folder around it, which is at `to` now.
    fn to(row: Look, from: &str, to: &str) -> Self {
        let path = paths::moved(&row.path, from, to);
        Self {
            key: paths::key(&path),
            path,
            itself: from == row.key,
            origin: None,
            row,
        }
    }
}

/// Gives rows their new paths, all at once, so that names can be exchanged. `is_same` tells
/// whether a row that is there already was made for the same file; otherwise that file was
/// replaced.
fn relocate(
    data: &Connection,
    table: &str,
    mut moves: Vec<Move>,
    is_same: impl Fn(&Look, &Look) -> bool,
    now_ms: i64,
    changes: &mut Changes,
) -> Done<()> {
    // Neighbours in the index follow each other, which matters for large folders.
    moves.sort_unstable_by(|a, b| a.key.cmp(&b.key));
    let wanted: HashSet<&str> = moves.iter().map(|m| m.key.as_str()).collect();
    for Move { row, key, .. } in &moves {
        // Out of the way first: another row gets this key. No path contains `?`.
        if row.removed_ms.is_none() && *key != row.key && wanted.contains(row.key.as_str()) {
            data.prepare_cached(&format!("UPDATE {table} SET key = '?' || id WHERE id = ?1"))?
                .execute([row.id])?;
        }
    }
    let parent = if table == "items" { "parent = ?6," } else { "" };
    for m in moves {
        // A file on another volume has another number.
        let mut is_known = paths::root(&m.key) == paths::root(&m.row.key);
        let there = row_at(data, table, &m.key)?;
        if let Some(there) = there.filter(|there| there.id != m.row.id) {
            if is_same(&m.row, &there) {
                // Of two numbers, only a look at the file tells which is the right one.
                let (own, other) = (&m.row.identity, &there.identity);
                is_known &= other.file.is_none() || own.has_number_of(other);
                unite(data, table, &m.row, &there)?;
            } else {
                replace(data, table, &there, now_ms, changes)?;
            }
        }
        let identity = if is_known {
            "unseen = max(unseen, removed_ms IS NOT NULL OR missing_ms IS NOT NULL)"
        } else {
            "unseen = 1, volume = NULL, file = NULL, created_ns = NULL"
        };
        // What was missing in a folder is still missing when the folder has moved.
        let missing = if m.itself { "NULL" } else { "missing_ms" };
        let set = format!(
            "UPDATE {table} SET key = ?2, path = ?3, origin = ?4, seen_ms = ?5, {parent}
                 removed_ms = NULL, missing_ms = {missing}, {identity}
             WHERE id = ?1"
        );
        let mut values = params![m.row.id, m.key, m.path, m.origin, now_ms].to_vec();
        let folder = paths::parent(&m.key);
        if table == "items" {
            values.push(&folder);
        }
        data.prepare_cached(&set)?.execute(&*values)?;
        changes.follow(table, m.row.path, Some(m.path));
    }
    Ok(())
}

/// Moves what is stored in `other` to `own`; both are for the same file. Of two notes, the one
/// that was written last stays.
fn unite(data: &Connection, table: &str, own: &Look, other: &Look) -> Done<()> {
    let ids = params![own.id, other.id];
    match table {
        "items" => {
            data.prepare_cached(
                "INSERT OR IGNORE INTO item_tags (item, tag)
                 SELECT ?1, tag FROM item_tags WHERE item = ?2",
            )?
            .execute(ids)?;
            let (first, second) = if other.changed_ms >= own.changed_ms {
                ("other", "items")
            } else {
                ("items", "other")
            };
            data.prepare_cached(&format!(
                "UPDATE items SET note = coalesce({first}.note, {second}.note),
                     view = coalesce({first}.view, {second}.view),
                     changed_ms = coalesce({first}.changed_ms, {second}.changed_ms)
                 FROM (SELECT note, view, changed_ms FROM items WHERE id = ?2) AS other
                 WHERE items.id = ?1"
            ))?
            .execute(ids)?;
        }
        "recent" => {
            data.prepare_cached(
                "UPDATE recent SET opened_ms = max(recent.opened_ms, other.opened_ms),
                     score = recent.score + other.score,
                     target_ms = coalesce(max(recent.target_ms, other.target_ms),
                         recent.target_ms, other.target_ms)
                 FROM (SELECT opened_ms, score, target_ms FROM recent WHERE id = ?2) AS other
                 WHERE recent.id = ?1",
            )?
            .execute(ids)?;
        }
        _ => {
            data.prepare_cached(&format!(
                "UPDATE {table} SET position = min(position,
                     (SELECT position FROM {table} WHERE id = ?2)) WHERE id = ?1"
            ))?
            .execute(ids)?;
        }
    }
    data.prepare_cached(&format!(
        "UPDATE {table} SET folder = coalesce(folder,
             (SELECT folder FROM {table} WHERE id = ?2)) WHERE id = ?1"
    ))?
    .execute(ids)?;
    data.prepare_cached(&format!("DELETE FROM {table} WHERE id = ?1"))?
        .execute([other.id])?;
    Ok(())
}

/// Another file took the place. The background makes sure of that: the user can have written
/// something for a file that had arrived already.
fn replace(
    data: &Connection,
    table: &str,
    row: &Look,
    at_ms: i64,
    changes: &mut Changes,
) -> Done<()> {
    data.prepare_cached(&format!(
        "UPDATE {table} SET removed_ms = ?2, unseen = 1 WHERE id = ?1"
    ))?
    .execute([row.id, at_ms])?;
    changes.follow(table, row.path.clone(), None);
    Ok(())
}

/// Files were deleted. What is stored for them stays until it is certain that they do not come
/// back.
fn remove(data: &Connection, keys: &[&String], at_ms: i64, changes: &mut Changes) -> Done<()> {
    for table in TABLES {
        for key in keys {
            for row in rows_within(data, table, key)? {
                data.prepare_cached(&format!(
                    "UPDATE {table} SET removed_ms = ?2, unseen = 0 WHERE id = ?1"
                ))?
                .execute([row.id, at_ms])?;
                changes.follow(table, row.path, None);
            }
        }
    }
    Ok(())
}

fn any_away(table: &str) -> String {
    format!("SELECT 1 FROM {table} INDEXED BY {table}_away WHERE {AWAY}")
}

/// Forgets files that were deleted a long time ago, but none while the operation can still be
/// undone. `None` keeps operations for ever.
pub fn forget(data: &Connection, now_ms: i64, history_days: Option<u32>) -> Done<()> {
    let Some(days) = history_days else {
        return Ok(());
    };
    let before = now_ms - i64::from(days.max(KEEP_DAYS)) * DAY_MS;
    for table in TABLES {
        data.execute(
            &format!("DELETE FROM {table} WHERE removed_ms < ?1"),
            [before],
        )?;
    }
    Ok(())
}

fn next_rows(table: &str, all: bool) -> String {
    let columns = look_columns(table);
    let rows = if all {
        format!("{table} WHERE id > ?1")
    } else {
        // SQLite would read the whole table in the order of the numbers.
        format!("{table} INDEXED BY {table}_unseen WHERE unseen > 0 AND id > ?1")
    };
    format!("SELECT {columns} FROM {rows} ORDER BY id LIMIT ?2")
}

/// The next rows after `after`, at most `limit`: `all`, or only those that nobody has looked at
/// yet.
pub fn to_look_at(
    data: &Connection,
    table: &str,
    all: bool,
    after: i64,
    limit: u32,
) -> Done<Vec<Look>> {
    let mut find = data.prepare_cached(&next_rows(table, all))?;
    let rows = find.query_map(params![after, limit], look)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What the look at a file has shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// Nothing that would change something.
    Nothing,
    There(Identity),
    Missing,
    /// The file is elsewhere.
    Moved(String),
    /// Another file is there, which goes on with what is stored. The one that it was stored for
    /// may still be there as `backup`.
    Other {
        now: Identity,
        backup: Option<String>,
    },
    /// Another file is there, which has nothing to do with the one that was deleted.
    Replaced,
    /// The file was removed and is there again.
    Back(Identity),
}

/// A row that is changed only if it still is as it was when the file was looked at.
const AS_SEEN: &str = "id = ?1 AND key = ?2 AND removed_ms IS ?3 AND volume IS ?4 AND file IS ?5";

fn update(
    data: &Connection,
    table: &str,
    row: &Look,
    set: &str,
    more: &[&dyn rusqlite::ToSql],
) -> Done<bool> {
    let (volume, file) = row.identity.file.clone().unzip();
    let mut values = params![row.id, row.key, row.removed_ms, volume, file].to_vec();
    values.extend(more);
    let change = format!("UPDATE {table} SET {set} WHERE {AS_SEEN}");
    Ok(data.prepare_cached(&change)?.execute(&*values)? > 0)
}

fn identify(data: &Connection, table: &str, row: &Look, now: &Identity, now_ms: i64) -> Done<bool> {
    let (volume, file) = now.file.clone().unzip();
    update(
        data,
        table,
        row,
        "volume = ?6, file = ?7, created_ns = ?8, seen_ms = ?9, origin = NULL, unseen = 0,
         missing_ms = NULL, removed_ms = NULL, folder = coalesce(?10, folder)",
        params![volume, file, now.created_ns, now_ms, now.folder],
    )
}

/// Whether a file that was recognised is shown in another way now.
fn differs(row: &Look, now: &Identity) -> bool {
    row.missing_ms.is_some() || row.identity.folder != now.folder
}

/// Stores what was seen, unless the row has changed since it was read. Files that moved wait
/// for `settle`.
pub fn saw(
    data: &Connection,
    table: &str,
    row: &Look,
    seen: &Seen,
    now_ms: i64,
    changes: &mut Changes,
) -> Done<()> {
    let set_now = |set| update(data, table, row, set, params![now_ms]);
    let changed = match seen {
        Seen::There(now) => identify(data, table, row, now, now_ms)? && differs(row, now),
        Seen::Missing => {
            let long_ago = now_ms - i64::from(KEEP_DAYS) * DAY_MS;
            // Without a number, nobody knows on which drive it was.
            let known = row.identity.file.is_some();
            if known && row.missing_ms.is_some_and(|ms| ms < long_ago) {
                forget_missing(data, table, row)?
            } else if row.missing_ms.is_none() {
                set_now("missing_ms = ?6, unseen = 0")?
            } else {
                look_no_more(data, table, row)?;
                false
            }
        }
        Seen::Replaced => set_now("removed_ms = ?6, unseen = 0")?,
        Seen::Back(now) => come_back(data, table, row, now, now_ms)?,
        Seen::Nothing => {
            look_no_more(data, table, row)?;
            false
        }
        Seen::Moved(_) | Seen::Other { .. } => false,
    };
    if changed {
        changes.follow(table, row.path.clone(), None);
    }
    Ok(())
}

fn look_no_more(data: &Connection, table: &str, row: &Look) -> Done<()> {
    if row.unseen {
        update(data, table, row, "unseen = 0", &[])?;
    }
    Ok(())
}

fn forget_missing(data: &Connection, table: &str, row: &Look) -> Done<bool> {
    let (volume, file) = row.identity.file.clone().unzip();
    let gone = data
        .prepare_cached(&format!("DELETE FROM {table} WHERE {AS_SEEN}"))?
        .execute(params![row.id, row.key, row.removed_ms, volume, file])?;
    Ok(gone > 0)
}

fn come_back(
    data: &Connection,
    table: &str,
    row: &Look,
    now: &Identity,
    now_ms: i64,
) -> Done<bool> {
    if let Some(there) = row_at(data, table, &row.key)? {
        // What the user has written since is for the file that is back, unless it was for
        // another one that was there meanwhile.
        let same = there.identity.file.is_none() || there.identity.has_number_of(now);
        if !same {
            look_no_more(data, table, row)?;
            return Ok(false);
        }
        if !update(data, table, row, "unseen = 0", &[])? {
            return Ok(false);
        }
        unite(data, table, row, &there)?;
    }
    identify(data, table, row, now, now_ms)
}

/// Whether two rows that lead to the same path after something has moved in another application
/// are for the same file. `own` is the one that has moved.
fn is_same(own: &Look, there: &Look) -> bool {
    let origin = own.origin.as_deref().map(paths::key);
    if origin.as_ref() == Some(&there.key) {
        return true;
    }
    if there.identity.file.is_some() {
        return own.identity.has_number_of(&there.identity);
    }
    // Nobody has looked at that one yet: it was written before or after the file has moved.
    there.changed_ms > own.seen_ms
}

/// Stores at once what several files say about each other: who has moved, who has another file
/// in its place, and which rows are `inside` folders that have moved.
///
/// The rows still have the numbers from before, and that decides whether a file that is in the
/// way was replaced. Only then do the others get the number of the file that is there now.
pub fn settle(
    data: &Connection,
    table: &str,
    rows: &[(&Look, &Seen)],
    inside: &[Look],
    now_ms: i64,
    changes: &mut Changes,
) -> Done<()> {
    let mut targets = Paths::new();
    let mut moves = vec![];
    for &(row, seen) in rows {
        if let Seen::Moved(to) = seen
            && update(data, table, row, "unseen = 0", &[])?
        {
            targets.insert(row.key.clone(), to);
            let own = Paths::from([(row.key.clone(), to.as_str())]);
            moves.extend(Move::new(row.clone(), &own).map(|m| {
                // An application writes the file anew, and may delete this one then.
                let aside = row.origin.is_none() && paths::is_put_aside(&row.key, &m.key);
                let origin = aside.then(|| row.path.clone());
                Move { origin, ..m }
            }));
        }
    }
    let ids: HashSet<i64> = moves.iter().map(|m| m.row.id).collect();
    for row in inside {
        let Some(m) = Move::new(row.clone(), &targets) else {
            continue;
        };
        if !update(data, table, row, "unseen = unseen", &[])? {
            continue;
        }
        // Its file is gone. One that is there under the new path goes first.
        let there = row_at(data, table, &m.key)?.filter(|there| !ids.contains(&there.id));
        if there.is_some_and(|there| !is_same(row, &there)) {
            replace(data, table, row, now_ms, changes)?;
        } else {
            moves.push(m);
        }
    }
    relocate(data, table, moves, is_same, now_ms, changes)?;
    for &(row, seen) in rows {
        if let Seen::Other { now, .. } = seen
            && identify(data, table, row, now, now_ms)?
            && differs(row, now)
        {
            changes.follow(table, row.path.clone(), None);
        }
    }
    Ok(())
}

/// Everything that is asked for each file of an operation.
#[cfg(test)]
pub fn questions(table: &str) -> Vec<String> {
    vec![
        within("id", table, LIVE),
        within("id", table, REMOVED),
        within("id", table, AWAY),
        at("id", table),
        next_rows(table, false),
    ]
}
