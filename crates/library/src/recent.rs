//! Recent items and searches.

use crate::DAY_MS;
use crate::changes::Changes;
use crate::paths;
use crate::store::Done;
use gf_contracts::library::{RecentItem, RecentItems, SavedSearch};
use gf_contracts::settings::SettingsChanged;
use gf_contracts::{ErrorCode, FileKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Files, folders and searches that are kept at most.
const ITEMS: u32 = 1000;
const SEARCHES: u32 = 100;

/// Longer texts are pasted by mistake.
const TEXT_LIMIT: usize = 500;

/// After this time, an opened folder counts half.
const HALF_LIFE_MS: f64 = (7 * DAY_MS) as f64;

/// What the user has decided about these lists.
#[derive(Clone, PartialEq, Eq)]
pub struct Rules {
    /// No item is recorded or shown. Those that are stored stay until they are too old, and
    /// appear again when the user turns this list on again.
    pub off: bool,
    /// `None` keeps everything.
    pub days: Option<u32>,
    /// Keys of folders whose contents never appear, sorted.
    excluded: Vec<String>,
}

impl Rules {
    fn hides(&self, key: &str) -> bool {
        self.excluded
            .iter()
            .any(|folder| paths::is_within(key, folder))
    }

    /// What was opened before this is forgotten.
    fn since(&self, now_ms: i64) -> i64 {
        self.days
            .map_or(i64::MIN, |days| now_ms - i64::from(days) * DAY_MS)
    }
}

/// What the modules that own these decisions said last. `None` until they said something.
#[derive(Default)]
pub struct Decisions {
    pub settings: Option<BTreeMap<String, Value>>,
    pub excluded: Option<Vec<String>>,
    /// Counts what was announced: an answer that was asked for before can be out of date.
    pub announced: u64,
    /// Those of the last request.
    used: Option<Rules>,
}

impl Decisions {
    fn rules(&self) -> Rules {
        let setting = |name| self.settings.as_ref().and_then(|all| all.get(name));
        let days = setting("settings.historyDays")
            .and_then(Value::as_u64)
            .map_or(30, |days| u32::try_from(days).unwrap_or(u32::MAX));
        let excluded = self.excluded.iter().flatten();
        let mut excluded: Vec<String> = excluded.map(|path| paths::key(path)).collect();
        excluded.sort_unstable();
        excluded.dedup();
        let known = self.settings.is_some() && self.excluded.is_some();
        Rules {
            off: !known || setting("settings.keepRecent") == Some(&Value::Bool(false)),
            // Nothing is deleted because of a guess.
            days: (days > 0 && self.settings.is_some()).then_some(days),
            excluded,
        }
    }

    /// The rules for a request, and whether they differ from those of the last one.
    pub fn apply(&mut self) -> (Rules, bool) {
        let rules = self.rules();
        let last = self.used.replace(rules.clone());
        let differ = last.is_some_and(|last| last != rules);
        (rules, differ)
    }

    /// Whether lists that were read before are out of date now. While none was read, nobody
    /// has to be told.
    pub fn settings_changed(&mut self, event: SettingsChanged) -> bool {
        self.announced += 1;
        if let Some(settings) = &mut self.settings {
            settings.extend(event.values);
            settings.retain(|key, _| !event.reset.contains(key));
        }
        self.used.is_some() && self.apply().1
    }

    /// As `settings_changed`. Comes often while the index is built.
    pub fn excluded_changed(&mut self, excluded: Vec<String>) -> bool {
        if self.excluded.as_ref() == Some(&excluded) {
            return false;
        }
        self.announced += 1;
        self.excluded = Some(excluded);
        self.used.is_some() && self.apply().1
    }
}

/// Requests about recent items overtake each other, because some wait for a slow drive. The
/// one that arrived last counts, see `Context::arrived_ms`.
#[derive(Default)]
pub struct Order {
    cleared_ms: f64,
    /// Of the requests that recorded something, when the last one arrived, and the time that
    /// its first item has got.
    last: Option<(f64, i64)>,
    /// When the last request about an item arrived, by its key.
    items: HashMap<String, f64>,
}

impl Order {
    /// The items for which no later request arrived.
    pub fn latest<'a, T>(
        &mut self,
        items: &'a [T],
        path: impl Fn(&T) -> &str,
        arrived_ms: f64,
    ) -> Vec<&'a T> {
        let mut latest = vec![];
        for item in items {
            let key = paths::key(path(item));
            let last = self.items.entry(key).or_insert(self.cleared_ms);
            if arrived_ms >= *last {
                *last = arrived_ms;
                latest.push(item);
            }
        }
        if self.items.len() > ITEMS as usize {
            // As if all had been cleared before the next request: at worst, a file on a slow
            // drive is not recorded.
            self.cleared_ms = self.items.values().copied().fold(self.cleared_ms, f64::max);
            self.items.clear();
        }
        latest
    }

    /// The time for the first of `count` items that were opened at `opened_ms`: later than
    /// `last_ms`, the last one that is stored, unless the request was overtaken.
    pub fn place(&mut self, arrived_ms: f64, opened_ms: i64, count: i64, last_ms: i64) -> i64 {
        match self.last {
            Some((last, first_ms)) if arrived_ms < last => opened_ms.min(first_ms - count),
            _ => {
                let first_ms = opened_ms.max(last_ms + 1);
                self.last = Some((arrived_ms, first_ms));
                first_ms
            }
        }
    }

    /// Keys of the items that were opened after this request to clear all arrived.
    pub fn clear(&mut self, arrived_ms: f64) -> Vec<&String> {
        self.cleared_ms = self.cleared_ms.max(arrived_ms);
        self.items.retain(|_, last| *last > self.cleared_ms);
        self.items.keys().collect()
    }
}

