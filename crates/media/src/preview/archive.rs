//! Contents of archives.
//!
//! 7z, RAR and TAR are read by another module. It gives its entries to [`Listing::add`], and
//! [`super::Format`] says which files are meant.

use crate::text::Stop;
use crate::text::zipped::Archive;
use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8};
use gf_contracts::TimestampMs;
use gf_contracts::media::{ArchiveEntries, ArchiveEntry, Preview};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use zip::read::ZipFileEntry;

/// Files and folders that are kept. The others are only counted.
const MOST_NODES: usize = 1_000_000;
/// Of all names that are kept.
const MOST_BYTES: usize = 128 << 20;
/// Folders within each other. Windows allows fewer.
const DEEPEST: usize = 200;
const MOST_SHOWN: u32 = 200;

/// The archive itself, which contains the others.
const ROOT: u32 = 0;

/// The files and folders of an archive, of whatever format.
pub struct Listing {
    /// Folders come before what they contain.
    nodes: Vec<Node>,
    /// By folder and name.
    places: HashMap<(u32, Box<str>), u32>,
    /// The nodes of each folder together, once all are known.
    order: RefCell<Vec<u32>>,
    /// Folders whose nodes are in the order in which they are shown.
    sorted: RefCell<HashSet<u32>>,
    name_bytes: usize,
    /// Entries that are not kept, and their size.
    more: (u32, f64),
    /// Extracting needs a password.
    pub encrypted: bool,
}

struct Node {
    parent: u32,
    name: Box<str>,
    folder: bool,
    /// Everything inside a folder, once all are known.
    items: u32,
    bytes: f64,
    modified_ms: Option<TimestampMs>,
}

impl Node {
    fn new(parent: u32, name: &str, folder: bool) -> Self {
        Self {
            parent,
            name: name.into(),
            folder,
            items: 0,
            bytes: 0.0,
            modified_ms: None,
        }
    }
}

impl Default for Listing {
    fn default() -> Self {
        Self {
            nodes: vec![Node::new(ROOT, "", true)],
            places: HashMap::new(),
            order: RefCell::default(),
            sorted: RefCell::default(),
            name_bytes: 0,
            more: (0, 0.0),
            encrypted: false,
        }
    }
}

impl Listing {
    /// Adds an entry. Folders that no entry names are added with their contents.
    pub fn add(&mut self, path: &str, folder: bool, size: u64, modified_ms: Option<TimestampMs>) {
        let mut parts = parts_of(path).peekable();
        let mut at = ROOT;
        let mut depth = 0;
        while let Some(part) = parts.next() {
            depth += 1;
            let last = parts.peek().is_none();
            let Some(next) = self
                .child(at, part, folder || !last)
                .filter(|_| depth <= DEEPEST)
            else {
                self.more.0 = self.more.0.saturating_add(1);
                self.more.1 += size as f64;
                return;
            };
            at = next;
        }
        if at == ROOT {
            return;
        }
        if let Some(node) = self.nodes.get_mut(at as usize) {
            // Of two entries with one name, the later one is what extracting leaves.
            node.bytes = if node.folder { 0.0 } else { size as f64 };
            node.modified_ms = modified_ms.or(node.modified_ms);
        }
    }

    /// The file or folder with this name, which is added when it is new.
    fn child(&mut self, parent: u32, name: &str, folder: bool) -> Option<u32> {
        let key = (parent, Box::from(name));
        if let Some(&known) = self.places.get(&key) {
            let node = self.nodes.get_mut(known as usize)?;
            node.folder |= folder;
            return Some(known);
        }
        self.name_bytes += name.len();
        if self.nodes.len() > MOST_NODES || self.name_bytes > MOST_BYTES {
            return None;
        }
        let new = self.nodes.len() as u32;
        self.nodes.push(Node::new(parent, name, folder));
        self.places.insert(key, new);
        Some(new)
    }

    /// Counts what folders contain, after the last entry.
    pub fn finish(mut self) -> Self {
        for index in (1..self.nodes.len()).rev() {
            let node = &self.nodes[index];
            let (parent, items, bytes) = (node.parent, node.items, node.bytes);
            let parent = &mut self.nodes[parent as usize];
            parent.items = parent.items.saturating_add(items).saturating_add(1);
            parent.bytes += bytes;
        }
        let mut order: Vec<u32> = (1..self.nodes.len() as u32).collect();
        order.sort_by_key(|&index| self.nodes[index as usize].parent);
        self.order = RefCell::new(order);
        self
    }

    pub fn show(&self) -> Preview {
        let root = &self.nodes[ROOT as usize];
        Preview::Archive {
            items: root.items.saturating_add(self.more.0),
            bytes: root.bytes + self.more.1,
            encrypted: self.encrypted,
            names_encrypted: false,
        }
    }

