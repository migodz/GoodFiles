use gf_contracts::FileKind;
use gf_contracts::browse::{SortKey, ViewSpec};
use gf_contracts::listing::{EntryRow, attributes};
use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Contents of one folder, in the order the file system gave them.
pub struct Folder {
    entries: Vec<Entry>,
}

struct Entry {
    name: OsString,
    wide: Vec<u16>,
    /// Name in lower case, for sorting and filtering.
    sort_name: String,
    extension_len: u16,
    kind: FileKind,
    size: Option<u64>,
    modified_ms: Option<i64>,
    created_ms: Option<i64>,
    attributes: u32,
}

impl Folder {
    pub fn read(path: &Path) -> std::io::Result<Self> {
        let entries = std::fs::read_dir(path)?
            // An entry that disappears while it is read is left out.
            .filter_map(|entry| Entry::new(&entry.ok()?))
            .collect();
        Ok(Self { entries })
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn name(&self, entry: u32) -> Option<&OsStr> {
        self.entries.get(entry as usize).map(|e| e.name.as_os_str())
    }

    pub fn rows(&self) -> Vec<EntryRow<'_>> {
        self.entries.iter().map(Entry::row).collect()
    }

    /// Numbers of the entries to show, in display order.
    pub fn order(&self, view: &ViewSpec) -> Vec<u32> {
        let filter = view.filter.to_lowercase();
        let mut order: Vec<u32> = (0..self.entries.len() as u32)
            .filter(|&i| {
                let entry = &self.entries[i as usize];
                (view.show_hidden || entry.attributes & attributes::HIDDEN == 0)
                    && entry.sort_name.contains(&filter)
            })
            .collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&self.entries[a as usize], &self.entries[b as usize]);
            let folder = |e: &Entry| e.kind == FileKind::Folder;
            let groups = if view.folders_first {
                folder(b).cmp(&folder(a))
            } else {
                Ordering::Equal
            };
            let by_key = a.compare(b, view.sort);
            let by_key = if view.descending {
                by_key.reverse()
            } else {
                by_key
            };
            groups
                .then(by_key)
                .then_with(|| a.sort_name.cmp(&b.sort_name))
        });
        order
    }
}

impl Entry {
    fn new(entry: &std::fs::DirEntry) -> Option<Self> {
        let metadata = entry.metadata().ok()?;
        let name = entry.file_name();
        let text = name.to_string_lossy();
        let extension = if metadata.is_dir() {
            None
        } else {
            Path::new(&*text).extension().and_then(OsStr::to_str)
        };
        Some(Self {
            wide: wide(&name),
            sort_name: text.to_lowercase(),
            // The dot belongs to the extension.
            extension_len: extension.map_or(0, |e| e.encode_utf16().count() as u16 + 1),
            kind: if metadata.is_dir() {
                FileKind::Folder
            } else {
                extension.map_or(FileKind::Other, FileKind::of_extension)
            },
            size: metadata.is_file().then_some(metadata.len()),
            modified_ms: metadata.modified().ok().and_then(milliseconds),
            created_ms: metadata.created().ok().and_then(milliseconds),
            attributes: attributes_of(&metadata, &text),
            name: name.clone(),
        })
    }

    fn row(&self) -> EntryRow<'_> {
        EntryRow {
            name: &self.wide,
            extension_len: self.extension_len,
            size: self.size,
            modified_ms: self.modified_ms,
            created_ms: self.created_ms,
            attributes: self.attributes,
            kind: self.kind,
        }
    }

    fn compare(&self, other: &Self, key: SortKey) -> Ordering {
        match key {
            SortKey::Name | SortKey::Tag => self.sort_name.cmp(&other.sort_name),
            SortKey::Modified => self.modified_ms.cmp(&other.modified_ms),
            SortKey::Created => self.created_ms.cmp(&other.created_ms),
            SortKey::Size => self.size.cmp(&other.size),
            SortKey::Kind => (self.kind as u8).cmp(&(other.kind as u8)),
        }
    }
}

fn milliseconds(time: SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).ok(),
        Err(before) => i64::try_from(before.duration().as_millis())
            .ok()
            .map(|ms| -ms),
    }
}

#[cfg(windows)]
fn wide(name: &OsStr) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(name).collect()
}

#[cfg(not(windows))]
fn wide(name: &OsStr) -> Vec<u16> {
    name.to_string_lossy().encode_utf16().collect()
}

#[cfg(windows)]
fn attributes_of(metadata: &std::fs::Metadata, _name: &str) -> u32 {
    // Windows numbers of the attributes, beside ours.
    const MAP: [(u32, u32); 7] = [
        (0x1, attributes::READ_ONLY),
        (0x2, attributes::HIDDEN),
        (0x4, attributes::SYSTEM),
        (0x400, attributes::LINK),
        (0x800, attributes::COMPRESSED),
        (0x4000, attributes::ENCRYPTED),
        (0x40_0000, attributes::CLOUD_ONLY),
    ];
    let found = std::os::windows::fs::MetadataExt::file_attributes(metadata);
    MAP.iter()
        .filter(|(windows, _)| found & windows != 0)
        .fold(0, |all, (_, ours)| all | ours)
}

#[cfg(not(windows))]
fn attributes_of(metadata: &std::fs::Metadata, name: &str) -> u32 {
    let read_only = if metadata.permissions().readonly() {
        attributes::READ_ONLY
    } else {
        0
    };
    let hidden = if name.starts_with('.') {
        attributes::HIDDEN
    } else {
        0
    };
    read_only | hidden
}