/// What is left of a score after the time since it was stored.
fn faded(score: f64, stored_ms: i64, now_ms: i64) -> f64 {
    score * 0.5_f64.powf((now_ms - stored_ms).max(0) as f64 / HALF_LIFE_MS)
}

/// When the last item was opened. Does not trust a time in the future: the clock was wrong.
pub fn last(data: &Connection, now_ms: i64) -> Done<i64> {
    let last = "SELECT coalesce(max(opened_ms), 0) FROM recent WHERE opened_ms < ?1";
    Ok(data.query_row(last, [now_ms + 1000], |row| row.get(0))?)
}

/// Items with whether they are folders, the one that was opened last at the end.
pub fn record(
    data: &Connection,
    opened: &[&(String, bool)],
    rules: &Rules,
    first_ms: i64,
    changes: &mut Changes,
) -> Done<()> {
    for (i, (path, folder)) in opened.iter().enumerate() {
        let key = paths::key(path);
        if rules.hides(&key) {
            continue;
        }
        let at_ms = first_ms + i as i64;
        let before = data
            .prepare_cached(
                "SELECT score, opened_ms FROM recent WHERE key = ?1 AND removed_ms IS NULL",
            )?
            .query_row([&key], |row| Ok(faded(row.get(0)?, row.get(1)?, at_ms)))
            .optional()?;
        data.prepare_cached(
            "INSERT INTO recent (path, key, folder, opened_ms, score) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (key) WHERE removed_ms IS NULL DO UPDATE SET
                 path = excluded.path, folder = excluded.folder,
                 opened_ms = excluded.opened_ms, score = excluded.score, missing_ms = NULL",
        )?
        .execute(params![
            paths::stored(path),
            key,
            folder,
            at_ms,
            before.unwrap_or(0.0) + 1.0
        ])?;
        changes.recent = true;
    }
    for folder in [false, true] {
        data.execute(
            "DELETE FROM recent WHERE folder = ?1 AND id NOT IN (
                 SELECT id FROM recent WHERE folder = ?1
                 ORDER BY opened_ms DESC, id DESC LIMIT ?2)",
            params![folder, ITEMS],
        )?;
    }
    Ok(())
}

/// Deletes what is older than the user wants to keep.
pub fn expire(data: &Connection, rules: &Rules, now_ms: i64) -> Done<()> {
    let since = rules.since(now_ms);
    data.execute("DELETE FROM recent WHERE opened_ms < ?1", [since])?;
    data.execute("DELETE FROM search_history WHERE at_ms < ?1", [since])?;
    Ok(())
}

struct Opened {
    item: RecentItem,
    score: f64,
}

/// Everything that may be shown, the latest first.
fn list(data: &Connection, rules: &Rules, now_ms: i64) -> Done<Vec<Opened>> {
    if rules.off {
        return Ok(vec![]);
    }
    let mut find = data.prepare_cached(
        "SELECT path, folder, opened_ms, score, key FROM recent
         WHERE removed_ms IS NULL AND missing_ms IS NULL AND opened_ms >= ?1
         ORDER BY opened_ms DESC, id DESC",
    )?;
    let rows = find.query_map([rules.since(now_ms)], |row| {
        let (path, folder): (String, bool) = (row.get(0)?, row.get(1)?);
        let kind = match folder {
            true => FileKind::Folder,
            false => FileKind::of_extension(paths::extension(&path)),
        };
        let item = RecentItem {
            path,
            folder,
            kind,
            opened_ms: row.get(2)?,
        };
        let score = faded(row.get(3)?, item.opened_ms, now_ms);
        Ok((Opened { item, score }, row.get::<_, String>(4)?))
    })?;
    let mut found = vec![];
    for row in rows {
        let (opened, key) = row?;
        if !rules.hides(&key) {
            found.push(opened);
        }
    }
    Ok(found)
}

/// The latest items: only folders, only files, or both.
pub fn latest(
    data: &Connection,
    rules: &Rules,
    now_ms: i64,
    folders: Option<bool>,
    limit: u32,
) -> Done<RecentItems> {
    let mut found = list(data, rules, now_ms)?;
    found.retain(|opened| folders.is_none_or(|folders| opened.item.folder == folders));
    Ok(first(found, limit))
}

