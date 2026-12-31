//! Tokens stand for files in the addresses of pictures. They say nothing about the path and
//! cannot be guessed, so an address is worth nothing to a page that was not given it.
//!
//! Measured on Linux with names of 14 characters, a file takes 184 bytes when there are 100,000
//! and 164 when there are 200,000. The name and the index by path take half of that.

use super::facts::{Facts, Version};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Some folders of 50,000 pictures. Afterwards the oldest are forgotten.
const MOST: usize = 200_000;
const SECRET: usize = 16;

/// Files that have an address, and what is known about them.
pub struct Tokens {
    table: Mutex<Table>,
    most: usize,
}

#[derive(Default)]
struct Table {
    /// The number of a place is part of the token, so that finding a token needs no index.
    places: Vec<Place>,
    /// Where the next file goes when the table is full: the oldest place.
    next: usize,
    /// By hash. Two paths with the same one only take the place from each other.
    by_path: HashMap<u64, u32>,
    folders: HashSet<Arc<Path>>,
    hasher: RandomState,
    random: Vec<u8>,
}

struct Place {
    secret: [u8; SECRET],
    /// Shared by all files of the folder.
    folder: Arc<Path>,
    name: Box<OsStr>,
    version: Version,
    facts: Facts,
}

impl Place {
    fn is_at(&self, path: &Path) -> bool {
        path.file_name() == Some(&self.name) && path.parent() == Some(&self.folder)
    }

    fn token(&self, number: u32) -> String {
        let secret = u128::from_be_bytes(self.secret);
        format!("{number:x}-{secret:032x}")
    }
}

/// A file that a token stands for.
#[derive(Debug, Clone)]
pub struct Known {
    pub path: PathBuf,
    pub version: Version,
    pub facts: Facts,
}

impl Default for Tokens {
    fn default() -> Self {
        Self::with_room(MOST)
    }
}

