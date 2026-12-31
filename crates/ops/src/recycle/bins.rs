//! Answers what the interface asks about the recycle bins. Their contents are read once, and
//! after that only what is new; a view of them is sorted once and then served page by page.

use super::order::Order;
use super::records::{self, Check, Contents, Stamp};
use super::watch::Watch;
use super::{Recycled, Settings};
use crate::disk::since_1970;
use crate::paths::{from_text, shown};
use gf_contracts::browse::ChineseCollation;
use gf_contracts::ops::{
    RecycleBin, RecycleBinChanged, RecycleBins, RecycleScope, RecycledItem, RecycledItems,
    RecycledKind, RecycledQuery, RecycledSortKey,
};
use gf_contracts::{ErrorCode, FileKind, path_text};
use gf_matcher::{Name, Query};
use gf_runtime::Result;
use serde_json::{Value, json};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Items of the largest page.
const PAGE: usize = 200;

/// What this computer knows about its drives. Tests have their own.
pub trait Drives: Send + Sync {
    /// Drives that can have a recycle bin, in the order of their letters.
    fn roots(&self) -> Vec<PathBuf>;
    fn settings(&self, root: &Path) -> Settings;
}

pub struct Bins {
    drives: Box<dyn Drives>,
    watch: Watch,
    known: Mutex<HashMap<PathBuf, Known>>,
    view: Mutex<Option<Arc<View>>>,
}

/// The bin of one drive when it was read last.
struct Known {
    contents: Contents,
    stamp: Stamp,
    /// Changes that had been reported.
    changes: Option<u64>,
}

impl Bins {
    pub fn new(drives: Box<dyn Drives>) -> Self {
        Self {
            drives,
            watch: Watch::default(),
            known: Mutex::default(),
            view: Mutex::default(),
        }
    }

    /// Nothing is watched any more, and nobody is told.
    pub fn stop(&self) {
        self.watch.stop();
    }

    /// The bins of all drives. From now on `tell` hears of changes.
    pub fn all(
        &self,
        check: Check<'_>,
        tell: impl Fn(RecycleBinChanged) + Send + 'static,
    ) -> Result<RecycleBins> {
        let roots = self.drives.roots();
        self.watch.start(&roots, tell);
        let mut bins = vec![];
        for (root, items) in self.read(&roots, false, check)? {
            let settings = self.drives.settings(&root);
            bins.push(RecycleBin {
                drive: shown(&root),
                enabled: settings.enabled,
                items: count(items.len()),
                bytes: items.iter().map(|item| item.size as f64).sum(),
                capacity: settings.capacity.map(|bytes| bytes as f64),
            });
        }
        Ok(RecycleBins { bins })
    }

    /// One page of what meets the conditions. From now on `tell` hears of changes.
    pub fn page(
        &self,
        query: &RecycledQuery,
        check: Check<'_>,
        tell: impl Fn(RecycleBinChanged) + Send + 'static,
    ) -> Result<RecycledItems> {
        let after = query.after.as_deref().map(cursor).transpose()?;
        let roots = self.drives.roots();
        let wanted = choose(&roots, &query.scope)?;
        self.watch.start(&roots, tell);
        // Later pages belong to what the first one showed.
        let found = self.read(&wanted, after.is_some(), check)?;
        let found = found.into_iter().map(|(_, items)| items).collect();
        let view = self.view(query, found, check)?;
        let start = after.map_or(0, |last| {
            let last = view.key(&last, &mut Order::new(query.collation));
            let before = |row: &Row| view.compare(&row.key, &last) != Ordering::Greater;
            view.rows.partition_point(before)
        });
        let limit = PAGE.min(query.limit as usize);
        let end = view.rows.len().min(start + limit);
        let page: Vec<&Recycled> = view.rows[start..end]
            .iter()
            .map(|row| view.item(row))
            .collect();
        let more = end < view.rows.len();
        let mut look = Look::default();
        Ok(RecycledItems {
            next: page.last().filter(|_| more).map(|item| place_after(item)),
            items: page.into_iter().map(|item| look.describe(item)).collect(),
            total_items: count(view.rows.len()),
            total_bytes: view.bytes,
            kinds: view.kinds.clone(),
        })
    }

