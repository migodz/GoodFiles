//! Contents of one folder, kept in columns.

use crate::changes::Renames;
use crate::read;
use crate::sort::{self, lower_case};
use gf_contracts::FileKind;
use gf_contracts::browse::ChineseCollation;
use gf_contracts::listing::{EntryRow, attributes};
use gf_matcher::Fingerprint;
use gf_runtime::CancelToken;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::ops::Range;

/// An entry is a position in the columns. Its number, which the interface knows it by, stays
/// with the item when the folder is read again or the item is renamed, and no other item ever
/// has it. Items that are gone keep their entries for a while, because many come back: programs
/// delete a file to write a new one. When there are too many of them the others move up.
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
    /// What the file system knows the items by whatever their names are, or [`NO_FILE`].
    file: Vec<u64>,
    /// Numbers of the entries, in ascending order. Empty as long as they are the positions.
    numbers: Vec<u32>,
    /// Numbers that were given out so far.
    given: u32,
    /// Number of items in the folder.
    live: usize,
    /// Units of `text` that no entry refers to any more.
    unused: usize,
    by_name: Option<ByName>,
    /// See [`Folder::extension_place`].
    by_extension: Option<Vec<u32>>,
    /// See [`Folder::fingerprint`]. Empty until they are needed.
    fingerprints: Vec<Fingerprint>,
}

#[derive(Clone, Copy, Default)]
struct Name {
    start: u32,
    len: u16,
    extension: u16,
}

/// Entries in the order of their names.
struct ByName {
    collation: ChineseCollation,
    order: Vec<u32>,
    /// Entries that are not in their place in `order` yet, some of them twice.
    changed: Vec<u32>,
}

/// Entries by their names.
type Index<'a> = HashMap<&'a [u16], usize>;

/// What [`Folder::update`] changed.
#[derive(Debug, Default, PartialEq)]
pub struct Updated {
    /// Entries that are new or look different now, in ascending order.
    pub entries: Vec<u32>,
    pub removed: bool,
    /// Other entries are at other positions than before.
    pub moved: bool,
}

/// The item was gone when the folder was last read.
const GONE: u32 = 1 << 31;
const NO_SIZE: u64 = u64::MAX;
const NO_TIME: i64 = i64::MIN;
pub const NO_FILE: u64 = 0;
/// Only an empty name has this one. For all others it is not known yet.
const NO_FINGERPRINT: Fingerprint = Fingerprint(0);
/// Entries of items that are gone, before those in a small folder make room.
const GONE_KEPT: usize = 4096;

impl Folder {
    /// Adds an item whose name is not in the folder yet.
    pub fn push(&mut self, row: &EntryRow<'_>, file: u64) -> u32 {
        let entry = self.names.len();
        if !self.numbers.is_empty() || entry != self.given as usize {
            self.numbers.push(self.given);
        }
        self.given += 1;
        self.names.push(Name::default());
        self.size.push(NO_SIZE);
        self.modified.push(NO_TIME);
        self.created.push(NO_TIME);
        self.attributes.push(GONE);
        self.kind.push(FileKind::Other);
        self.file.push(file);
        if !self.fingerprints.is_empty() {
            self.fingerprints.push(NO_FINGERPRINT);
        }
        self.set_name(entry, row);
        self.set(entry, row);
        entry as u32
    }

    /// Adds the items of another part of the same folder.
    pub fn append(&mut self, part: Self) {
        if self.is_new() {
            *self = part;
        } else {
            for entry in part.entries() {
                self.push(&part.row(entry), part.file[entry]);
            }
        }
    }

    fn set_name(&mut self, entry: usize, row: &EntryRow<'_>) {
        self.unused += usize::from(self.names[entry].len);
        self.names[entry] = Name {
            start: self.text.len() as u32,
            len: row.name.len() as u16,
            extension: row.extension_len,
        };
        self.text.extend_from_slice(row.name);
        self.by_extension = None;
        if let Some(fingerprint) = self.fingerprints.get_mut(entry) {
            *fingerprint = NO_FINGERPRINT;
        }
        self.move_in_order(entry);
    }