impl Tokens {
    pub fn with_room(most: usize) -> Self {
        Self {
            table: Mutex::default(),
            most,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Token and facts of a file that has not changed. The same file keeps its token, so that
    /// the browser finds the pictures that it has.
    pub fn known(&self, path: &Path, version: Version) -> Option<(String, Facts)> {
        let table = self.lock();
        let number = table.current(path, version, self.most)?;
        let place = &table.places[number as usize];
        Some((place.token(number), place.facts))
    }

    /// Notes what is known about a file and returns its token. `None` without a source of
    /// random numbers.
    pub fn give(&self, path: &Path, version: Version, facts: Facts) -> Option<String> {
        let mut table = self.lock();
        if let Some(number) = table.current(path, version, self.most) {
            let place = &mut table.places[number as usize];
            place.facts = facts;
            return Some(place.token(number));
        }
        let place = Place {
            secret: table.secret()?,
            folder: table.folder(path.parent()?),
            name: path.file_name()?.into(),
            version,
            facts,
        };
        let number = table.next;
        table.next = (number + 1) % self.most;
        let token = place.token(u32::try_from(number).ok()?);
        if number < table.places.len() {
            let old = std::mem::replace(&mut table.places[number], place);
            table.forget(&old, number);
        } else {
            table.places.push(place);
        }
        let hash = table.hasher.hash_one(path);
        table.by_path.insert(hash, number as u32);
        Some(token)
    }

    /// Another token for the same version of the same file. The old one stays valid.
    pub fn renew(&self, token: &str) -> Option<String> {
        let known = self.find(token)?;
        let mut table = self.lock();
        let hash = table.hasher.hash_one(&known.path);
        table.by_path.remove(&hash);
        drop(table);
        self.give(&known.path, known.version, known.facts)
    }

    pub fn find(&self, token: &str) -> Option<Known> {
        let (number, secret) = token.split_once('-')?;
        let number = usize::from_str_radix(number, 16).ok()?;
        let secret = u128::from_str_radix(secret, 16).ok()?;
        let table = self.lock();
        let place = table.places.get(number)?;
        (u128::from_be_bytes(place.secret) == secret).then(|| Known {
            path: place.folder.join(&*place.name),
            version: place.version,
            facts: place.facts,
        })
    }

    /// Changes what is known about a file, unless it has another version by now.
    pub fn learn(&self, path: &Path, version: Version, facts: Facts) {
        let mut table = self.lock();
        if let Some(number) = table.number(path) {
            let place = &mut table.places[number as usize];
            if place.version == version {
                place.facts = facts;
            }
        }
    }

    /// For after the cache was cleared: files are read again, but addresses stay valid.
    pub fn forget_paths(&self) {
        self.lock().by_path.clear();
    }
}

impl Table {
    fn number(&self, path: &Path) -> Option<u32> {
        let number = *self.by_path.get(&self.hasher.hash_one(path))?;
        let place = self.places.get(number as usize)?;
        place.is_at(path).then_some(number)
    }

    /// Place of a file that has not changed.
    fn current(&self, path: &Path, version: Version, most: usize) -> Option<u32> {
        let number = self.number(path)?;
        let place = &self.places[number as usize];
        // Near its end a file moves to a new place, before the old one is taken from it.
        let left = (number as usize + most - self.next) % most;
        let ending = self.places.len() == most && left < most / 8;
        (place.version == version && !ending).then_some(number)
    }

    fn folder(&mut self, folder: &Path) -> Arc<Path> {
        if let Some(known) = self.folders.get(folder) {
            return known.clone();
        }
        let folder: Arc<Path> = folder.into();
        self.folders.insert(folder.clone());
        folder
    }

    fn forget(&mut self, old: &Place, number: usize) {
        let hash = self.hasher.hash_one(old.folder.join(&*old.name));
        if self.by_path.get(&hash) == Some(&(number as u32)) {
            self.by_path.remove(&hash);
        }
        // This one and that in the set.
        if Arc::strong_count(&old.folder) == 2 {
            self.folders.remove(&old.folder);
        }
    }

    /// Asks the system for many at once.
    fn secret(&mut self) -> Option<[u8; SECRET]> {
        if self.random.len() < SECRET {
            self.random.resize(256 * SECRET, 0);
            if fill_with_random(&mut self.random).is_err() {
                self.random.clear();
                return None;
            }
        }
        let at = self.random.len() - SECRET;
        let secret = *self.random[at..].first_chunk()?;
        self.random.truncate(at);
        Some(secret)
    }
}

#[cfg(windows)]
fn fill_with_random(bytes: &mut [u8]) -> io::Result<()> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    // SAFETY: Fills the buffer, whose length the binding passes on.
    unsafe { BCryptGenRandom(None, bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok()?;
    Ok(())
}

#[cfg(not(windows))]
fn fill_with_random(bytes: &mut [u8]) -> io::Result<()> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(bytes)
}

#[cfg(test)]
mod tests {
    use super::super::facts::State;
    use super::*;

    const VERSION: Version = Version {
        size: 5,
        modified: 7,
    };
    const FACTS: Facts = Facts {
        state: State::Picture,
        width: 40,
        height: 30,
        duration_ms: 0,
        approximate: false,
    };

    #[test]
    fn a_token_stays_until_the_file_changes() {
        let tokens = Tokens::default();
        let path = Path::new("/照片/a.jpg");
        assert_eq!(tokens.known(path, VERSION), None);
        let token = tokens.give(path, VERSION, FACTS).unwrap();
        assert!(!token.contains("jpg"));
        assert_eq!(tokens.known(path, VERSION), Some((token.clone(), FACTS)));
        assert_eq!(tokens.give(path, VERSION, FACTS), Some(token.clone()));
        let found = tokens.find(&token).unwrap();
        assert_eq!((found.path.as_path(), found.facts), (path, FACTS));

        let changed = Version { size: 6, ..VERSION };
        assert_eq!(tokens.known(path, changed), None);
        let another = tokens.give(path, changed, FACTS).unwrap();
        assert_ne!(another, token);
        // For a file that has not changed.
        let renewed = tokens.renew(&another).unwrap();
        assert_ne!(renewed, another);
        assert_eq!(tokens.known(path, changed), Some((renewed.clone(), FACTS)));
        for token in [&another, &renewed] {
            assert_eq!(tokens.find(token).unwrap().path, path);
        }
        // Learned about contents that are gone.
        tokens.learn(path, VERSION, Facts::without_picture(State::Damaged));
        assert_eq!(tokens.find(&another).unwrap().facts, FACTS);
    }

    #[test]
    fn a_wrong_token_finds_nothing() {
        let tokens = Tokens::default();
        let token = tokens.give(Path::new("/a/b"), VERSION, FACTS).unwrap();
        let mut close = token.clone();
        let last = if close.pop() == Some('0') { '1' } else { '0' };
        close.push(last);
        for wrong in [close.as_str(), "", "0", "0-", "0-0", "1-0", "-", "zz-zz"] {
            assert!(tokens.find(wrong).is_none(), "{wrong}");
        }
        assert!(tokens.find(&token).is_some());
    }

    #[test]
    fn the_oldest_are_forgotten_first_and_folders_with_them() {
        let tokens = Tokens::with_room(16);
        let give = |i: u32| {
            let path = PathBuf::from(format!("/{}/{i}.jpg", i / 8));
            (tokens.give(&path, VERSION, FACTS).unwrap(), path)
        };
        let all: Vec<_> = (0..24).map(give).collect();
        for (i, (token, path)) in all.iter().enumerate() {
            assert_eq!(tokens.find(token).is_some(), i >= 8, "{i}");
            // The next two to be forgotten would get a new token.
            assert_eq!(tokens.known(path, VERSION).is_some(), i >= 10, "{i}");
        }
        let table = tokens.lock();
        assert_eq!((table.folders.len(), table.by_path.len()), (2, 16));
    }
}
