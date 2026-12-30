//! Contents of one folder, kept in columns.

use crate::sort;
use gf_contracts::FileKind;
use gf_contracts::browse::ChineseCollation;
use gf_contracts::listing::{EntryRow, attributes};
use gf_runtime::CancelToken;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::ops::Range;

/// The number of an entry is its position; it stays with the name when the folder is read
/// again, so items that are gone keep their place.
///
/// Folders with 100,000 items are common, so an entry owns no memory of its own: its parts are
/// spread over columns, and all names share one buffer.
#[derive(Default)]
pub struct Folder {
    text: Vec<u16>,
    names: Vec<Name>,
    size: Vec<u64>,
    modified: Vec<i64>,
    created: Vec<i64>,
    /// With [`GONE`] beside the attributes of the contract.
    attributes: Vec<u32>,
    kind: Vec<FileKind>,
    /// Number of items in the folder.
    live: usize,
    /// Units of `text` that no entry refers to any more.
    unused: usize,
    by_name: Option<(ChineseCollation, Vec<u32>)>,
    /// See [`Folder::extension_place`].
    by_extension: Option<Vec<u32>>,
}

#[derive(Clone, Copy, Default)]
struct Name {
    start: u32,
    len: u16,
    extension: u16,
}

/// The item was gone when the folder was last read.
const GONE: u32 = 1 << 31;
const NO_SIZE: u64 = u64::MAX;
const NO_TIME: i64 = i64::MIN;

impl Folder {
    /// Adds an item whose name is not in the folder yet.
    pub fn push(&mut self, row: &EntryRow<'_>) -> u32 {
        let entry = self.names.len();
        self.names.push(Name::default());
        self.size.push(NO_SIZE);
        self.modified.push(NO_TIME);
        self.created.push(NO_TIME);
        self.attributes.push(GONE);
        self.kind.push(FileKind::Other);
        self.set_name(entry, row);
        self.set(entry, row);
        entry as u32
    }

    fn set_name(&mut self, entry: usize, row: &EntryRow<'_>) {
        self.unused += usize::from(self.names[entry].len);
        self.names[entry] = Name {
            start: self.text.len() as u32,
            len: row.name.len() as u16,
            extension: row.extension_len,
        };
        self.text.extend_from_slice(row.name);
        self.by_name = None;
        self.by_extension = None;
    }

    /// Everything but the name.
    fn set(&mut self, entry: usize, row: &EntryRow<'_>) {
        if self.attributes[entry] & GONE != 0 {
            self.live += 1;
            self.by_name = None;
        }
        self.size[entry] = row.size.unwrap_or(NO_SIZE);
        self.modified[entry] = row.modified_ms.unwrap_or(NO_TIME);
        self.created[entry] = row.created_ms.unwrap_or(NO_TIME);
        self.attributes[entry] = row.attributes & !GONE;
        self.kind[entry] = row.kind;
        // A folder that takes the name of a file has none.
        if self.names[entry].extension != row.extension_len {
            self.names[entry].extension = row.extension_len;
            self.by_extension = None;
        }
    }

    /// Takes over what a new reading found. Known names keep their numbers.
    pub fn update(&mut self, found: &Self) {
        let known: HashMap<&[u16], usize> = (0..self.names.len())
            .map(|entry| (self.units(entry), entry))
            .collect();
        let numbers: Vec<Option<usize>> = (0..found.names.len())
            .map(|entry| known.get(found.units(entry)).copied())
            .collect();
        drop(known);
        let mut missing = vec![true; self.names.len()];
        for (entry, number) in numbers.into_iter().enumerate() {
            let row = found.row(entry);
            match number {
                Some(number) => {
                    missing[number] = false;
                    self.set(number, &row);
                }
                None => {
                    self.push(&row);
                }
            }
        }
        for entry in (0..missing.len()).filter(|&entry| missing[entry]) {
            self.remove(entry);
        }
        self.tidy();
    }

    fn remove(&mut self, entry: usize) {
        if self.attributes[entry] & GONE == 0 {
            self.attributes[entry] |= GONE;
            self.live -= 1;
        }
    }

