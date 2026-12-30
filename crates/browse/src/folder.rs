use gf_contracts::FileKind;
use gf_contracts::browse::{SortKey, ViewSpec};
use gf_contracts::listing::{EntryRow, attributes};
use gf_runtime::CancelToken;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Contents of one folder. The number of an entry is its position; it stays with the name
/// when the folder is read again, so items that are gone keep their place.
#[derive(Default)]
pub struct Folder {
    entries: Vec<Entry>,
}

struct Entry {
    /// The item was gone when the folder was last read.
    gone: bool,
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
    /// Ends early, with what was read so far, when `cancel` is cancelled.
    pub fn read(path: &Path, cancel: &CancelToken) -> std::io::Result<Self> {
        let items = std::fs::read_dir(path)?.take_while(|_| !cancel.is_cancelled());
        Self::collect(items, Entry::new)
    }

    /// Fails when the list itself cannot be read to its end. An item that disappears while it
    /// is read is left out.
    fn collect<T>(
        items: impl Iterator<Item = std::io::Result<T>>,
        entry: impl Fn(&T) -> Option<Entry>,
    ) -> std::io::Result<Self> {
        let mut entries = vec![];
        for item in items {
            entries.extend(entry(&item?));
        }
        Ok(Self { entries })
    }

    /// Takes over what a new reading found. Known names keep their numbers.
    pub fn update(&mut self, found: Self) {
        for entry in &mut self.entries {
            entry.gone = true;
        }
        let known: HashMap<OsString, usize> = self
            .entries
            .iter()
            .enumerate()
            .map(|(number, entry)| (entry.name.clone(), number))
            .collect();
        for entry in found.entries {
            match known.get(&entry.name) {
                Some(&number) => self.entries[number] = entry,
                None => self.entries.push(entry),
            }
        }
    }

    /// Number of items in the folder.
    pub fn len(&self) -> usize {
        self.entries.iter().filter(|entry| !entry.gone).count()
    }

    pub fn name(&self, entry: u32) -> Option<&OsStr> {
        self.entries
            .get(entry as usize)
            .filter(|entry| !entry.gone)
            .map(|entry| entry.name.as_os_str())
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
                !entry.gone
                    && (view.show_hidden || entry.attributes & attributes::HIDDEN == 0)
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
        let folder = is_folder(entry, &metadata);
        let extension = if folder {
            None
        } else {
            Path::new(&*text).extension().and_then(OsStr::to_str)
        };
        let link = if metadata.is_symlink() {
            attributes::LINK
        } else {
            0
        };
        Some(Self {
            gone: false,
            wide: wide(&name),
            sort_name: text.to_lowercase(),
            // The dot belongs to the extension.
            extension_len: extension.map_or(0, |e| e.encode_utf16().count() as u16 + 1),
            kind: if folder {
                FileKind::Folder
            } else {
                extension.map_or(FileKind::Other, FileKind::of_extension)
            },
            size: metadata.is_file().then_some(metadata.len()),
            modified_ms: metadata.modified().ok().and_then(milliseconds),
            created_ms: metadata.created().ok().and_then(milliseconds),
            attributes: attributes_of(&metadata, &text) | link,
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

/// Links and junctions to folders are folders too.
#[cfg(windows)]
fn is_folder(_entry: &std::fs::DirEntry, metadata: &std::fs::Metadata) -> bool {
    const DIRECTORY: u32 = 0x10;
    std::os::windows::fs::MetadataExt::file_attributes(metadata) & DIRECTORY != 0
}

#[cfg(not(windows))]
fn is_folder(entry: &std::fs::DirEntry, metadata: &std::fs::Metadata) -> bool {
    metadata.is_dir()
        || (metadata.is_symlink() && std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()))
}

#[cfg(windows)]
fn attributes_of(metadata: &std::fs::Metadata, _name: &str) -> u32 {
    // Windows numbers of the attributes, beside ours.
    const MAP: [(u32, u32); 6] = [
        (0x1, attributes::READ_ONLY),
        (0x2, attributes::HIDDEN),
        (0x4, attributes::SYSTEM),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_that_breaks_off_is_an_error_and_a_vanished_item_is_left_out() {
        let item = |_: &u8| None;
        let vanished = Folder::collect([Ok(1), Ok(2)].into_iter(), item);
        assert_eq!(vanished.unwrap().len(), 0);
        let broken = [Ok(1), Err(std::io::ErrorKind::NetworkDown.into())];
        assert!(Folder::collect(broken.into_iter(), item).is_err());
    }

    /// The kind and the attributes of every item, by name.
    #[cfg(windows)]
    fn found(folder: &Path) -> Vec<(OsString, FileKind, u32)> {
        let read = Folder::read(folder, &CancelToken::new()).unwrap();
        let entries = read.entries.into_iter();
        let mut found: Vec<_> = entries
            .map(|entry| (entry.name, entry.kind, entry.attributes))
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    }

    #[cfg(windows)]
    #[test]
    fn windows_attributes_are_recognised() {
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
            FILE_ATTRIBUTE_SYSTEM,
        };
        let folder =
            std::env::temp_dir().join(format!("gf-browse-attributes-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("folder")).unwrap();
        let marked = folder.join("marked.txt");
        for file in [&folder.join("plain.txt"), &marked] {
            std::fs::write(file, "").unwrap();
        }
        let all = FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
        crate::win::files::set_attributes(&marked, all).unwrap();
        let found = found(&folder);
        // Before the checks, so that a failure leaves nothing that is hard to delete.
        crate::win::files::set_attributes(&marked, FILE_ATTRIBUTE_NORMAL).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();

        let all = attributes::READ_ONLY | attributes::HIDDEN | attributes::SYSTEM;
        let expected = [
            ("folder".into(), FileKind::Folder, 0),
            ("marked.txt".into(), FileKind::Text, all),
            ("plain.txt".into(), FileKind::Text, 0),
        ];
        assert_eq!(found, expected);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_is_a_folder_and_a_link() {
        let folder =
            std::env::temp_dir().join(format!("gf-browse-junction-{}", std::process::id()));
        let (link, target) = (folder.join("junction"), folder.join("target"));
        std::fs::create_dir_all(&target).unwrap();
        crate::win::files::junction(&link, &target).unwrap();
        std::fs::write(target.join("a"), "").unwrap();
        assert!(link.join("a").exists(), "it leads to the target");
        let found = found(&folder);
        std::fs::remove_dir(&link).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();

        let expected = [
            ("junction".into(), FileKind::Folder, attributes::LINK),
            ("target".into(), FileKind::Folder, 0),
        ];
        assert_eq!(found, expected);
    }
}