    /// Part of the contents of a folder, `None` when there is no such folder.
    pub fn entries(&self, folder: &str, offset: u32, limit: u32) -> Option<ArchiveEntries> {
        let mut at = ROOT;
        let mut path = String::new();
        for part in parts_of(folder) {
            at = *self.places.get(&(at, Box::from(part)))?;
            path.push_str(part);
            path.push('/');
        }
        if !self.nodes.get(at as usize)?.folder {
            return None;
        }
        let mut order = self.order.borrow_mut();
        let parent = |index: &u32| self.nodes[*index as usize].parent;
        let first = order.partition_point(|index| parent(index) < at);
        let end = order.partition_point(|index| parent(index) <= at);
        let inside = &mut order[first..end];
        if self.sorted.borrow_mut().insert(at) {
            let node = |index: &u32| &self.nodes[*index as usize];
            inside.sort_by(|a, b| {
                let (a, b) = (node(a), node(b));
                let folders = b.folder.cmp(&a.folder);
                folders.then_with(|| by_name(&a.name, &b.name))
            });
        }
        let shown = inside.iter().skip(offset as usize);
        let entries = shown.take(limit.min(MOST_SHOWN) as usize).map(|&index| {
            let node = &self.nodes[index as usize];
            ArchiveEntry {
                path: format!("{path}{}", node.name),
                items: node.folder.then_some(node.items),
                bytes: node.bytes,
                modified_ms: node.modified_ms,
            }
        });
        Some(ArchiveEntries {
            entries: entries.collect(),
            total: inside.len() as u32,
        })
    }

    /// In memory, roughly.
    pub fn size(&self) -> usize {
        self.nodes.len() * 150 + self.name_bytes * 2
    }
}

/// Names of the folders and of the file in a path. What would lead out of the folder into which
/// the archive is extracted is left out: `..`, a drive letter, and a separator at the beginning.
fn parts_of(path: &str) -> impl Iterator<Item = &str> {
    let drive = |path: &str| {
        let mut start = path.chars();
        start.next().is_some_and(|c| c.is_ascii_alphabetic()) && start.next() == Some(':')
    };
    let path = path.trim_start_matches(['/', '\\']);
    let path = if drive(path) { &path[2..] } else { path };
    path.split(['/', '\\'])
        .filter(|part| !matches!(*part, "" | "." | ".."))
}

/// Without regard to letter case, and with numbers by their value: `2.jpg` before `10.jpg`.
fn by_name(a: &str, b: &str) -> Ordering {
    let number = |text| {
        let digits = str::bytes(text).take_while(u8::is_ascii_digit).count();
        text.split_at(digits)
    };
    let (mut left, mut right) = (a, b);
    while let (Some(x), Some(y)) = (left.chars().next(), right.chars().next()) {
        let order;
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let ((x, after_x), (y, after_y)) = (number(left), number(right));
            let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
            order = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            (left, right) = (after_x, after_y);
        } else {
            order = x.to_lowercase().cmp(y.to_lowercase());
            (left, right) = (&left[x.len_utf8()..], &right[y.len_utf8()..]);
        }
        if order.is_ne() {
            return order;
        }
    }
    left.len().cmp(&right.len()).then_with(|| a.cmp(b))
}

pub fn read_zip(archive: &Archive, alive: &dyn Fn()) -> Result<Listing, Stop> {
    let encoding = encoding_of_names(archive);
    let mut listing = Listing::default();
    for index in 0..archive.len() {
        if index.is_multiple_of(1024) {
            alive();
        }
        let entry = archive.by_index_data(index)?;
        let raw = entry.name_raw();
        let name = match is_utf8(&entry) || raw.is_ascii() {
            true => String::from_utf8_lossy(raw),
            false => encoding.decode_without_bom_handling(raw).0,
        };
        let folder = name.ends_with(['/', '\\']);
        listing.encrypted |= entry.encrypted();
        listing.add(&name, folder, entry.size(), modified(&entry));
    }
    Ok(listing.finish())
}

/// Most programs for Windows store names in the encoding of the system without saying which.
/// All names together tell more than each of them.
fn encoding_of_names(archive: &Archive) -> &'static Encoding {
    const SAMPLE: usize = 256 << 10;
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let Ok(entry) = archive.by_index_data(index) else {
            continue;
        };
        if !is_utf8(&entry) && !entry.name_raw().is_ascii() {
            names.extend(entry.name_raw());
            names.push(b'\n');
        }
        if names.len() > SAMPLE {
            break;
        }
    }
    if std::str::from_utf8(&names).is_ok() {
        return UTF_8;
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(&names, true);
    detector.guess(None, Utf8Detection::Deny)
}

fn is_utf8(entry: &ZipFileEntry) -> bool {
    const UTF_8_NAMES: u16 = 1 << 11;
    entry.flags().as_u16() & UTF_8_NAMES != 0
}

/// An archive holds the time as the clock of whoever packed the file showed it. It is taken for
/// the clock of this computer, as Windows does.
fn modified(entry: &ZipFileEntry) -> Option<TimestampMs> {
    let time = entry.last_modified()?;
    let days = super::days_from_civil(time.year().into(), time.month(), time.day())?;
    let clock = [time.hour(), time.minute(), time.second()];
    let [hours, minutes, seconds] = clock.map(i64::from);
    let ms = (((days * 24 + hours) * 60 + minutes) * 60 + seconds) * 1000;
    Some(from_local(ms))
}