    /// Contents of the bins of some drives. Those that did not change since are not read again,
    /// and with `old` neither are the others.
    fn read(
        &self,
        roots: &[PathBuf],
        old: bool,
        check: Check<'_>,
    ) -> Result<Vec<(PathBuf, Arc<Vec<Recycled>>)>> {
        let mut known = lock(&self.known);
        let mut found = vec![];
        for root in roots {
            let before = known.get(root);
            if let Some(known) = before.filter(|_| old) {
                found.push((root.clone(), known.contents.items.clone()));
                continue;
            }
            // Before reading, so that what changes meanwhile is found the next time.
            let (stamp, changes) = (records::stamp(root), self.watch.changes(root));
            let same = |known: &&Known| {
                changes.is_some() && known.changes == changes && known.stamp == stamp
            };
            let contents = match before.filter(same) {
                Some(known) => known.contents.clone(),
                None => {
                    let nothing = Contents::default();
                    let before = before.map_or(&nothing, |known| &known.contents);
                    let contents = records::read(root, before, check)?;
                    let new = Known {
                        contents: contents.clone(),
                        stamp,
                        changes,
                    };
                    known.insert(root.clone(), new);
                    contents
                }
            };
            found.push((root.clone(), contents.items));
        }
        Ok(found)
    }

    /// The last view, when it is the same one.
    fn view(
        &self,
        query: &RecycledQuery,
        found: Vec<Arc<Vec<Recycled>>>,
        check: Check<'_>,
    ) -> Result<Arc<View>> {
        let wanted = Conditions::of(query);
        let same = |view: &&Arc<View>| {
            view.wanted == wanted
                && view.found.len() == found.len()
                && view
                    .found
                    .iter()
                    .zip(&found)
                    .all(|(a, b)| Arc::ptr_eq(a, b))
        };
        if let Some(view) = lock(&self.view).as_ref().filter(same) {
            return Ok(view.clone());
        }
        let view = Arc::new(View::new(wanted, found, check)?);
        *lock(&self.view) = Some(view.clone());
        Ok(view)
    }
}

/// The drives that are meant, out of all that can have a bin.
pub fn choose(roots: &[PathBuf], scope: &RecycleScope) -> Result<Vec<PathBuf>> {
    let RecycleScope::Drive { drive } = scope else {
        return Ok(roots.to_vec());
    };
    // A drive is only meant when the text is the one that the user was shown.
    let is = |root: &&PathBuf| shown(root) == *drive;
    let missing = || gf_contracts::ErrorInfo::new(ErrorCode::NotFound).at(&**drive);
    let root = roots.iter().find(is).ok_or_else(missing)?;
    Ok(vec![root.clone()])
}

/// The part of a query that all its pages have in common, besides the drives.
#[derive(PartialEq)]
struct Conditions {
    sort: RecycledSortKey,
    descending: bool,
    collation: ChineseCollation,
    filter: String,
    kinds: Vec<FileKind>,
    after: Option<i64>,
    before: Option<i64>,
}

impl Conditions {
    fn of(query: &RecycledQuery) -> Self {
        Self {
            sort: query.sort,
            descending: query.descending,
            collation: query.collation,
            filter: query.filter.clone(),
            kinds: query.kinds.clone(),
            after: query.deleted_after_ms,
            before: query.deleted_before_ms,
        }
    }
}

/// What meets the conditions, in order.
struct View {
    wanted: Conditions,
    found: Vec<Arc<Vec<Recycled>>>,
    rows: Vec<Row>,
    bytes: f64,
    kinds: Vec<RecycledKind>,
}

struct Row {
    /// Position of its drive and its own one there.
    at: (usize, usize),
    key: Key,
}

/// Items that are equal are ordered by their names, and at last by their places.
struct Key {
    first: Vec<u8>,
    then: Vec<u8>,
    place: PathBuf,
}

impl View {
    fn new(wanted: Conditions, found: Vec<Arc<Vec<Recycled>>>, check: Check<'_>) -> Result<Self> {
        let query = Some(Query::new(&wanted.filter)).filter(|query| !query.is_empty());
        let mut name = Name::default();
        let mut order = Order::new(wanted.collation);
        let mut kinds: Vec<RecycledKind> = vec![];
        let mut view = Self {
            wanted,
            found,
            rows: vec![],
            bytes: 0.0,
            kinds: vec![],
        };
        for (drive, items) in view.found.clone().iter().enumerate() {
            for (number, item) in items.iter().enumerate() {
                if number % 256 == 0 {
                    check()?;
                }
                let deleted = since_1970(item.deleted);
                let in_time = view.wanted.after.is_none_or(|after| deleted >= after)
                    && view.wanted.before.is_none_or(|before| deleted < before);
                let named = in_time
                    && query.as_ref().is_none_or(|query| {
                        name.set(&name_of(item));
                        query.find(&name).is_some()
                    });
                if !named {
                    continue;
                }
                let kind = kind_of(item);
                match kinds.iter_mut().find(|known| known.kind == kind) {
                    Some(known) => known.items += 1,
                    None => kinds.push(RecycledKind { kind, items: 1 }),
                }
                if view.wanted.kinds.is_empty() || view.wanted.kinds.contains(&kind) {
                    view.bytes += item.size as f64;
                    let key = view.key(item, &mut order);
                    let at = (drive, number);
                    view.rows.push(Row { at, key });
                }
            }
        }
        check()?;
        let mut rows = std::mem::take(&mut view.rows);
        rows.sort_unstable_by(|a, b| view.compare(&a.key, &b.key));
        view.rows = rows;
        kinds.sort_by_key(|known| place_of(known.kind));
        view.kinds = kinds;
        Ok(view)
    }

