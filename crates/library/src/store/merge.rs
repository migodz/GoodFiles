//! Puts one database together from several copies, some of them damaged.
//!
//! Much damage goes without an error: a row is gone, or its number or text has become another
//! one. So a table of a damaged copy counts as complete only when it agrees with its indexes,
//! and is completed from the next copy otherwise. What the user has deleted since that copy was
//! made can come back then; nothing is lost instead.

use super::{Done, PRIVATE, is_damage};
use crate::paths;
use gf_contracts::library::TagColor;
use rusqlite::types::{Value, ValueRef};
use rusqlite::{CachedStatement, Connection, OptionalExtension, Row, params, params_from_iter};
use std::collections::{HashMap, HashSet};

/// Numbers of rows above this are damage. The next number after the highest one that SQLite
/// can store would be an error.
const NUMBERS: i64 = 1 << 40;

/// Stands for what could not be read of a text.
const LOST: char = char::REPLACEMENT_CHARACTER;

pub struct Column {
    name: String,
    kind: String,
    required: bool,
}

pub struct Table {
    name: String,
    columns: Vec<Column>,
}

/// A value, and whether it is the one that was stored.
struct Cell {
    value: Value,
    sure: bool,
}

/// Another copy, in a transaction that keeps it as it is.
pub struct Source {
    pub data: Connection,
    pub sound: bool,
}

pub struct Merged {
    /// Something was read, or it is certain that nothing was stored.
    pub any: bool,
    /// Nothing that the user has typed in was lost from the first source.
    pub complete: bool,
    /// The first source is not damaged at all.
    pub sound: bool,
}