    /// Lets go of memory that growing or renaming has left over.
    fn tidy(&mut self) {
        if self.unused > self.text.len() / 2 {
            let mut text = Vec::with_capacity(self.text.len() - self.unused);
            for name in &mut self.names {
                let start = text.len() as u32;
                text.extend_from_slice(&self.text[name.range()]);
                name.start = start;
            }
            self.text = text;
            self.unused = 0;
        }
        self.shrink();
    }

    pub fn shrink(&mut self) {
        fn fit<T>(column: &mut Vec<T>) {
            // A little room stays, so that single new files do not move everything.
            column.shrink_to(column.len() + column.len() / 32);
        }
        fit(&mut self.text);
        fit(&mut self.names);
        fit(&mut self.size);
        fit(&mut self.modified);
        fit(&mut self.created);
        fit(&mut self.attributes);
        fit(&mut self.kind);
    }

    /// Number of items in the folder.
    pub fn len(&self) -> usize {
        self.live
    }

    /// Entry numbers that were given out, also for items that are gone.
    pub fn numbers(&self) -> Range<usize> {
        0..self.names.len()
    }

    pub fn exists(&self, entry: usize) -> bool {
        self.attributes
            .get(entry)
            .is_some_and(|attributes| attributes & GONE == 0)
    }

    pub fn name(&self, entry: u32) -> Option<OsString> {
        let entry = entry as usize;
        self.exists(entry).then(|| os_string(self.units(entry)))
    }

    pub fn units(&self, entry: usize) -> &[u16] {
        &self.text[self.names[entry].range()]
    }

    /// Without the dot, empty when there is none.
    pub fn extension(&self, entry: usize) -> &[u16] {
        let name = self.units(entry);
        let len = usize::from(self.names[entry].extension);
        &name[name.len() - len.saturating_sub(1)..]
    }

    pub fn kind(&self, entry: usize) -> FileKind {
        self.kind[entry]
    }

    pub fn has(&self, entry: usize, attribute: u32) -> bool {
        self.attributes[entry] & attribute != 0
    }

    pub fn size(&self, entry: usize) -> Option<u64> {
        Some(self.size[entry]).filter(|&size| size != NO_SIZE)
    }

    pub fn modified_ms(&self, entry: usize) -> Option<i64> {
        Some(self.modified[entry]).filter(|&time| time != NO_TIME)
    }

    pub fn created_ms(&self, entry: usize) -> Option<i64> {
        Some(self.created[entry]).filter(|&time| time != NO_TIME)
    }

    pub fn row(&self, entry: usize) -> EntryRow<'_> {
        EntryRow {
            name: self.units(entry),
            extension_len: self.names[entry].extension,
            size: self.size(entry),
            modified_ms: self.modified_ms(entry),
            created_ms: self.created_ms(entry),
            attributes: self.attributes[entry] & !GONE,
            kind: self.kind[entry],
        }
    }

    pub fn rows(&self, entries: Range<usize>) -> Vec<EntryRow<'_>> {
        entries.map(|entry| self.row(entry)).collect()
    }

    /// Brings [`Folder::names_sorted`] up to date, unless `cancel` is cancelled.
    pub fn sort_names(&mut self, collation: ChineseCollation, cancel: &CancelToken) -> Option<()> {
        if self.by_name.as_ref().is_none_or(|(of, _)| *of != collation) {
            self.by_name = Some((collation, sort::by_name(self, collation, cancel)?));
        }
        Some(())
    }

    /// Entry numbers in the order of the names. Some of the items can be gone.
    pub fn names_sorted(&self) -> &[u32] {
        self.by_name.as_ref().map_or(&[], |(_, order)| order)
    }

    /// Brings [`Folder::extension_place`] up to date.
    pub fn sort_extensions(&mut self) {
        if self.by_extension.is_none() {
            self.by_extension = Some(sort::by_extension(self));
        }
    }

    /// Place of the extension of an entry among all in the folder.
    pub fn extension_place(&self, entry: usize) -> u32 {
        self.by_extension.as_ref().map_or(0, |places| places[entry])
    }

    pub fn is_hidden(&self, entry: usize) -> bool {
        self.has(entry, attributes::HIDDEN)
    }

    pub fn is_protected(&self, entry: usize) -> bool {
        self.is_hidden(entry) && self.has(entry, attributes::SYSTEM)
    }
}