/// A time of the clock on the wall, given as if it were UTC.
#[cfg(windows)]
fn from_local(ms: TimestampMs) -> TimestampMs {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime,
    };
    // Windows counts in units of 100 ns from the year 1601.
    const EPOCH_MS: i64 = 11_644_473_600_000;
    let ticks = (ms + EPOCH_MS).unsigned_abs() * 10_000;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut local, mut utc) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let mut result = FILETIME::default();
    // SAFETY: All pointers are to values that live until the calls have returned.
    let converted = unsafe {
        FileTimeToSystemTime(&file, &mut local)
            .and_then(|()| TzSpecificLocalTimeToSystemTime(None, &local, &mut utc))
            .and_then(|()| SystemTimeToFileTime(&utc, &mut result))
    };
    let ticks = u64::from(result.dwHighDateTime) << 32 | u64::from(result.dwLowDateTime);
    converted.map_or(ms, |()| (ticks / 10_000).cast_signed() - EPOCH_MS)
}

/// Other systems only run the tests.
#[cfg(not(windows))]
fn from_local(ms: TimestampMs) -> TimestampMs {
    ms
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(listing: &Listing, folder: &str) -> Vec<(String, Option<u32>, f64)> {
        let entries = listing.entries(folder, 0, 200).unwrap().entries;
        let short = |entry: ArchiveEntry| (entry.path, entry.items, entry.bytes);
        entries.into_iter().map(short).collect()
    }

    #[test]
    fn folders_are_shown_with_what_they_contain() {
        let mut listing = Listing::default();
        for (path, folder, size) in [
            ("readme.txt", false, 5),
            ("photos/10.jpg", false, 10),
            ("photos/2.jpg", false, 2),
            ("photos/old/a.jpg", false, 1),
            ("empty/", true, 0),
            ("Photos.zip", false, 7),
        ] {
            listing.add(path, folder, size, None);
        }
        let listing = listing.finish();
        let entry = |path: &str, items, bytes| (path.to_owned(), items, bytes);
        assert_eq!(
            names(&listing, ""),
            [
                entry("empty", Some(0), 0.0),
                entry("photos", Some(4), 13.0),
                entry("Photos.zip", None, 7.0),
                entry("readme.txt", None, 5.0),
            ]
        );
        let photos = [
            entry("photos/old", Some(1), 1.0),
            entry("photos/2.jpg", None, 2.0),
            entry("photos/10.jpg", None, 10.0),
        ];
        assert_eq!(names(&listing, "photos"), photos);
        assert_eq!(names(&listing, "photos/"), photos);
        let part = listing.entries("photos", 1, 1).unwrap();
        assert_eq!(
            (part.entries[0].path.as_str(), part.total),
            ("photos/2.jpg", 3)
        );
        assert!(listing.entries("readme.txt", 0, 10).is_none());
        assert!(listing.entries("nothing", 0, 10).is_none());
        assert!(matches!(
            listing.show(),
            Preview::Archive {
                items: 8,
                bytes: 25.0,
                ..
            }
        ));
    }

    #[test]
    fn no_path_leads_out_of_the_archive() {
        let mut listing = Listing::default();
        for path in [
            "../../Windows/a.dll",
            "C:\\Windows\\b.dll",
            "/etc/./c",
            "c:d.txt",
            "..",
            "\\\\server\\share\\e",
        ] {
            listing.add(path, false, 1, None);
        }
        // What is a file here is a folder there.
        listing.add("d.txt/f", false, 1, None);
        let listing = listing.finish();
        let found = names(&listing, "")
            .into_iter()
            .map(|(name, items, _)| (name, items));
        let expected = [("d.txt", 1), ("etc", 1), ("server", 2), ("Windows", 2)];
        let expected = expected.map(|(name, items)| (name.to_owned(), Some(items)));
        assert_eq!(found.collect::<Vec<_>>(), expected);
        assert_eq!(names(&listing, "Windows").len(), 2);
    }

    #[test]
    fn deep_folders_are_counted_but_not_kept() {
        let mut listing = Listing::default();
        listing.add(&"a/".repeat(30_000), true, 0, None);
        listing.add("b", false, 1, None);
        let listing = listing.finish();
        assert!(listing.nodes.len() <= DEEPEST + 3);
        assert_eq!(names(&listing, "").len(), 2);
    }

    #[test]
    fn numbers_in_names_are_compared_by_their_value() {
        let mut names = ["b10", "B2", "b02", "b", "10", "9", "文件 12", "文件 3"];
        names.sort_by(|a, b| by_name(a, b));
        assert_eq!(
            names,
            ["9", "10", "b", "B2", "b02", "b10", "文件 3", "文件 12"]
        );
    }
}
