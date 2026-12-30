//! Finds out what is under many names with few questions to the disk.

use crate::disk::{Disk, Facts};
use crate::names::key;
use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

/// Reads a folder once when many of its items are asked for. What it says is as old as that,
/// and can be older still for a file that another application is writing.
pub struct Look<'a> {
    disk: &'a dyn Disk,
    folders: HashMap<PathBuf, Folder>,
}

#[derive(Default)]
struct Folder {
    wanted: usize,
    contents: Option<HashMap<Vec<u16>, Facts>>,
    /// Asking for the items one by one may still work.
    unreadable: bool,
}

/// From this number of items on, reading the folder is faster.
const MANY: usize = 16;

impl<'a> Look<'a> {
    /// `paths` are those that will be asked for.
    pub fn new<'p>(disk: &'a dyn Disk, paths: impl Iterator<Item = &'p Path>) -> Self {
        let mut folders: HashMap<PathBuf, Folder> = HashMap::new();
        for folder in paths.filter_map(Path::parent) {
            if let Some(folder) = folders.get_mut(folder) {
                folder.wanted += 1;
            } else {
                let first = Folder {
                    wanted: 1,
                    ..Folder::default()
                };
                folders.insert(folder.to_owned(), first);
            }
        }
        Self { disk, folders }
    }

    /// Like [`Disk::facts`], but mostly without an identity.
    pub fn facts(&mut self, path: &Path) -> io::Result<Facts> {
        let folder = path.parent().and_then(|above| self.folders.get_mut(above));
        let (Some(folder), Some(above), Some(name)) = (folder, path.parent(), path.file_name())
        else {
            return self.disk.facts(path);
        };
        if folder.contents.is_none() && folder.wanted >= MANY && !folder.unreadable {
            match self.disk.list_followed(above) {
                Ok(list) => {
                    let items = list.into_iter().map(|(name, facts)| (key(&name), facts));
                    folder.contents = Some(items.collect());
                }
                Err(_) => folder.unreadable = true,
            }
        }
        match &folder.contents {
            Some(contents) => contents
                .get(&key(name))
                .copied()
                .ok_or_else(|| ErrorKind::NotFound.into()),
            None => self.disk.facts(path),
        }
    }

    /// Whether something has this name. Names that cannot be checked count as taken.
    pub fn is_taken(&mut self, path: &Path) -> bool {
        !matches!(self.facts(path), Err(e) if e.kind() == ErrorKind::NotFound)
    }
}
