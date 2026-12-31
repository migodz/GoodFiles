//! Folders that the person has removed from the menu. Windows forbids to show them again until
//! they are used again, and tells of each one only once, so they are noted in a file.

use super::same;
use gf_contracts::TimestampMs;
use gf_contracts::library::RecentItem;
use std::path::PathBuf;

/// The oldest go first; nobody removes this many.
const MOST: usize = 500;

#[derive(Default)]
pub struct Removed {
    file: PathBuf,
    folders: Vec<Folder>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Folder {
    path: String,
    at: TimestampMs,
    favorite: bool,
}

impl Folder {
    fn read(line: &str) -> Option<Self> {
        let mut parts = line.splitn(3, '\t');
        let at = parts.next()?.parse().ok()?;
        let favorite = parts.next()? == "favorite";
        let path = parts.next()?.into();
        Some(Self { path, at, favorite })
    }

    /// No path contains the separators.
    fn write(&self) -> String {
        let kind = if self.favorite { "favorite" } else { "recent" };
        format!("{}\t{kind}\t{}\n", self.at, self.path)
    }
}

impl Removed {
    pub fn read(file: PathBuf) -> Self {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let folders = text.lines().filter_map(Folder::read).collect();
        Self { file, folders }
    }

    pub fn has(&self, path: &str) -> bool {
        self.folders.iter().any(|folder| same(&folder.path, path))
    }

    pub fn add(&mut self, paths: Vec<String>, favorites: &[String], at: TimestampMs) {
        self.change(|folders| {
            for path in paths {
                folders.retain(|folder| !same(&folder.path, &path));
                let favorite = favorites.iter().any(|favorite| same(favorite, &path));
                folders.push(Folder { path, at, favorite });
            }
            let old = folders.len().saturating_sub(MOST);
            folders.drain(..old);
        });
    }

    /// A folder that is not a favorite any more can become one again.
    pub fn keep_favorites(&mut self, favorites: &[String]) {
        self.change(|folders| {
            folders.retain(|folder| {
                !folder.favorite || favorites.iter().any(|path| same(path, &folder.path))
            });
        });
    }

    /// A folder that was opened since then comes back. When nothing is recorded any more,
    /// nothing old can come back, and its name does not stay here.
    pub fn keep_recent(&mut self, recent: &[RecentItem], recorded: bool) {
        let cleared = recorded && recent.is_empty();
        self.change(|folders| {
            folders.retain(|folder| {
                let used = |item: &RecentItem| {
                    item.opened_ms > folder.at && same(&item.path, &folder.path)
                };
                folder.favorite || !(cleared || recent.iter().any(used))
            });
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut Vec<Folder>)) {
        let before = self.folders.clone();
        change(&mut self.folders);
        if self.folders != before {
            let text: String = self.folders.iter().map(Folder::write).collect();
            // Without the file, the folders stay away until the application ends.
            let folder = self.file.parent().map(std::fs::create_dir_all);
            let _ = folder
                .transpose()
                .and_then(|_| std::fs::write(&self.file, text));
        }
    }
}