    fn item(&self, row: &Row) -> &Recycled {
        &self.found[row.at.0][row.at.1]
    }

    fn key(&self, item: &Recycled, order: &mut Order) -> Key {
        let mut name = || order.key(name_of(item).as_ref());
        let (first, then) = match self.wanted.sort {
            RecycledSortKey::Name => (name(), vec![]),
            RecycledSortKey::OriginalPath => (order.key(shown(&item.original).as_ref()), vec![]),
            // Before 1601 nothing was deleted.
            RecycledSortKey::Deleted => (item.deleted.max(0).to_be_bytes().into(), vec![]),
            RecycledSortKey::Kind => (vec![place_of(kind_of(item))], name()),
            RecycledSortKey::Size => (item.size.to_be_bytes().into(), name()),
        };
        Key {
            first,
            then,
            place: item.place.clone(),
        }
    }

    fn compare(&self, a: &Key, b: &Key) -> Ordering {
        let first = a.first.cmp(&b.first);
        let first = if self.wanted.descending {
            first.reverse()
        } else {
            first
        };
        first
            .then_with(|| a.then.cmp(&b.then))
            .then_with(|| a.place.cmp(&b.place))
    }
}

/// Everything that the order can depend on, so that the next page is found also when this item
/// is gone by then.
fn place_after(item: &Recycled) -> String {
    json!([
        shown(&item.place),
        shown(&item.original),
        item.folder,
        item.size,
        item.deleted
    ])
    .to_string()
}

fn cursor(text: &str) -> Result<Recycled> {
    let read = || {
        let value: Value = serde_json::from_str(text).ok()?;
        let path = |number: usize| from_text(value.get(number)?.as_str()?).ok();
        Some(Recycled {
            place: path(0)?,
            original: path(1)?,
            folder: value.get(2)?.as_bool()?,
            size: value.get(3)?.as_u64()?,
            deleted: value.get(4)?.as_i64()?,
        })
    };
    read().ok_or_else(|| ErrorCode::InvalidRequest.into())
}

fn name_of(item: &Recycled) -> String {
    let name = item.original.file_name();
    name.map_or_else(|| shown(&item.original), path_text)
}

fn kind_of(item: &Recycled) -> FileKind {
    if item.folder {
        return FileKind::Folder;
    }
    let extension = item.original.extension().and_then(|e| e.to_str());
    extension.map_or(FileKind::Other, FileKind::of_extension)
}

/// The order of the kinds in the listing of a folder.
fn place_of(kind: FileKind) -> u8 {
    match kind {
        FileKind::Folder => 0,
        FileKind::Document => 1,
        FileKind::Pdf => 2,
        FileKind::Spreadsheet => 3,
        FileKind::Presentation => 4,
        FileKind::Text => 5,
        FileKind::Image => 6,
        FileKind::Design => 7,
        FileKind::Audio => 8,
        FileKind::Video => 9,
        FileKind::Archive => 10,
        FileKind::Code => 11,
        FileKind::Font => 12,
        FileKind::Application => 13,
        FileKind::Shortcut => 14,
        FileKind::Other => 15,
    }
}

/// Looks at the former places of the items of one page, which are often in the same folder.
#[derive(Default)]
struct Look(HashMap<PathBuf, bool>);

impl Look {
    fn describe(&mut self, item: &Recycled) -> RecycledItem {
        #[cfg(windows)]
        let _quiet = crate::com::Quiet::new();
        let folder = item.original.parent().unwrap_or(&item.original);
        let there = match self.0.get(folder) {
            Some(there) => *there,
            None => {
                let there = folder.is_dir();
                self.0.insert(folder.to_owned(), there);
                there
            }
        };
        let taken = |path: &Path| {
            let found = std::fs::symlink_metadata(path);
            !found.is_err_and(|e| e.kind() == ErrorKind::NotFound)
        };
        RecycledItem {
            id: shown(&item.place),
            name: name_of(item),
            original_path: shown(&item.original),
            kind: kind_of(item),
            size: Some(item.size as f64),
            deleted_ms: since_1970(item.deleted),
            original_folder_exists: there,
            name_taken: there && taken(&item.original),
        }
    }
}

fn count(items: usize) -> u32 {
    u32::try_from(items).unwrap_or(u32::MAX)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