/// Folders by how often and how lately they were opened, without those that the user hides.
pub fn frequent(data: &Connection, rules: &Rules, now_ms: i64, limit: u32) -> Done<RecentItems> {
    let mut found = list(data, rules, now_ms)?;
    let hidden: HashSet<String> = data
        .prepare_cached("SELECT key FROM hidden WHERE removed_ms IS NULL")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    found.retain(|opened| opened.item.folder && !hidden.contains(&paths::key(&opened.item.path)));
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    Ok(first(found, limit))
}

fn first(found: Vec<Opened>, limit: u32) -> RecentItems {
    let total = found.len() as u32;
    let items = found.into_iter().map(|opened| opened.item);
    RecentItems {
        items: items.take(limit as usize).collect(),
        total,
    }
}

pub fn forget(data: &Connection, forgotten: &[&String], changes: &mut Changes) -> Done<()> {
    for path in forgotten {
        let gone = data
            .prepare_cached("DELETE FROM recent WHERE key = ?1")?
            .execute([paths::key(path)])?;
        changes.recent |= gone > 0;
    }
    Ok(())
}

/// Forgets all items that were opened last at `since_ms` or later, except those with the keys
/// in `keep`.
pub fn clear(
    data: &Connection,
    since_ms: i64,
    keep: &[&String],
    changes: &mut Changes,
) -> Done<()> {
    let keep = serde_json::json!(keep).to_string();
    let gone = data.execute(
        "DELETE FROM recent WHERE opened_ms >= ?1 AND (removed_ms IS NOT NULL
         OR key NOT IN (SELECT value FROM json_each(?2)))",
        params![since_ms, keep],
    )?;
    changes.recent |= gone > 0;
    Ok(())
}

pub fn saved(data: &Connection) -> Done<Vec<SavedSearch>> {
    let mut find =
        data.prepare_cached("SELECT id, name, query FROM saved_searches ORDER BY position")?;
    let rows = find.query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?))
    })?;
    rows.map(|row| {
        let (id, name, query) = row?;
        let query = serde_json::from_str(&query).map_err(|_| ErrorCode::Corrupt)?;
        Ok(SavedSearch { id, name, query })
    })
    .collect()
}

pub fn set_saved(data: &Connection, new: &[SavedSearch], changes: &mut Changes) -> Done<()> {
    let mut ids = HashSet::new();
    if !new
        .iter()
        .all(|search| !search.id.is_empty() && ids.insert(&search.id))
    {
        return Err(ErrorCode::InvalidRequest.into());
    }
    if new.iter().any(|search| search.name.trim().is_empty()) {
        return Err(ErrorCode::InvalidName.into());
    }
    let text = |search: &SavedSearch| {
        let SavedSearch { id, name, query } = search;
        (id.clone(), name.trim().to_owned(), query.to_string())
    };
    if saved(data)?.iter().map(text).eq(new.iter().map(text)) {
        return Ok(());
    }
    data.execute("DELETE FROM saved_searches", [])?;
    for (position, search) in new.iter().enumerate() {
        let (id, name, query) = text(search);
        data.execute(
            "INSERT INTO saved_searches (id, name, query, position) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, query, position as i64],
        )?;
    }
    changes.searches = true;
    Ok(())
}

pub fn record_search(
    data: &Connection,
    text: &str,
    now_ms: i64,
    changes: &mut Changes,
) -> Done<()> {
    let text = text.trim();
    if text.is_empty() || text.len() > TEXT_LIMIT {
        return Ok(());
    }
    // The number of the row gives the order.
    data.execute(
        "INSERT OR REPLACE INTO search_history (id, text, at_ms)
         VALUES ((SELECT coalesce(max(id), 0) + 1 FROM search_history), ?1, ?2)",
        params![text, now_ms],
    )?;
    data.execute(
        "DELETE FROM search_history WHERE id NOT IN (
             SELECT id FROM search_history ORDER BY id DESC LIMIT ?1)",
        [SEARCHES],
    )?;
    changes.searches = true;
    Ok(())
}

pub fn searches(data: &Connection, rules: &Rules, now_ms: i64, limit: u32) -> Done<Vec<String>> {
    let mut find = data.prepare_cached(
        "SELECT text FROM search_history WHERE at_ms >= ?1 ORDER BY id DESC LIMIT ?2",
    )?;
    let found = find.query_map(params![rules.since(now_ms), limit], |row| row.get(0))?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

pub fn forget_search(data: &Connection, text: &str, changes: &mut Changes) -> Done<()> {
    let gone = data.execute("DELETE FROM search_history WHERE text = ?1", [text.trim()])?;
    changes.searches |= gone > 0;
    Ok(())
}

pub fn clear_searches(data: &Connection, changes: &mut Changes) -> Done<()> {
    changes.searches |= data.execute("DELETE FROM search_history", [])? > 0;
    Ok(())
}
