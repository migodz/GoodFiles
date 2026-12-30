//! Tags, notes, folder views and favorites.

use crate::changes::Changes;
use crate::paths;
use crate::store::Done;
use crate::{DAY_MS, now_ms};
use gf_contracts::ErrorCode;
use gf_contracts::library::{AssignTags, Favorite, ItemRecord, Tag};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashSet;

pub fn tags(data: &Connection) -> Done<Vec<Tag>> {
    let mut find =
        data.prepare_cached("SELECT id, name, color, sidebar FROM tags ORDER BY position")?;
    let rows = find.query_map([], |row| {
        let color: String = row.get(2)?;
        Ok((row.get(0)?, row.get(1)?, color, row.get(3)?))
    })?;
    rows.map(|row| {
        let (id, name, color, sidebar) = row?;
        let color = serde_json::from_value(color.into()).map_err(|_| ErrorCode::Corrupt)?;
        Ok(Tag {
            id,
            name,
            color,
            sidebar,
        })
    })
    .collect()
}

/// How long it is known that a tag was deleted. No window shows an older list of tags for so long.
const DELETED_MS: i64 = 365 * DAY_MS;

/// Adds and changes tags. Those that are not in the list stay, behind the others, and those that
/// were deleted are passed over.
pub fn set_tags(data: &Connection, new: &[Tag], changes: &mut Changes) -> Done<()> {
    let mut ids = HashSet::new();
    if !new
        .iter()
        .all(|tag| !tag.id.is_empty() && ids.insert(&tag.id))
    {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let before = tags(data)?;
    let mut new: Vec<&Tag> = new.iter().collect();
    let mut deleted = data.prepare_cached("SELECT 1 FROM deleted_tags WHERE id = ?1")?;
    for id in ids.clone() {
        // A repair can have brought a tag back from the backup.
        if before.iter().all(|tag| tag.id != *id) && deleted.exists([id])? {
            new.retain(|tag| tag.id != *id);
        }
    }
    let mut names = HashSet::new();
    for tag in &new {
        if tag.name.trim().is_empty() {
            return Err(ErrorCode::InvalidName.into());
        }
        if !names.insert(tag.name.trim().to_lowercase()) {
            return Err(ErrorCode::AlreadyExists.into());
        }
    }
    let others = before.iter().filter(|tag| !ids.contains(&tag.id));
    if others
        .clone()
        .any(|tag| names.contains(&tag.name.to_lowercase()))
    {
        return Err(ErrorCode::AlreadyExists.into());
    }
    let text = |tag: &Tag| serde_json::to_string(tag).unwrap_or_default();
    let trimmed = new.iter().map(|tag| Tag {
        name: tag.name.trim().to_owned(),
        ..(*tag).clone()
    });
    let all: Vec<Tag> = trimmed.chain(others.cloned()).collect();
    if before.iter().map(text).eq(all.iter().map(text)) {
        return Ok(());
    }
    for (position, tag) in all.iter().enumerate() {
        let color = serde_json::to_value(tag.color).unwrap_or_default();
        data.prepare_cached(
            "INSERT INTO tags (id, name, color, position, sidebar) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, color = excluded.color,
                 position = excluded.position, sidebar = excluded.sidebar",
        )?
        .execute(params![
            tag.id,
            tag.name,
            color.as_str(),
            position as i64,
            tag.sidebar
        ])?;
    }
    changes.tags = true;
    Ok(())
}

pub fn delete_tag(data: &Connection, tag: &str, changes: &mut Changes) -> Done<()> {
    let tagged = data
        .prepare("SELECT item, path FROM item_tags JOIN items ON items.id = item WHERE tag = ?1")?
        .query_map([tag], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    if data.execute("DELETE FROM tags WHERE id = ?1", [tag])? > 0 {
        data.execute(
            "INSERT OR REPLACE INTO deleted_tags (id, at_ms) VALUES (?1, ?2)",
            params![tag, now_ms()],
        )?;
        changes.tags = true;
    }
    for (item, path) in tagged {
        drop_if_empty(data, item)?;
        changes.path(path);
    }
    Ok(())
}

/// Forgets which tags were deleted a long time ago.
pub fn forget_deleted(data: &Connection, now_ms: i64) -> Done<()> {
    data.execute(
        "DELETE FROM deleted_tags WHERE at_ms < ?1",
        [now_ms - DELETED_MS],
    )?;
    Ok(())
}

fn drop_if_empty(data: &Connection, item: i64) -> Done<()> {
    data.prepare_cached(
        "DELETE FROM items WHERE id = ?1 AND note IS NULL AND view IS NULL
         AND NOT EXISTS (SELECT 1 FROM item_tags WHERE item = items.id)",
    )?
    .execute([item])?;
    Ok(())
}

/// Remembers when the user has changed something. A file that was missing is looked at again,
/// because the user has just seen it.
const TOUCH: &str = "changed_ms = ?2, unseen = max(unseen, missing_ms IS NOT NULL)";

fn touch(data: &Connection, item: i64) -> Done<()> {
    data.prepare_cached(&format!("UPDATE items SET {TOUCH} WHERE id = ?1"))?
        .execute([item, now_ms()])?;
    Ok(())
}

fn valid(path: &str) -> Done<String> {
    let key = paths::key(path);
    if key.is_empty() {
        return Err(ErrorCode::InvalidRequest.into());
    }
    Ok(key)
}

fn find(data: &Connection, key: &str) -> Done<Option<i64>> {
    Ok(data
        .prepare_cached("SELECT id FROM items WHERE key = ?1 AND removed_ms IS NULL")?
        .query_row([key], |row| row.get(0))
        .optional()?)
}

fn find_or_add(data: &Connection, path: &str, key: &str) -> Done<i64> {
    if let Some(id) = find(data, key)? {
        return Ok(id);
    }
    data.prepare_cached("INSERT INTO items (path, key, parent) VALUES (?1, ?2, ?3)")?
        .execute(params![paths::stored(path), key, paths::parent(key)])?;
    Ok(data.last_insert_rowid())
}

pub fn assign(data: &Connection, wish: &AssignTags, changes: &mut Changes) -> Done<()> {
    let add: Vec<&String> = wish
        .add
        .iter()
        .filter(|tag| !wish.remove.contains(tag))
        .collect();
    for tag in &add {
        let known = data
            .prepare_cached("SELECT 1 FROM tags WHERE id = ?1")?
            .exists([tag])?;
        if !known {
            return Err(ErrorCode::NotFound.into());
        }
    }
    let mut insert =
        data.prepare_cached("INSERT OR IGNORE INTO item_tags (item, tag) VALUES (?1, ?2)")?;
    let mut delete = data.prepare_cached("DELETE FROM item_tags WHERE item = ?1 AND tag = ?2")?;
    for path in &wish.paths {
        let key = valid(path)?;
        let item = if add.is_empty() {
            let Some(item) = find(data, &key)? else {
                continue;
            };
            item
        } else {
            find_or_add(data, path, &key)?
        };
        let mut changed = 0;
        for tag in &add {
            changed += insert.execute(params![item, tag])?;
        }
        for tag in &wish.remove {
            changed += delete.execute(params![item, tag])?;
        }
        if changed > 0 {
            touch(data, item)?;
            if add.is_empty() {
                drop_if_empty(data, item)?;
            }
            changes.path(path.clone());
        }
    }
    Ok(())
}

pub fn set_note(data: &Connection, path: &str, note: &str, changes: &mut Changes) -> Done<()> {
    let note = Some(note).filter(|note| !note.trim().is_empty());
    set(data, path, "note", note, changes)
}

pub fn set_view(
    data: &Connection,
    path: &str,
    view: &serde_json::Value,
    changes: &mut Changes,
) -> Done<()> {
    let view = Some(view)
        .filter(|view| !view.is_null())
        .map(ToString::to_string);
    set(data, path, "view", view.as_deref(), changes)
}

/// Also for folders that were deleted: they come back with the default view.
pub fn clear_views(data: &Connection, changes: &mut Changes) -> Done<()> {
    let mut find =
        data.prepare("SELECT path FROM items WHERE view NOTNULL AND removed_ms ISNULL")?;
    for path in find.query_map([], |row| row.get(0))? {
        changes.path(path?);
    }
    data.execute(
        "DELETE FROM items WHERE view NOTNULL AND note ISNULL
         AND NOT EXISTS (SELECT 1 FROM item_tags WHERE item = items.id)",
        [],
    )?;
    data.execute("UPDATE items SET view = NULL WHERE view NOTNULL", [])?;
    Ok(())
}

fn set(
    data: &Connection,
    path: &str,
    column: &str,
    value: Option<&str>,
    changes: &mut Changes,
) -> Done<()> {
    let key = valid(path)?;
    let item = match value {
        Some(_) => find_or_add(data, path, &key)?,
        None => match find(data, &key)? {
            Some(item) => item,
            None => return Ok(()),
        },
    };
    let changed = data
        .prepare_cached(&format!(
            "UPDATE items SET {column} = ?3, {TOUCH} WHERE id = ?1 AND {column} IS NOT ?3"
        ))?
        .execute(params![item, now_ms(), value])?;
    if changed > 0 {
        if value.is_none() {
            drop_if_empty(data, item)?;
        }
        changes.path(path.to_owned());
    }
    Ok(())
}

const RECORD: &str = "SELECT id, path, note, view, folder, (
         SELECT json_group_array(tag) FROM (
             SELECT tag FROM item_tags JOIN tags ON tags.id = tag
             WHERE item = items.id ORDER BY position))
     FROM items WHERE removed_ms IS NULL";

fn record(row: &Row<'_>) -> rusqlite::Result<ItemRecord> {
    let view: Option<String> = row.get(3)?;
    let tags: String = row.get(5)?;
    Ok(ItemRecord {
        path: row.get(1)?,
        folder: row.get(4)?,
        note: row.get(2)?,
        view: view.and_then(|view| serde_json::from_str(&view).ok()),
        tags: serde_json::from_str(&tags).unwrap_or_default(),
    })
}

/// Stored for these paths, in the same order and with the same spelling.
pub fn records(data: &Connection, asked: &[String]) -> Done<Vec<ItemRecord>> {
    let mut find = data.prepare_cached(&format!("{RECORD} AND key = ?1"))?;
    let mut found = vec![];
    for path in asked {
        let item = find.query_row([paths::key(path)], record).optional()?;
        found.extend(item.map(|item| ItemRecord {
            path: path.clone(),
            ..item
        }));
    }
    Ok(found)
}

pub fn in_folder(data: &Connection, folder: &str) -> Done<Vec<ItemRecord>> {
    find_records(data, "parent = ?1", &paths::key(folder))
}

/// Also files that were not there at the last look.
pub fn tagged(data: &Connection, tag: &str) -> Done<Vec<ItemRecord>> {
    if !tags(data)?.iter().any(|known| known.id == tag) {
        return Err(ErrorCode::NotFound.into());
    }
    find_records(
        data,
        "id IN (SELECT item FROM item_tags WHERE tag = ?1)",
        tag,
    )
}

fn find_records(data: &Connection, condition: &str, value: &str) -> Done<Vec<ItemRecord>> {
    let mut find = data.prepare_cached(&format!("{RECORD} AND {condition} ORDER BY key"))?;
    let found = find.query_map([value], record)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// Replaces the paths in `table`, the favorites or the hidden folders. Those that wait for a
/// deleted folder to come back stay.
pub fn set_list(data: &Connection, table: &str, new: &[String], changes: &mut Changes) -> Done<()> {
    let mut keys = HashSet::new();
    let mut wanted = vec![];
    for path in new {
        let key = valid(path)?;
        if keys.insert(key.clone()) {
            wanted.push((key, paths::stored(path)));
        }
    }
    let before = list(data, table)?;
    if before.iter().eq(wanted.iter().map(|(_, path)| path)) {
        return Ok(());
    }
    let mut delete = data.prepare_cached(&format!(
        "DELETE FROM {table} WHERE key = ?1 AND removed_ms IS NULL"
    ))?;
    for key in before.iter().map(|path| paths::key(path)) {
        if !keys.contains(&key) {
            delete.execute([key])?;
        }
    }
    let mut insert = data.prepare_cached(&format!(
        "INSERT INTO {table} (key, path, position, changed_ms, folder) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (key) WHERE removed_ms IS NULL
         DO UPDATE SET path = excluded.path, position = excluded.position"
    ))?;
    // Only folders can be hidden.
    let folder = (table == "hidden").then_some(true);
    for (position, (key, path)) in wanted.iter().enumerate() {
        insert.execute(params![key, path, position as i64, now_ms(), folder])?;
    }
    changes.list(table);
    Ok(())
}

fn in_order(columns: &str, table: &str) -> String {
    format!("SELECT {columns} FROM {table} WHERE removed_ms IS NULL ORDER BY position, id")
}

pub fn favorites(data: &Connection) -> Done<Vec<Favorite>> {
    let mut find = data.prepare_cached(&in_order("path, folder", "favorites"))?;
    let found = find.query_map([], |row| {
        let (path, folder) = (row.get(0)?, row.get(1)?);
        Ok(Favorite { path, folder })
    })?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// A folder that is not there now is listed all the same: it can be on a drive that is not
/// connected.
pub fn list(data: &Connection, table: &str) -> Done<Vec<String>> {
    let mut find = data.prepare_cached(&in_order("path", table))?;
    let found = find.query_map([], |row| row.get(0))?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}