pub fn tables(data: &Connection) -> Done<Vec<Table>> {
    let names = data
        .prepare(
            "SELECT name FROM sqlite_schema
             WHERE type = 'table' AND name NOT GLOB 'sqlite_*' ORDER BY rowid",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let mut tables = vec![];
    for name in names {
        let columns = data
            .prepare(
                "SELECT name, type, \"notnull\" OR pk FROM pragma_table_info(?1) ORDER BY cid",
            )?
            .query_map([&name], |row| {
                Ok(Column {
                    name: row.get(0)?,
                    kind: row.get(1)?,
                    required: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        tables.push(Table { name, columns });
    }
    Ok(tables)
}

impl Column {
    /// SQLite notices neither a text that is not one any more nor a value of another kind.
    fn fits(&self, value: ValueRef) -> bool {
        match (self.kind.as_str(), value) {
            (_, ValueRef::Null) => !self.required,
            // Sectors that are lost are often filled with zeros.
            ("TEXT", ValueRef::Text(text)) => {
                !text.contains(&0) && std::str::from_utf8(text).is_ok_and(|text| self.can_be(text))
            }
            ("INTEGER" | "INT", ValueRef::Integer(_)) => true,
            ("REAL", ValueRef::Real(_)) => true,
            ("BLOB", ValueRef::Blob(_)) => true,
            _ => false,
        }
    }

    fn can_be(&self, text: &str) -> bool {
        match self.name.as_str() {
            "color" => serde_json::from_value::<TagColor>(text.into()).is_ok(),
            "query" | "view" | "content" => serde_json::from_str::<serde_json::Value>(text).is_ok(),
            _ => true,
        }
    }

    fn read(&self, value: ValueRef) -> Cell {
        if self.fits(value) {
            let (value, sure) = (value.try_into().unwrap_or(Value::Null), true);
            return Cell { value, sure };
        }
        let mut text = String::new();
        if let ValueRef::Text(bytes) | ValueRef::Blob(bytes) = value {
            for c in String::from_utf8_lossy(bytes).chars() {
                let c = if c == '\0' { LOST } else { c };
                if c != LOST || !text.ends_with(LOST) {
                    text.push(c);
                }
            }
        }
        let readable = text.chars().any(|c| c != LOST) && self.can_be(&text);
        let value = match (self.name.as_str(), self.kind.as_str()) {
            (_, "TEXT") if readable => text.into(),
            ("color", _) => "gray".to_owned().into(),
            ("query", _) => "{}".to_owned().into(),
            // A tag that is not shown would seem to be lost.
            ("sidebar", _) => 1.into(),
            (_, "TEXT") if self.required => LOST.to_string().into(),
            _ if self.required => 0.into(),
            _ => Value::Null,
        };
        Cell { value, sure: false }
    }
}

impl Table {
    fn at(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|column| column.name == name)
    }

    fn names(&self) -> String {
        let names: Vec<&str> = self.columns.iter().map(|c| c.name.as_str()).collect();
        names.join(", ")
    }

    /// Makes a row of a damaged table, or of its index, one that can be stored.
    fn mend(&self, mut row: Vec<Cell>, from_index: bool) -> Vec<Cell> {
        if let Some(Value::Integer(..=0 | NUMBERS..)) = self.value(&row, "id") {
            let (value, sure) = (Value::Null, false);
            row[0] = Cell { value, sure };
        }
        if let (Some(path), Some(key)) = (self.at("path"), self.at("key")) {
            // They are two spellings of the same, so one says whether the other is right.
            if row[key].sure && !row[path].sure {
                row[path].value = row[key].value.clone();
            }
            if let Value::Text(text) = &row[path].value {
                let value = Value::from(paths::key(text));
                row[path].sure &= row[key].sure && row[key].value == value;
                let sure = row[path].sure || from_index;
                row[key] = Cell { value, sure };
            }
            if let (Some(parent), Value::Text(text)) = (self.at("parent"), &row[key].value) {
                let (value, sure) = (paths::parent(text).to_owned().into(), row[key].sure);
                row[parent] = Cell { value, sure };
            }
            if !row[key].sure {
                // What is beside damage can be damaged too. The file seems to be there, so that
                // nothing forgets the row.
                for (cell, column) in row.iter_mut().zip(&self.columns).skip(1) {
                    cell.sure &= column.kind == "TEXT";
                    if ["removed_ms", "missing_ms"].contains(&column.name.as_str()) {
                        cell.value = Value::Null;
                    }
                }
            }
        }
        let is_sure = row.iter().all(|cell| cell.sure);
        if let (Some(unseen), false) = (self.at("unseen"), is_sure) {
            row[unseen].value = 1.into();
        }
        row
    }

    fn value<'a>(&self, row: &'a [Cell], name: &str) -> Option<&'a Value> {
        self.at(name).map(|at| &row[at].value)
    }
}

/// Whether every value is one that can have been stored.
pub fn all_fit(data: &Connection) -> Done<bool> {
    for table in tables(data)? {
        let mut find = data.prepare(&format!("SELECT * FROM {} NOT INDEXED", table.name))?;
        let mut rows = find.query([])?;
        while let Some(row) = rows.next()? {
            for (i, column) in table.columns.iter().enumerate() {
                if !column.fits(row.get_ref(i)?) {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// Copies everything that can be read into the empty database `new`. Each source completes
/// those before it, which are newer.
pub fn merge(
    sources: &[Source],
    new: &Connection,
    private: bool,
    go_on: &dyn Fn() -> Done<()>,
) -> Done<Merged> {
    let (mut some, mut all, mut complete) = (false, true, true);
    let is_sound = sources.first().is_some_and(|first| first.sound);
    let mut numbers = vec![Numbers::new(); sources.len()];
    // In this order, what a row refers to is there before it.
    for table in tables(new)? {
        let name = table.name.as_str();
        let is_private = PRIVATE.contains(&name);
        if is_private && !private {
            continue;
        }
        let mut rows = Rows::new(new, &table, sources)?;
        let mut whole = false;
        for (i, source) in sources.iter().enumerate() {
            let read = if name == "item_tags" {
                let numbers = (!is_sound).then_some(&numbers[i]);
                copy_item_tags(source, new, i == 0, numbers, go_on)?
            } else {
                rows.copy(source, i == 0, &mut numbers[i], go_on)?
            };
            if i == 0 {
                complete &= read || is_private;
                rows.trusted = read;
            }
            if is_private && !read {
                new.execute(&format!("DELETE FROM {name}"), [])?;
            }
            whole |= read;
            // The numbers of older items are needed for their tags.
            if whole && (is_sound || name != "items") {
                break;
            }
            rows.adds = !whole;
        }
        all &= whole;
        some |= new.prepare(&format!("SELECT 1 FROM {name}"))?.exists([])?;
    }
    if !is_sound {
        clean(new)?;
    }
    Ok(Merged {
        any: some || all,
        complete: complete && !sources.is_empty(),
        sound: is_sound && complete,
    })
}

/// Removes rows that say nothing, or the same as another one.
fn clean(new: &Connection) -> Done<()> {
    new.execute_batch(
        "DELETE FROM items WHERE note IS NULL AND view IS NULL
             AND NOT EXISTS (SELECT 1 FROM item_tags WHERE item = items.id);",
    )?;
    for table in ["tags", "saved_searches"] {
        new.execute(
            &format!(
                "DELETE FROM {table} WHERE instr(id, ?1) AND EXISTS (
                     SELECT 1 FROM {table} AS other
                     WHERE other.name = {table}.name AND NOT instr(other.id, ?1))"
            ),
            [LOST.to_string()],
        )?;
    }
    Ok(())
}

/// What the numbers of items in a source are in the new database. `None` for a number that
/// damage has given to several.
type Numbers = HashMap<i64, Option<i64>>;

/// The rows of a table in the new database.
struct Rows<'a> {
    new: &'a Connection,
    table: &'a Table,
    insert: CachedStatement<'a>,
    /// Columns of a row that an older source may know better.
    unsure: HashMap<i64, Vec<usize>>,
    /// The first source has all rows with their right numbers.
    trusted: bool,
    /// Rows that are not there yet are added.
    adds: bool,
}

impl<'a> Rows<'a> {
    fn new(new: &'a Connection, table: &'a Table, sources: &[Source]) -> Done<Self> {
        let (name, columns) = (&table.name, table.names());
        if table.at("id") == Some(0) && table.columns[0].kind == "INTEGER" {
            // A number that a source has used stands for the same row for ever.
            let ways = [
                format!("SELECT max(id) FROM {name}"),
                format!("SELECT seq FROM sqlite_sequence WHERE name = '{name}'"),
            ];
            let used = sources.iter().flat_map(|source| {
                ways.iter()
                    .filter_map(|way| source.data.query_row(way, [], |row| row.get(0)).ok())
            });
            let used: Option<i64> = used.filter(|used| *used < NUMBERS).max();
            new.execute(
                "INSERT INTO sqlite_sequence (name, seq) VALUES (?1, ?2)",
                params![name, used.unwrap_or(0)],
            )?;
        }
        let marks = vec!["?"; table.columns.len()].join(", ");
        Ok(Self {
            new,
            table,
            insert: new.prepare_cached(&format!(
                "INSERT OR IGNORE INTO {name} ({columns}) VALUES ({marks})"
            ))?,
            unsure: HashMap::new(),
            trusted: false,
            adds: true,
        })
    }

    /// Returns whether it is certain that this was everything.
    fn copy(
        &mut self,
        source: &Source,
        first: bool,
        numbers: &mut Numbers,
        go_on: &dyn Fn() -> Done<()>,
    ) -> Done<bool> {
        let (table, mut whole) = (self.table, true);
        let agrees = source.sound || agrees(&source.data, &table.name)?;
        let mut count = 0_usize;
        let mut take = |row: Vec<Cell>, from_index: bool| -> Done<()> {
            count += 1;
            if count.is_multiple_of(1000) {
                go_on()?;
            }
            let mut row = match source.sound {
                true => row,
                false => table.mend(row, from_index),
            };
            if !agrees {
                // Damage makes nothing of a value without a sign of it.
                for name in ["note", "view", "folder"] {
                    if let Some(at) = table.at(name).filter(|&at| row[at].value == Value::Null) {
                        row[at].sure = false;
                    }
                }
            }
            let old = (!first).then_some(&source.data);
            let place = self.add(&row, old, from_index)?;
            // An older source has rows that are not needed.
            whole &= row.iter().all(|cell| cell.sure) && (place.is_some() || !first);
            if let (Some(place), Some(Value::Integer(id))) = (place, table.value(&row, "id"))
                && !(first && source.sound)
            {
                let known = numbers.entry(*id).or_insert(Some(place));
                *known = known.filter(|known| *known == place);
            }
            Ok(())
        };
        let end = read_numbered(&source.data, table, &mut |row| take(row, false))?;
        if !end || !agrees {
            // The index still knows the items whose page is lost.
            if table.at("key").is_some() {
                read_index(&source.data, table, &mut |row| take(row, true))?;
            }
            whole = false;
        }
        Ok(whole)
    }

    /// Returns the row that has it now, `None` when there is no place for it.
    fn add(
        &mut self,
        row: &[Cell],
        old: Option<&Connection>,
        from_index: bool,
    ) -> Done<Option<i64>> {
        if let Some(place) = self.insert(row, false)? {
            return Ok(Some(place));
        }
        if let Some(place) = self.same(row, old, from_index)? {
            self.complete(place, row)?;
            return Ok(Some(place));
        }
        // Its number can belong to another row.
        match self.table.value(row, "id") {
            Some(Value::Integer(_)) => self.insert(row, true),
            _ => Ok(None),
        }
    }

    fn insert(&mut self, row: &[Cell], renumber: bool) -> Done<Option<i64>> {
        let skipped = usize::from(renumber);
        let values = row[skipped..].iter().map(|cell| &cell.value);
        let values = std::iter::repeat_n(&Value::Null, skipped).chain(values);
        if !self.adds || self.insert.execute(params_from_iter(values))? == 0 {
            return Ok(None);
        }
        let place = self.new.last_insert_rowid();
        // The number stays.
        let unsure = (0..row.len()).filter(|&i| !row[i].sure && Some(i) != self.table.at("id"));
        let unsure: Vec<usize> = unsure.collect();
        if !unsure.is_empty() {
            self.unsure.insert(place, unsure);
        }
        Ok(Some(place))
    }

    /// Finds the row that stands for the same file or tag. A number alone is no proof of that,
    /// and neither is a path that another file has now.
    fn same(&self, row: &[Cell], old: Option<&Connection>, from_index: bool) -> Done<Option<i64>> {
        let (new, name) = (self.new, &self.table.name);
        let value = |name| self.table.value(row, name).unwrap_or(&Value::Null);
        let (id, key) = (value("id"), value("key"));
        let find = |sql: &str, values: &[&Value]| {
            let mut find = new.prepare_cached(sql)?;
            let values = params_from_iter(values.iter().copied());
            find.query_row(values, |row| row.get::<_, i64>(0))
                .optional()
        };
        if self.table.at("key").is_none() {
            return Ok(find(
                &format!("SELECT rowid FROM {name} WHERE id = ?1"),
                &[id],
            )?);
        }
        let file = [value("volume"), value("file"), value("created_ns")];
        let found = find(
            &format!(
                "SELECT id FROM {name} WHERE id = ?1 AND (key = ?2
                 OR (volume, file, created_ns) = (?3, ?4, ?5))"
            ),
            &[id, key, file[0], file[1], file[2]],
        )?;
        if found.is_some() {
            return Ok(found);
        }
        // Written so that the indexes are used.
        let removed = match value("removed_ms") {
            Value::Integer(at) => format!("IS NOT NULL AND removed_ms = {at}"),
            _ => "IS NULL".into(),
        };
        let found = find(
            &format!(
                "SELECT id FROM {name} WHERE key = ?1 AND removed_ms {removed}
                 AND ((volume, file, created_ns) = (?2, ?3, ?4)) IS NOT FALSE"
            ),
            &[key, file[0], file[1], file[2]],
        )?;
        if let Some(place) = found {
            // The file with this number was moved, and another one has its path.
            let mut moved = false;
            if let (true, Some(old)) = (self.trusted, old) {
                let other = format!("SELECT 1 FROM {name} WHERE id = ?1 AND key <> ?2");
                moved = new.prepare_cached(&other)?.exists(params![id, key])?
                    || old
                        .prepare_cached(&other)
                        .and_then(|mut find| find.exists(params![place, key]))
                        .unwrap_or(true);
            }
            return Ok((!moved).then_some(place));
        }
        // A row whose path could not be read has only its number.
        let is_key = |i: &usize| Some(*i) == self.table.at("key");
        let nameless = |id: &i64| self.unsure.get(id).is_some_and(|it| it.iter().any(is_key));
        Ok(match id {
            Value::Integer(id) if from_index || old.is_some() => Some(*id).filter(nameless),
            _ => None,
        })
    }

    /// Takes over what was unsure of a row.
    fn complete(&mut self, place: i64, row: &[Cell]) -> Done<()> {
        let Some(mut unsure) = self.unsure.remove(&place) else {
            return Ok(());
        };
        let table = &self.table.name;
        let set = |i: usize| -> Done<()> {
            let name = &self.table.columns[i].name;
            let sql = format!("UPDATE OR IGNORE {table} SET {name} = ?2 WHERE rowid = ?1");
            let mut update = self.new.prepare_cached(&sql)?;
            update.execute(params![place, row[i].value])?;
            Ok(())
        };
        if let (Some(path), Some(key)) = (self.table.at("path"), self.table.at("key"))
            && unsure.contains(&key)
            && row[key].sure
        {
            // Another spelling is better than another path.
            let find = format!("SELECT path FROM {table} WHERE rowid = ?1");
            let mut find = self.new.prepare_cached(&find)?;
            let known: String = find.query_row([place], |row| row.get(0))?;
            if row[key].value != Value::from(paths::key(&known)) {
                set(path)?;
            }
        }
        for &i in unsure.iter().filter(|&&i| row[i].sure) {
            set(i)?;
        }
        unsure.retain(|&i| !row[i].sure);
        if !unsure.is_empty() {
            self.unsure.insert(place, unsure);
        }
        Ok(())
    }
}

/// Whether a table and its indexes have the same rows.
fn agrees(data: &Connection, table: &str) -> Done<bool> {
    let check = format!("PRAGMA integrity_check({table})");
    match data.query_row(&check, [], |row| row.get::<_, String>(0)) {
        Err(error) if !is_damage(&error) => Err(error.into()),
        answer => Ok(answer.is_ok_and(|answer| answer == "ok")),
    }
}

/// Gives the numbers and keys that an index has to `take`, as rows without anything else.
fn read_index(data: &Connection, table: &Table, take: Take) -> Done<()> {
    let name = &table.name;
    for order in ORDERS {
        let select = format!(
            "SELECT id, key FROM {name} INDEXED BY {name}_key
             WHERE removed_ms IS NULL AND id > ?1 ORDER BY key {order}"
        );
        let mut take = |found: &Row| {
            let cells = table.columns.iter().map(|column| {
                let at = ["id", "key"].iter().position(|name| *name == column.name);
                let mut cell = column.read(at.map_or(Ok(ValueRef::Null), |at| found.get_ref(at))?);
                cell.sure &= at.is_some();
                Ok(cell)
            });
            take(cells.collect::<rusqlite::Result<_>>()?)
        };
        if read_rows(data, &select, 0, &mut take)?.end {
            break;
        }
    }
    Ok(())
}

/// What the first way doesn't reach behind a damaged page, the other may.
const ORDERS: [&str; 2] = ["ASC", "DESC"];

type Take<'a> = &'a mut dyn FnMut(Vec<Cell>) -> Done<()>;

/// Reads past damaged pages, and returns whether there were none. It uses only the table, so
/// damaged indexes don't matter. A row can come twice.
fn read_numbered(data: &Connection, table: &Table, take: Take) -> Done<bool> {
    let (name, columns) = (&table.name, table.names());
    let select =
        format!("SELECT rowid, {columns} FROM {name} NOT INDEXED WHERE rowid > ?1 ORDER BY rowid");
    let one = format!("{select} LIMIT 1");
    let mut take = |row: &Row| {
        let cells = table.columns.iter().enumerate();
        let cells = cells.map(|(i, column)| Ok(column.read(row.get_ref(i + 1)?)));
        take(cells.collect::<rusqlite::Result<_>>()?)
    };
    let mut after = i64::MIN;
    let mut whole = true;
    loop {
        let read = read_rows(data, &select, after, &mut take)?;
        if read.end {
            return Ok(whole);
        }
        whole = false;
        // Damage puts numbers out of order. The next one must be higher than all before, or
        // this would never end.
        let last = [read.last, read.highest].into_iter().flatten();
        let last = last.filter(|last| *last > after).chain([after]).next();
        let last = last.unwrap_or(after).max(0);
        // Looks for the next number from which on reading works again: first by steps that
        // double, then between the last two.
        let works = |after| -> Done<bool> {
            let next = read_rows(data, &one, after, &mut |_| Ok(()))?;
            Ok(next.end && next.last.is_none_or(|last| last > after))
        };
        let mut bad = last;
        let mut good = None;
        for next in (0..63).map_while(|i| last.checked_add(1 << i)) {
            if works(next)? {
                good = Some(next);
                break;
            }
            bad = next;
        }
        let Some(mut good) = good else {
            return Ok(false);
        };
        while good - bad > 1 {
            let middle = bad + (good - bad) / 2;
            if works(middle)? {
                good = middle;
            } else {
                bad = middle;
            }
        }
        after = good;
    }
}

struct Read {
    last: Option<i64>,
    highest: Option<i64>,
    /// Without an error.
    end: bool,
}

/// Gives the rows after a number to `take`. That number is their first column.
fn read_rows(
    data: &Connection,
    select: &str,
    after: i64,
    take: &mut dyn FnMut(&Row) -> Done<()>,
) -> Done<Read> {
    let mut read = Read {
        last: None,
        highest: None,
        end: false,
    };
    let mut find = match data.prepare_cached(select) {
        Err(error) if is_damage(&error) => return Ok(read),
        find => find?,
    };
    let mut rows = find.query([after])?;
    loop {
        match rows.next() {
            Ok(Some(row)) => {
                let ValueRef::Integer(number) = row.get_ref(0)? else {
                    continue;
                };
                read.last = Some(number);
                read.highest = read.highest.max(read.last);
                take(row)?;
            }
            Ok(None) => {
                read.end = true;
                return Ok(read);
            }
            Err(error) if is_damage(&error) => return Ok(read),
            Err(error) => return Err(error.into()),
        }
    }
}

type Pairs = HashSet<(String, i64)>;

/// `numbers` say which items those of the source are now; without them they are the same.
fn copy_item_tags(
    source: &Source,
    new: &Connection,
    first: bool,
    numbers: Option<&Numbers>,
    go_on: &dyn Fn() -> Done<()>,
) -> Done<bool> {
    let tags = new
        .prepare("SELECT id FROM tags")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<HashSet<String>>>()?;
    let mut insert = new.prepare("INSERT OR IGNORE INTO item_tags (tag, item) VALUES (?1, ?2)")?;
    let (mut all_taken, mut count) = (true, 0_usize);
    let mut take = |tag: &str, item: i64| -> Done<()> {
        count += 1;
        if count.is_multiple_of(1000) {
            go_on()?;
        }
        let item = match numbers {
            Some(numbers) => numbers.get(&item).copied().flatten(),
            None => Some(item),
        };
        match item.filter(|_| tags.contains(tag)) {
            Some(item) => _ = insert.execute(params![tag, item])?,
            // An older source has items that are not there any more.
            None => all_taken &= !first,
        }
        Ok(())
    };
    if source.sound {
        let mut find = source.data.prepare("SELECT tag, item FROM item_tags")?;
        let mut rows = find.query([])?;
        while let Some(row) = rows.next()? {
            take(row.get_ref(0)?.as_str().unwrap_or_default(), row.get(1)?)?;
        }
        return Ok(all_taken);
    }
    // Both have everything, so that a number that has become another one is noticed.
    let (table, table_end) = read_pairs(&source.data, "NOT INDEXED", ["tag", "item"])?;
    let index = "INDEXED BY item_tags_item";
    let (index, index_end) = read_pairs(&source.data, index, ["item", "tag"])?;
    let whole = table_end && index_end && agrees(&source.data, "item_tags")?;
    let pairs: Pairs = match (table_end, index_end) {
        (true, false) => table,
        (false, true) => index,
        (true, true) if !table.is_subset(&index) && !index.is_subset(&table) => {
            table.intersection(&index).cloned().collect()
        }
        _ => table.into_iter().chain(index).collect(),
    };
    for (tag, item) in &pairs {
        take(tag, *item)?;
    }
    Ok(whole && all_taken)
}

fn read_pairs(data: &Connection, way: &str, order: [&str; 2]) -> Done<(Pairs, bool)> {
    let mut pairs = Pairs::new();
    for direction in ORDERS {
        let [one, two] = order;
        let select = format!(
            "SELECT item, tag FROM item_tags {way} WHERE item > ?1
             ORDER BY {one} {direction}, {two} {direction}"
        );
        let read = read_rows(data, &select, 0, &mut |row| {
            if let Ok(tag) = row.get(1) {
                pairs.insert((tag, row.get(0)?));
            }
            Ok(())
        })?;
        if read.end {
            return Ok((pairs, true));
        }
    }
    Ok((pairs, false))
}