impl Name {
    fn range(self) -> Range<usize> {
        let start = self.start as usize;
        start..start + usize::from(self.len)
    }
}

#[cfg(windows)]
pub fn os_string(name: &[u16]) -> OsString {
    std::os::windows::ffi::OsStringExt::from_wide(name)
}

#[cfg(not(windows))]
pub fn os_string(name: &[u16]) -> OsString {
    String::from_utf16_lossy(name).into()
}

/// The units of a name, as [`os_string`] takes them.
#[cfg(windows)]
pub fn units(name: &OsStr) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(name).collect()
}

#[cfg(not(windows))]
pub fn units(name: &OsStr) -> Vec<u16> {
    name.to_string_lossy().encode_utf16().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::row;

    fn folder(names: &[&str]) -> Folder {
        let mut folder = Folder::default();
        for name in names {
            let units: Vec<u16> = name.encode_utf16().collect();
            folder.push(&row(&units, false));
        }
        folder
    }

    fn name(folder: &Folder, entry: u32) -> Option<String> {
        folder.name(entry)?.into_string().ok()
    }

    #[test]
    fn an_item_that_comes_back_has_its_number_again() {
        let mut all = folder(&["a", "b", "c"]);
        all.update(&folder(&["c", "a"]));
        assert_eq!((all.len(), name(&all, 1)), (2, None));
        all.update(&folder(&["d", "b", "a"]));
        assert_eq!(all.len(), 3);
        let names: Vec<_> = (0..5).map(|entry| name(&all, entry)).collect();
        let expected = [Some("a"), Some("b"), None, Some("d"), None];
        assert_eq!(names, expected.map(|name| name.map(str::to_owned)));
        all.sort_names(ChineseCollation::Pinyin, &CancelToken::new());
        assert_eq!(all.names_sorted(), [0, 1, 3]);
    }

    #[test]
    fn a_folder_with_the_name_of_a_file_has_no_extension() {
        let units = |name: &str| -> Vec<u16> { name.encode_utf16().collect() };
        let found = |items: [(&str, bool); 3]| {
            let mut folder = Folder::default();
            for (name, is_folder) in items {
                folder.push(&row(&units(name), is_folder));
            }
            folder
        };
        let mut all = found([("a.txt", false), ("b.zip", true), ("c.doc", false)]);
        all.sort_extensions();
        all.update(&found([
            ("a.txt", true),
            ("b.zip", false),
            ("c.doc", false),
        ]));
        assert_eq!([0, 1].map(|entry| all.row(entry).extension_len), [0, 4]);
        // Neither does the order of the extensions stay as it was.
        all.sort_extensions();
        let places = [0, 1, 2].map(|entry| all.extension_place(entry));
        assert_eq!(places, [0, 2, 1]);
    }

    #[test]
    fn an_item_that_comes_back_alone_has_its_place_again() {
        let mut all = folder(&["a", "b", "c"]);
        let sort = |all: &mut Folder| {
            all.sort_names(ChineseCollation::Pinyin, &CancelToken::new());
            let sorted = all.names_sorted().iter().copied();
            let sorted: Vec<u32> = sorted.filter(|&e| all.exists(e as usize)).collect();
            sorted
        };
        all.update(&folder(&["a", "c"]));
        assert_eq!(sort(&mut all), [0, 2]);
        all.update(&folder(&["c", "b", "a"]));
        assert_eq!(sort(&mut all), [0, 1, 2]);
    }

    #[test]
    fn a_large_folder_takes_less_than_100_bytes_for_each_item() {
        let mut all = Folder::default();
        for i in 0..100_000 {
            let name: Vec<u16> = format!("秋季画册_final {i}.docx").encode_utf16().collect();
            all.push(&row(&name, false));
        }
        all.shrink();
        all.sort_names(ChineseCollation::Pinyin, &CancelToken::new());
        let order = all
            .by_name
            .as_ref()
            .map_or(0, |(_, order)| order.capacity());
        let bytes = all.text.capacity() * 2
            + all.names.capacity() * size_of::<Name>()
            + (all.size.capacity() + all.modified.capacity() + all.created.capacity()) * 8
            + (all.attributes.capacity() + order) * 4
            + all.kind.capacity();
        assert!(bytes < 100 * all.len(), "{bytes}");
    }
}