    /// Everything but the name.
    fn set(&mut self, entry: usize, row: &EntryRow<'_>) {
        if !self.exists(entry) {
            self.live += 1;
            self.move_in_order(entry);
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

    fn move_in_order(&mut self, entry: usize) {
        if let Some(by_name) = &mut self.by_name {
            by_name.changed.push(entry as u32);
        }
    }

    /// Takes over what was found on the disk. Items keep their entries when their names are
    /// known, when `renames` tells about them, or when they are the same files with other
    /// names. With `asked`, only these names were looked at.
    pub fn update(
        &mut self,
        found: &Self,
        renames: &Renames,
        asked: Option<&HashSet<Vec<u16>>>,
    ) -> Updated {
        let mut updated = Updated {
            moved: self.make_room(),
            ..Updated::default()
        };
        let index: Index = (found.entries())
            .map(|place| (found.units(place), place))
            .collect();
        // For every item found the entry that it has here.
        let mut known: Vec<Option<usize>> = vec![None; found.names.len()];
        let (renamed, replaced) = self.renamed(renames, &index);
        for entry in replaced {
            updated.removed |= self.remove(entry);
            self.lose_name(entry);
        }
        for (&place, &entry) in &renamed {
            known[place] = Some(entry);
        }
        let renamed: HashSet<usize> = renamed.into_values().collect();
        let lengths = asked.map(|asked| {
            let asked = asked.iter().map(Vec::as_slice);
            Lengths::of(asked.chain(index.keys().copied()))
        });
        let (mut missing, mut back) = (vec![], vec![]);
        for entry in self.entries() {
            let name = self.names[entry];
            if name.len == 0
                || lengths
                    .as_ref()
                    .is_some_and(|lengths| !lengths.has(name.len))
                || renamed.contains(&entry)
            {
                continue;
            }
            let name = self.units(entry);
            match index.get(name) {
                Some(&place) if known[place].is_some() => {
                    updated.removed |= self.remove(entry);
                    self.lose_name(entry);
                }
                Some(&place) if self.exists(entry) => known[place] = Some(entry),
                Some(&place) => back.push((entry, place)),
                None if self.exists(entry) && asked.is_none_or(|asked| asked.contains(name)) => {
                    missing.push(entry);
                }
                None => {}
            }
        }
        self.recognise(&mut missing, found, &mut known);
        for (entry, place) in back {
            if known[place].is_none() {
                known[place] = Some(entry);
            } else {
                self.lose_name(entry);
            }
        }
        for entry in missing {
            updated.removed |= self.remove(entry);
        }
        for (place, entry) in known.into_iter().enumerate() {
            let (row, file) = (found.row(place), found.file[place]);
            let Some(entry) = entry else {
                updated.entries.push(self.push(&row, file));
                continue;
            };
            // It is not told when single items are looked at.
            if file != NO_FILE || self.created_ms(entry) != row.created_ms {
                self.file[entry] = file;
            }
            if self.exists(entry) && self.row(entry) == row {
                continue;
            }
            if self.units(entry) != row.name {
                self.set_name(entry, &row);
            }
            self.set(entry, &row);
            updated.entries.push(entry as u32);
        }
        self.tidy();
        updated.entries.sort_unstable();
        updated
    }

    /// Finds out which of the missing items have another name now, although nobody told: the
    /// same files, and names that differ only in letter case, because two of these cannot be in
    /// one folder. Enters them in `known` and leaves the others in `missing`.
    fn recognise(&self, missing: &mut Vec<usize>, found: &Self, known: &mut [Option<usize>]) {
        if missing.is_empty() {
            return;
        }
        let lower = |name: &[u16]| -> Vec<u16> { name.iter().map(|&u| lower_case(u)).collect() };
        let mut files = HashMap::new();
        let mut names = HashMap::new();
        for place in found.entries().filter(|&place| known[place].is_none()) {
            files.insert(found.file[place], place);
            names.insert(lower(found.units(place)), place);
        }
        files.remove(&NO_FILE);
        missing.retain(|&entry| {
            // Some file systems give the place of a deleted file to the next one.
            let same = |&place: &usize| {
                let equal = |time: Option<i64>, other| time.is_some() && time == other;
                let folder = |kind: FileKind| kind == FileKind::Folder;
                let created = equal(self.created_ms(entry), found.created_ms(place));
                // Windows gives an item that takes the name of one that has just gone the
                // creation time of that one. NTFS counts in these bits how often it has used a
                // place, so there the next file is not taken for the one before.
                let counted = self.file[entry] >> 48 != 0
                    && equal(self.modified_ms(entry), found.modified_ms(place))
                    && self.size(entry) == found.size(place);
                (created || counted) && folder(self.kind(entry)) == folder(found.kind(place))
            };
            let place = (files.get(&self.file[entry]).copied().filter(same))
                .or_else(|| names.get(&lower(self.units(entry))).copied())
                .filter(|&place| known[place].is_none());
            if let Some(place) = place {
                known[place] = Some(entry);
            }
            place.is_none()
        });
    }

    /// The entries of the items that have another name now, by their entries in `found`, and
    /// those whose items have the entry of another one now.
    fn renamed(&self, renames: &Renames, found: &Index) -> (HashMap<usize, usize>, Vec<usize>) {
        let mut renamed = HashMap::new();
        let mut replaced = vec![];
        if renames.is_empty() {
            return (renamed, replaced);
        }
        let names: HashSet<&[u16]> = renames.iter().map(|(from, _)| from).collect();
        let lengths = Lengths::of(names.iter().copied());
        let mut holders: HashMap<&[u16], usize> = (self.entries())
            .filter(|&entry| lengths.has(self.names[entry].len) && self.exists(entry))
            .filter_map(|entry| Some((*names.get(self.units(entry))?, entry)))
            .collect();
        let mut before: HashMap<usize, &[u16]> = HashMap::new();
        for (from, to) in renames.iter() {
            if let Some(entry) = holders.remove(from) {
                before.insert(entry, from);
                holders.insert(to, entry);
            }
        }
        for (name, entry) in holders {
            if before.contains_key(&entry)
                && let Some(&place) = found.get(name)
            {
                renamed.insert(place, entry);
            }
        }
        // Many programs save by moving the old file away, giving its name to a new one and
        // deleting the old one. For the user this is one file all the time.
        let kept: HashSet<usize> = renamed.values().copied().collect();
        for (entry, name) in before {
            if !kept.contains(&entry)
                && let Some(&place) = found.get(name)
            {
                replaced.extend(renamed.insert(place, entry));
            }
        }
        (renamed, replaced)
    }

    /// The name belongs to another item now.
    fn lose_name(&mut self, entry: usize) {
        self.unused += usize::from(self.names[entry].len);
        self.names[entry] = Name::default();
        // Without a name it has no place among the others, which are found by comparing.
        self.move_in_order(entry);
    }

    /// Whether the item was there until now.
    fn remove(&mut self, entry: usize) -> bool {
        let existed = self.exists(entry);
        if existed {
            self.attributes[entry] |= GONE;
            self.live -= 1;
        }
        existed
    }

    /// Forgets the items that are gone when there are too many, and tells whether it did.
    fn make_room(&mut self) -> bool {
        fn keep<T>(column: &mut Vec<T>, kept: &[bool]) {
            let mut kept = kept.iter();
            column.retain(|_| kept.next() == Some(&true));
        }
        if self.names.len() - self.live <= GONE_KEPT.max(self.live / 2) {
            return false;
        }
        if self.numbers.is_empty() {
            self.numbers = (0..self.given).collect();
        }
        let kept: Vec<bool> = self.entries().map(|entry| self.exists(entry)).collect();
        let forgotten = self.names.iter().zip(&kept).filter(|(_, kept)| !**kept);
        self.unused += forgotten
            .map(|(name, _)| usize::from(name.len))
            .sum::<usize>();
        if let Some(by_name) = &mut self.by_name {
            let positions: Vec<u32> = kept
                .iter()
                .scan(0, |next, &kept| {
                    let position = *next;
                    *next += u32::from(kept);
                    Some(position)
                })
                .collect();
            for entries in [&mut by_name.order, &mut by_name.changed] {
                entries.retain(|&entry| kept[entry as usize]);
                for entry in entries {
                    *entry = positions[*entry as usize];
                }
            }
        }
        if let Some(places) = &mut self.by_extension {
            keep(places, &kept);
        }
        keep(&mut self.names, &kept);
        keep(&mut self.size, &kept);
        keep(&mut self.modified, &kept);
        keep(&mut self.created, &kept);
        keep(&mut self.attributes, &kept);
        keep(&mut self.kind, &kept);
        keep(&mut self.file, &kept);
        keep(&mut self.numbers, &kept);
        keep(&mut self.fingerprints, &kept);
        true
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
        fit(&mut self.file);
        fit(&mut self.numbers);
        fit(&mut self.fingerprints);
    }

    /// Number of items in the folder.
    pub fn len(&self) -> usize {
        self.live
    }

    /// Whether there never was an item.
    pub fn is_new(&self) -> bool {
        self.given == 0
    }

    /// Also of some items that are gone.
    pub fn entries(&self) -> Range<usize> {
        0..self.names.len()
    }

    /// Numbers that were given out so far.
    pub fn given(&self) -> u32 {
        self.given
    }

    pub fn number(&self, entry: u32) -> u32 {
        self.numbers.get(entry as usize).copied().unwrap_or(entry)
    }

    fn entry_of(&self, number: u32) -> Option<usize> {
        if self.numbers.is_empty() {
            Some(number as usize).filter(|entry| self.entries().contains(entry))
        } else {
            self.numbers.binary_search(&number).ok()
        }
    }

    pub fn exists(&self, entry: usize) -> bool {
        self.attributes
            .get(entry)
            .is_some_and(|attributes| attributes & GONE == 0)
    }

    /// The name of the item with this number.
    pub fn name(&self, number: u32) -> Option<OsString> {
        let entry = self.entry_of(number)?;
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

    /// The rows with these numbers, empty ones for items that have been forgotten.
    pub fn rows(&self, numbers: Range<u32>) -> Vec<EntryRow<'_>> {
        let row = |number| match self.entry_of(number) {
            Some(entry) => self.row(entry),
            None => read::row(&[], false),
        };
        numbers.map(row).collect()
    }

    /// Brings [`Folder::names_sorted`] up to date, unless `cancel` is cancelled.
    pub fn sort_names(&mut self, collation: ChineseCollation, cancel: &CancelToken) -> Option<()> {
        // Nothing unfinished stays when it is cancelled.
        let order = match self
            .by_name
            .take()
            .filter(|known| known.collation == collation)
        {
            Some(known) if known.changed.is_empty() => known.order,
            Some(known) => sort::into_order(self, known.order, known.changed, collation, cancel)?,
            None => sort::by_name(self, collation, cancel)?,
        };
        self.by_name = Some(ByName {
            collation,
            order,
            changed: vec![],
        });
        Some(())
    }

    /// Entries in the order of the names. Some of the items can be gone.
    pub fn names_sorted(&self) -> &[u32] {
        self.by_name.as_ref().map_or(&[], |by_name| &by_name.order)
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

    /// Brings [`Folder::fingerprint`] up to date. Not done while a folder is opened, because
    /// most are never filtered.
    pub fn take_fingerprints(&mut self) {
        self.fingerprints.resize(self.names.len(), NO_FINGERPRINT);
        let text = &self.text;
        let take = |name: &mut gf_matcher::Name, (fingerprint, at): (&mut Fingerprint, &Name)| {
            if *fingerprint == NO_FINGERPRINT {
                name.set_wide(&text[at.range()]);
                *fingerprint = name.fingerprint();
            }
        };
        (self.fingerprints.par_iter_mut())
            .zip(&self.names)
            .with_min_len(sort::PARALLEL)
            .for_each_init(Default::default, take);
    }

    /// Tells most names that do not match a text from the others without reading them.
    pub fn fingerprint(&self, entry: usize) -> Fingerprint {
        self.fingerprints[entry]
    }

    pub fn is_hidden(&self, entry: usize) -> bool {
        self.has(entry, attributes::HIDDEN)
    }

    pub fn is_protected(&self, entry: usize) -> bool {
        self.is_hidden(entry) && self.has(entry, attributes::SYSTEM)
    }
}

/// The lengths that some names have. Tells most other names from them at once, because looking
/// up every name of a large folder takes longer than anything else about a single change.
struct Lengths(Vec<bool>);

impl Lengths {
    fn of<'a>(names: impl Iterator<Item = &'a [u16]>) -> Self {
        let mut lengths = vec![];
        for name in names {
            lengths.resize(lengths.len().max(name.len() + 1), false);
            lengths[name.len()] = true;
        }
        Self(lengths)
    }

    fn has(&self, length: u16) -> bool {
        self.0.get(usize::from(length)) == Some(&true)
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
    use crate::changes::Changes;
    use crate::read::row;
    use crate::tests::Random;
    use std::collections::BTreeMap;

    fn folder(names: &[&str]) -> Folder {
        let mut folder = Folder::default();
        for name in names {
            let units: Vec<u16> = name.encode_utf16().collect();
            folder.push(&row(&units, false), NO_FILE);
        }
        folder
    }

    /// Brings them up to date and compares them with those of a folder that was never changed.
    fn check_fingerprints(all: &mut Folder) {
        all.take_fingerprints();
        for entry in all.entries().filter(|&entry| all.exists(entry)) {
            let mut name = gf_matcher::Name::default();
            name.set_wide(all.units(entry));
            assert_eq!(all.fingerprint(entry), name.fingerprint(), "{entry}");
        }
    }

    fn name(folder: &Folder, number: u32) -> Option<String> {
        folder.name(number)?.into_string().ok()
    }

    /// Reads the whole folder without having heard of any change.
    fn update(all: &mut Folder, found: &[&str]) -> Updated {
        all.update(&folder(found), &Renames::default(), None)
    }

    #[test]
    fn an_item_that_comes_back_has_its_number_again() {
        let mut all = folder(&["a", "b", "c"]);
        update(&mut all, &["c", "a"]);
        assert_eq!((all.len(), name(&all, 1)), (2, None));
        update(&mut all, &["d", "b", "a"]);
        assert_eq!(all.len(), 3);
        let names: Vec<_> = (0..5).map(|number| name(&all, number)).collect();
        let expected = [Some("a"), Some("b"), None, Some("d"), None];
        assert_eq!(names, expected.map(|name| name.map(str::to_owned)));
        all.sort_names(ChineseCollation::Pinyin, &CancelToken::new());
        assert_eq!(all.names_sorted(), [0, 1, 3]);
    }

    /// Renames in the order given, then looks at the names concerned. Returns all names.
    fn after(all: &mut Folder, renames: &[(&str, &str)], found: &[&str]) -> Vec<Option<String>> {
        let units = |name: &str| -> Vec<u16> { name.encode_utf16().collect() };
        let mut changes = Changes::default();
        for (from, to) in renames {
            changes.rename(&units(from), &units(to));
        }
        all.update(&folder(found), &changes.renames, Some(&changes.names));
        all.entries().map(|entry| name(all, entry as u32)).collect()
    }

    fn some<const N: usize>(names: [&str; N]) -> [Option<String>; N] {
        names.map(|name| (!name.is_empty()).then(|| name.to_owned()))
    }

    #[test]
    fn an_item_keeps_its_number_when_it_is_renamed() {
        let mut all = folder(&["a", "b", "c"]);
        let chain = after(&mut all, &[("a", "x"), ("x", "y")], &["y"]);
        assert_eq!(chain, some(["y", "b", "c"]));
        let exchange = [("b", "t"), ("c", "b"), ("t", "c")];
        assert_eq!(
            after(&mut all, &exchange, &["b", "c"]),
            some(["y", "c", "b"])
        );
        // Onto a name that another item had until now, and later that one again.
        assert_eq!(after(&mut all, &[("y", "b")], &["b"]), some(["b", "c", ""]));
        assert_eq!(all.len(), 2);
        let again = after(&mut all, &[("b", "y")], &["b", "y"]);
        assert_eq!(again, some(["y", "c", "", "b"]));
        // The renamed item is already gone.
        let gone = after(&mut all, &[("y", "z")], &[]);
        assert_eq!(gone, some(["", "c", "", "b"]));
        all.sort_names(ChineseCollation::Pinyin, &CancelToken::new());
        assert_eq!(all.names_sorted(), [3, 1]);
    }

    #[test]
    fn a_file_that_a_program_saves_anew_keeps_its_number() {
        // The old file moves away and is deleted; the new one was seen before or not.
        let saved = [("报告.docx", "~1.tmp"), ("~2.tmp", "报告.docx")];
        let mut all = folder(&["报告.docx", "b"]);
        assert_eq!(
            after(&mut all, &saved, &["报告.docx"]),
            some(["报告.docx", "b"])
        );
        let mut all = folder(&["报告.docx", "~2.tmp"]);
        assert_eq!(
            after(&mut all, &saved, &["报告.docx"]),
            some(["报告.docx", ""])
        );
        // The new file replaces the old one directly.
        let mut all = folder(&["报告.docx"]);
        assert_eq!(
            after(&mut all, &saved[1..], &["报告.docx"]),
            some(["报告.docx"])
        );
    }

    #[test]
    fn a_number_does_not_pass_to_another_item_while_its_own_is_there() {
        // Two files exchange their names, and one of them is saved anew.
        let mut all = folder(&["a", "b"]);
        let exchange = [("a", "t"), ("b", "a"), ("t", "b")];
        let saved = [exchange[0], exchange[1], exchange[2], ("b", "old")];
        assert_eq!(after(&mut all, &saved, &["a", "b"]), some(["b", "a"]));
        // One takes the place of another, and a new one has its former name.
        let mut all = folder(&["a", "b"]);
        let moved = [("a", "old"), ("b", "a")];
        assert_eq!(after(&mut all, &moved, &["a", "b"]), some(["a", "", "b"]));
    }

    #[test]
    fn only_items_that_differ_are_reported() {
        let mut all = folder(&["a", "b", "c", "d"]);
        let units = |name: &str| -> Vec<u16> { name.encode_utf16().collect() };
        let mut found = folder(&["c"]);
        let same = all.update(&found, &Renames::default(), Some(&[units("c")].into()));
        assert_eq!(same, Updated::default());
        found.size[0] = 7;
        found.push(&row(&units("e"), false), NO_FILE);
        let asked = ["b", "c", "e"].map(units).into();
        let updated = all.update(&found, &Renames::default(), Some(&asked));
        assert_eq!((updated.entries, updated.removed), (vec![2, 4], true));
        assert_eq!((all.len(), all.size(2)), (4, Some(7)));
    }

    #[test]
    fn a_folder_with_the_name_of_a_file_has_no_extension() {
        let units = |name: &str| -> Vec<u16> { name.encode_utf16().collect() };
        let found = |items: [(&str, bool); 3]| {
            let mut folder = Folder::default();
            for (name, is_folder) in items {
                folder.push(&row(&units(name), is_folder), NO_FILE);
            }
            folder
        };
        let mut all = found([("a.txt", false), ("b.zip", true), ("c.doc", false)]);
        all.sort_extensions();
        let exchanged = found([("a.txt", true), ("b.zip", false), ("c.doc", false)]);
        all.update(&exchanged, &Renames::default(), None);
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
        update(&mut all, &["a", "c"]);
        assert_eq!(sort(&mut all), [0, 2]);
        update(&mut all, &["c", "b", "a"]);
        assert_eq!(sort(&mut all), [0, 1, 2]);
    }

    #[test]
    fn a_large_folder_takes_less_than_100_bytes_for_each_item() {
        let mut all = Folder::default();
        for i in 0..100_000 {
            let name: Vec<u16> = format!("秋季画册_final {i}.docx").encode_utf16().collect();
            all.push(&row(&name, false), i);
        }
        all.shrink();
        all.sort_names(ChineseCollation::Pinyin, &CancelToken::new());
        let order = all
            .by_name
            .as_ref()
            .map_or(0, |by_name| by_name.order.capacity());
        let bytes = all.text.capacity() * 2
            + all.names.capacity() * size_of::<Name>()
            + (all.size.capacity() + all.modified.capacity() + all.created.capacity()) * 8
            + all.file.capacity() * 8
            + all.numbers.capacity() * 4
            + (all.attributes.capacity() + order) * 4
            + all.kind.capacity();
        assert!(bytes < 100 * all.len(), "{bytes}");
        // Filtering adds one megabyte at most, also when files follow.
        assert_eq!(all.fingerprints.capacity(), 0);
        all.take_fingerprints();
        let name: Vec<u16> = "new".encode_utf16().collect();
        all.push(&row(&name, false), NO_FILE);
        all.shrink();
        assert!(all.fingerprints.capacity() * size_of::<Fingerprint>() <= 1_000_000);
    }

    fn units(name: &str) -> Vec<u16> {
        name.encode_utf16().collect()
    }

    /// The same names as [`folder`], with what the file system knows the files by and when
    /// they were created.
    fn files(files: &[(&str, u64, i64)]) -> Folder {
        let mut folder = Folder::default();
        for &(name, file, created) in files {
            let units = units(name);
            let mut row = row(&units, false);
            row.created_ms = Some(created);
            folder.push(&row, file);
        }
        folder
    }

    fn names(all: &Folder) -> Vec<Option<String>> {
        (0..all.given).map(|number| name(all, number)).collect()
    }

    #[test]
    fn an_item_is_recognised_without_a_report_about_its_new_name() {
        let whole = |all: &mut Folder, found| all.update(&found, &Renames::default(), None);
        let mut all = files(&[("a", 1, 10), ("b", 2, 20), ("c", 3, 30), ("d", NO_FILE, 40)]);
        // One is renamed, one has another file now, and one was written anew under a new name.
        let found = files(&[("b", 9, 25), ("x", 1, 10), ("y", 3, 31), ("z", NO_FILE, 40)]);
        let updated = whole(&mut all, found);
        assert_eq!(names(&all), some(["x", "b", "", "", "y", "z"]));
        assert_eq!((updated.entries, updated.removed), (vec![0, 1, 4, 5], true));
        // The new file is known from here on, and a folder is not the file it replaces.
        let mut found = files(&[("b2", 9, 25), ("x2", 1, 10)]);
        found.kind[1] = FileKind::Folder;
        whole(&mut all, found);
        assert_eq!(names(&all), some(["", "b2", "", "", "", "", "x2"]));
        all.sort_names(ChineseCollation::Pinyin, &CancelToken::new());
        assert_eq!(all.names_sorted(), [1, 6]);
        // A name that comes back belongs to the item that had it last.
        whole(&mut all, files(&[("x", 9, 25)]));
        whole(&mut all, files(&[]));
        whole(&mut all, files(&[("x", 7, 70)]));
        assert_eq!(names(&all), some(["", "x", "", "", "", "", ""]));
    }

    #[test]
    fn an_item_with_the_creation_time_of_another_one_is_recognised() {
        const NTFS: u64 = 3 << 48;
        let changed = |file: u64, size: u64, modified: Option<i64>| {
            let set = |mut folder: Folder, size, modified: Option<i64>| {
                folder.size[0] = size;
                folder.modified[0] = modified.unwrap_or(NO_TIME);
                folder
            };
            let mut all = set(files(&[("a", file, 10)]), 5, modified);
            let found = set(files(&[("x", file, 20)]), size, modified);
            all.update(&found, &Renames::default(), None);
            names(&all)
        };
        assert_eq!(changed(NTFS | 1, 5, Some(7)), some(["x"]));
        // It can be another file in the same place, or nothing speaks against that.
        assert_eq!(changed(1, 5, Some(7)), some(["", "x"]));
        assert_eq!(changed(NTFS | 1, 6, Some(7)), some(["", "x"]));
        assert_eq!(changed(NTFS | 1, 5, None), some(["", "x"]));
    }

    #[test]
    fn only_a_different_letter_case_is_the_same_item() {
        let mut all = folder(&["İ", "Größe.TXT", "报告.docx"]);
        update(&mut all, &["报告.DOCX", "größe.txt", "i"]);
        let expected = ["", "größe.txt", "报告.DOCX", "i"];
        assert_eq!(names(&all), some(expected));
        // Also when only the new name was looked at.
        let asked = [units("GRÖSSE.txt"), units("GRÖßE.txt"), units("größe.txt")].into();
        let found = folder(&["GRÖßE.txt"]);
        all.update(&found, &Renames::default(), Some(&asked));
        assert_eq!(names(&all), some(["", "GRÖßE.txt", "报告.DOCX", "i"]));
    }

    #[test]
    fn single_changes_leave_the_order_as_if_all_were_sorted_again() {
        const ALL: usize = 2000;
        // Some of these are equal for Windows, so that only the units decide.
        let name = |i: usize| {
            let start = ["a", "A", "é", "e\u{301}", "行", "报告", "10 ", "9 "][i % 8];
            format!("{start}{}", i / 8)
        };
        for collation in [ChineseCollation::Pinyin, ChineseCollation::Stroke] {
            let mut present: Vec<usize> = (0..ALL).collect();
            let found = |present: &[usize]| {
                let names: Vec<String> = present.iter().map(|&i| name(i)).collect();
                folder(&names.iter().map(String::as_str).collect::<Vec<_>>())
            };
            let mut all = found(&present);
            all.sort_names(collation, &CancelToken::new());
            for round in 0..40 {
                // Some go, others come or come back, and one has another name.
                for i in 0..5 {
                    present.swap_remove((round * 131 + i * 977) % present.len());
                }
                let new = (0..2 * ALL).map(|i| (i * 1597 + round) % (2 * ALL));
                let new: Vec<usize> = new.filter(|i| !present.contains(i)).take(5).collect();
                present.extend(new);
                let mut renames = Changes::default();
                let last = present.len() - 1;
                let from = std::mem::replace(&mut present[last], 2 * ALL + round);
                renames.rename(&units(&name(from)), &units(&name(2 * ALL + round)));
                all.update(&found(&present), &renames.renames, None);
                let full = sort::by_name(&all, collation, &CancelToken::new());
                all.sort_names(collation, &CancelToken::new());
                let sorted = all.names_sorted().iter().copied();
                let sorted: Vec<u32> = sorted.filter(|&e| all.exists(e as usize)).collect();
                assert_eq!((all.len(), Some(sorted)), (ALL, full), "{round}");
            }
            all.update(&found(&[5 * ALL]), &Renames::default(), None);
            let cancel = CancelToken::new();
            cancel.cancel();
            assert_eq!(all.sort_names(collation, &cancel), None);
            // Nothing unfinished is taken for the order later.
            all.sort_names(collation, &CancelToken::new());
            assert_eq!(all.names_sorted().last(), Some(&(all.given - 1)));
        }
    }

    /// Names are taken over all the time when programs save files or finish downloads.
    #[test]
    fn random_changes_leave_the_order_as_if_all_were_sorted_again() {
        let mut random = Random(1);
        for round in 0..60 {
            let mut items: BTreeMap<String, u64> =
                (0..200).map(|i| (format!("{i:03}"), i + 1)).collect();
            let some = |items: &BTreeMap<String, u64>, asked: Option<&HashSet<Vec<u16>>>| {
                let asked = |name: &str| asked.is_none_or(|asked| asked.contains(&units(name)));
                let some = items.iter().filter(|(name, _)| asked(name));
                let some: Vec<_> = some.map(|(name, &id)| (&name[..], id, id as i64)).collect();
                files(&some)
            };
            let mut all = some(&items, None);
            for step in 0..30 {
                let mut changes = Changes::default();
                for _ in 0..=random.below(4) {
                    let name = format!("{:03}", random.below(260));
                    changes.touch(&units(&name));
                    match random.below(3) {
                        0 => drop(items.insert(name, 1000 + random.next())),
                        1 => drop(items.remove(&name)),
                        _ => {
                            if let Some(id) = items.remove(&name) {
                                let to = format!("{:03}", random.below(260));
                                changes.rename(&units(&name), &units(&to));
                                items.insert(to, id);
                            }
                        }
                    }
                }
                let asked = (random.below(5) > 0).then_some(&changes.names);
                all.update(&some(&items, asked), &changes.renames, asked);
                all.sort_names(ChineseCollation::Pinyin, &CancelToken::new());
                let sorted = all.names_sorted().iter().map(|&entry| entry as usize);
                let sorted = sorted.filter(|&entry| all.exists(entry));
                let sorted: Vec<_> = sorted.map(|e| os_string(all.units(e))).collect();
                let expected: Vec<OsString> = items.keys().map(Into::into).collect();
                assert_eq!(sorted, expected, "{round} {step}");
                check_fingerprints(&mut all);
            }
        }
    }

    #[test]
    fn items_move_up_with_all_that_is_known_about_them() {
        let names: Vec<String> = (0..5000).map(|i| format!("{i}.tmp")).collect();
        let kept = [("a.txt", 6001, 1), ("b.jpg", 6002, 2)];
        let mut some: Vec<_> = (1..)
            .zip(&names)
            .map(|(i, name)| (&name[..], i, 3))
            .collect();
        some.extend(kept);
        let whole = |all: &mut Folder, found| all.update(&found, &Renames::default(), None);
        let mut all = files(&some);
        check_fingerprints(&mut all);
        whole(&mut all, files(&kept));
        // Also the file, which has another name when they move.
        let renamed = files(&[kept[0], ("c.jpg", 6002, 2)]);
        let updated = whole(&mut all, files(&[kept[0], ("c.jpg", 6002, 2)]));
        assert!(updated.moved && !updated.removed);
        assert_eq!((updated.entries, all.entries()), (vec![1], 0..2));
        assert!((0..2).all(|entry| all.row(entry) == renamed.row(entry)));
        assert_eq!(name(&all, 5001).as_deref(), Some("c.jpg"));
        check_fingerprints(&mut all);
    }

    #[test]
    fn numbers_are_never_used_again_and_forgotten_items_take_no_memory() {
        const EACH: u32 = 1000;
        const ROUNDS: u32 = 50;
        let mut all = folder(&["last", "first"]);
        let mut moved = 0;
        for round in 0..ROUNDS {
            let new: Vec<String> = (0..EACH).map(|i| format!("{round} {i}")).collect();
            let mut found: Vec<&str> = new.iter().map(String::as_str).collect();
            found.extend(["first", "last"]);
            let updated = update(&mut all, &found);
            moved += u32::from(updated.moved);
            let numbers = updated.entries.iter().map(|&entry| all.number(entry));
            // One of those of the round before has the same place, but not its number.
            let first = 2 + round * EACH;
            assert!(numbers.eq(first..first + EACH), "{round}");
            assert_eq!(name(&all, first - 1).is_some(), round == 0);
            assert_eq!(name(&all, first + 7), Some(format!("{round} 7")));
            all.sort_names(ChineseCollation::Pinyin, &CancelToken::new());
            all.sort_extensions();
            let shown: Vec<u32> = all.names_sorted().iter().map(|&e| all.number(e)).collect();
            assert_eq!(shown[EACH as usize..], [1, 0]);
            let sorted = sort::by_name(&all, ChineseCollation::Pinyin, &CancelToken::new());
            assert_eq!(Some(all.names_sorted()), sorted.as_deref());
        }
        assert_eq!(
            (name(&all, 0), name(&all, 1)),
            (Some("last".into()), Some("first".into()))
        );
        let blank = &all.rows(2..3)[0];
        assert_eq!((blank.name, blank.size), (&[][..], None));
        assert!(moved > 5, "{moved}");
        let most = GONE_KEPT + 3 * EACH as usize;
        assert!(all.entries().len() < most && all.numbers.capacity() < 2 * most);
        assert!(
            all.text.capacity() < 2 * 10 * most,
            "{}",
            all.text.capacity()
        );
    }
}
