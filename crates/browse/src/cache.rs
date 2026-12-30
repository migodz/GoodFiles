//! Contents of network and removable folders, stored for the time when they cannot be reached.
//!
//! One file for each folder: the magic number, when the folder was read, whether it is on a
//! network, its path, the items and a checksum. A file that is damaged, or written by another
//! version, counts as missing.

use crate::folder::{Folder, NO_FILE};
use crate::place::Place;
use crate::read;
use gf_contracts::{FileKind, TimestampMs};
use std::io::{ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

const MAGIC: u64 = u64::from_le_bytes(*b"GFfold01");
/// Beyond these limits, what was stored longest ago is deleted.
const FILES: usize = 500;
const BYTES: u64 = 64 << 20;
/// Larger folders are not stored; about 200,000 items.
const FOLDER: usize = 16 << 20;
const EXTENSION: &str = "folder";
const UNFINISHED: &str = "unfinished";
/// Nobody goes on writing a file after this time.
const ABANDONED: Duration = Duration::from_secs(3600);

pub struct Cache {
    folder: PathBuf,
    files: usize,
    bytes: u64,
}

/// Contents of a folder, ready to be written.
pub struct Stored(Vec<u8>);

/// What is known about a folder that cannot be reached.
pub struct Contents {
    pub read_at: TimestampMs,
    pub place: Place,
    pub folder: Folder,
}

impl Cache {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            files: FILES,
            bytes: BYTES,
        }
    }

    fn file(&self, path: &Path) -> PathBuf {
        let name = format!("{:016x}.{EXTENSION}", hash(key(path).as_bytes()));
        self.folder.join(name)
    }

    pub fn write(&self, path: &Path, stored: &Stored) -> Result<()> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        std::fs::create_dir_all(&self.folder)?;
        let file = self.file(path);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let unfinished = format!("{}-{number}.{UNFINISHED}", std::process::id());
        let unfinished = self.folder.join(unfinished);
        // Takes the place of the old file in one step, so that there is always a whole one.
        let written = std::fs::File::create(&unfinished)
            .and_then(|mut file| file.write_all(&stored.0))
            .and_then(|()| std::fs::rename(&unfinished, &file));
        if written.is_err() {
            let _ = std::fs::remove_file(&unfinished);
        }
        written?;
        self.tidy()
    }

    pub fn read(&self, path: &Path) -> Option<Contents> {
        let bytes = std::fs::read(self.file(path)).ok()?;
        decode(&bytes, path)
    }

    /// The files in the folder that belong to this cache.
    fn list(&self) -> Result<Vec<(PathBuf, std::fs::Metadata)>> {
        let items = match std::fs::read_dir(&self.folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(vec![]),
            items => items?,
        };
        let mut files = vec![];
        for item in items {
            let path = item?.path();
            let ours = path
                .extension()
                .is_some_and(|e| e == EXTENSION || e == UNFINISHED);
            if ours && let Ok(metadata) = path.symlink_metadata() {
                files.push((path, metadata));
            }
        }
        Ok(files)
    }

    fn tidy(&self) -> Result<()> {
        let time = |metadata: &std::fs::Metadata| metadata.modified().unwrap_or(SystemTime::now());
        let mut files = self.list()?;
        files.sort_by_key(|(_, metadata)| std::cmp::Reverse(time(metadata)));
        let (mut count, mut bytes) = (0, 0);
        for (path, metadata) in files {
            let too_much = if path.extension().is_some_and(|e| e == UNFINISHED) {
                // Left over when the application was ended, unless it is being written now.
                time(&metadata).elapsed().is_ok_and(|age| age > ABANDONED)
            } else {
                count += 1;
                bytes += metadata.len();
                count > self.files || bytes > self.bytes
            };
            if too_much {
                remove(&path)?;
            }
        }
        Ok(())
    }

    pub fn clear(&self) -> Result<()> {
        for (path, _) in self.list()? {
            remove(&path)?;
        }
        Ok(())
    }
}

fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Windows does not tell letter cases apart.
fn key(path: &Path) -> String {
    gf_contracts::path_text(path).to_lowercase()
}

/// FNV-1a. Finds damage and spreads names; it is no protection against intent.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// `None` for folders that are too large.
pub fn encode(path: &Path, read_at: TimestampMs, place: Place, folder: &Folder) -> Option<Stored> {
    const NOTHING: u64 = u64::MAX;
    let mut bytes = vec![];
    let key = key(path);
    bytes.extend(MAGIC.to_le_bytes());
    bytes.extend(read_at.to_le_bytes());
    bytes.push(u8::from(place == Place::Network));
    bytes.extend((key.len() as u32).to_le_bytes());
    bytes.extend(key.as_bytes());
    for entry in folder.entries().filter(|&entry| folder.exists(entry)) {
        let row = folder.row(entry);
        let time = |time: Option<i64>| time.map_or(NOTHING, i64::cast_unsigned);
        bytes.extend((row.name.len() as u16).to_le_bytes());
        bytes.push(u8::from(row.kind == FileKind::Folder));
        bytes.extend(row.attributes.to_le_bytes());
        for number in [
            row.size.unwrap_or(NOTHING),
            time(row.modified_ms),
            time(row.created_ms),
        ] {
            bytes.extend(number.to_le_bytes());
        }
        bytes.extend(row.name.iter().flat_map(|unit| unit.to_le_bytes()));
        if bytes.len() > FOLDER {
            return None;
        }
    }
    bytes.extend(hash(&bytes).to_le_bytes());
    Some(Stored(bytes))
}

fn decode(bytes: &[u8], path: &Path) -> Option<Contents> {
    let (bytes, sum) = bytes.split_last_chunk::<8>()?;
    if hash(bytes) != u64::from_le_bytes(*sum) {
        return None;
    }
    let mut rest = bytes;
    if u64::from_le_bytes(take(&mut rest)?) != MAGIC {
        return None;
    }
    let read_at = TimestampMs::from_le_bytes(take(&mut rest)?);
    let place = match take::<1>(&mut rest)? {
        [0] => Place::Removable,
        _ => Place::Network,
    };
    let length = u32::from_le_bytes(take(&mut rest)?) as usize;
    if rest.split_off(..length)? != key(path).as_bytes() {
        return None;
    }
    let mut folder = Folder::default();
    let mut name: Vec<u16> = vec![];
    while !rest.is_empty() {
        let length = usize::from(u16::from_le_bytes(take(&mut rest)?));
        let is_folder = take::<1>(&mut rest)? != [0];
        let attributes = u32::from_le_bytes(take(&mut rest)?);
        let mut number = || Some(u64::from_le_bytes(take(&mut rest)?));
        let known = |number: u64| (number != u64::MAX).then_some(number);
        let (size, modified, created) = (known(number()?), known(number()?), known(number()?));
        let (units, _) = rest.split_off(..length * 2)?.as_chunks::<2>();
        name.clear();
        name.extend(units.iter().map(|unit| u16::from_le_bytes(*unit)));
        let mut row = read::row(&name, is_folder);
        row.size = size;
        row.modified_ms = modified.map(u64::cast_signed);
        row.created_ms = created.map(u64::cast_signed);
        row.attributes = attributes;
        folder.push(&row, NO_FILE);
    }
    folder.shrink();
    Some(Contents {
        read_at,
        place,
        folder,
    })
}

fn take<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
    rest.split_off(..N)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::new_folder;

    fn cache(name: &str) -> Cache {
        Cache::new(new_folder(&format!("cache-{name}")))
    }

    fn sample() -> Folder {
        let mut folder = Folder::default();
        for (name, size, time) in [
            ("样片".encode_utf16().collect(), None, Some(-5)),
            (vec![0x61, 0xD83D], Some(7), None),
        ] {
            let name: Vec<u16> = name;
            let mut row = read::row(&name, size.is_none());
            (row.size, row.modified_ms, row.attributes) = (size, time, 3);
            folder.push(&row, NO_FILE);
        }
        folder
    }

    #[test]
    fn a_stored_folder_is_the_same_when_it_is_read() {
        let cache = cache("same");
        let path = Path::new("//nas/照片");
        assert!(cache.read(path).is_none());
        cache
            .write(path, &encode(path, 12, Place::Network, &sample()).unwrap())
            .unwrap();
        cache
            .write(
                path,
                &encode(path, 34, Place::Removable, &sample()).unwrap(),
            )
            .unwrap();
        let read = cache.read(Path::new("//NAS/照片")).unwrap();
        assert!(cache.read(Path::new("//nas/other")).is_none());
        assert_eq!(cache.list().unwrap().len(), 1);
        std::fs::remove_dir_all(&cache.folder).unwrap();
        let all = sample();
        assert_eq!((read.read_at, read.place), (34, Place::Removable));
        assert!(read.folder.rows(0..2) == all.rows(0..2));
        assert_eq!(read.folder.len(), 2);
    }

    #[test]
    fn a_file_of_another_version_counts_as_missing() {
        let path = Path::new("//nas/a");
        let Stored(mut bytes) = encode(path, 12, Place::Network, &sample()).unwrap();
        bytes[7] += 1;
        let (contents, sum) = bytes.split_last_chunk_mut::<8>().unwrap();
        *sum = hash(contents).to_le_bytes();
        assert!(decode(&bytes, path).is_none());
    }

    #[test]
    fn a_damaged_file_counts_as_missing() {
        let path = Path::new("//nas/a");
        let Stored(good) = encode(path, 12, Place::Network, &sample()).unwrap();
        assert!(decode(&good, path).is_some());
        // The name of another folder can lead to the same file.
        assert!(decode(&good, Path::new("//nas/b")).is_none());
        for length in 0..good.len() {
            assert!(decode(&good[..length], path).is_none(), "{length}");
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x20;
            assert!(decode(&bad, path).is_none(), "{at}");
            // Nothing breaks even when the checksum happens to fit.
            let (contents, sum) = bad.split_last_chunk_mut::<8>().unwrap();
            *sum = hash(contents).to_le_bytes();
            let _ = decode(&bad, path);
        }
    }

    #[test]
    fn the_oldest_files_make_room_and_clearing_leaves_other_files() {
        let mut cache = cache("limits");
        cache.files = 3;
        let other = cache.folder.join("other.txt");
        std::fs::write(&other, "").unwrap();
        let path = |i: u64| PathBuf::from(format!("//nas/{i}"));
        for i in 0..5 {
            let stored = encode(&path(i), 1, Place::Network, &sample()).unwrap();
            cache.write(&path(i), &stored).unwrap();
            // Files made at the same moment have no order.
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + i);
            let file = std::fs::File::options()
                .write(true)
                .open(cache.file(&path(i)));
            file.unwrap().set_modified(time).unwrap();
        }
        cache.tidy().unwrap();
        let kept: Vec<_> = (0..5).filter(|&i| cache.read(&path(i)).is_some()).collect();
        assert_eq!(kept, [2, 3, 4]);
        cache.bytes = cache.list().unwrap()[0].1.len();
        cache.tidy().unwrap();
        assert_eq!(cache.list().unwrap().len(), 1);
        // The application was ended while it wrote these, one of them long ago.
        let [old, new] =
            ["1-1", "1-2"].map(|name| cache.folder.join(name).with_extension(UNFINISHED));
        std::fs::write(&new, "").unwrap();
        let file = std::fs::File::create(&old).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + ABANDONED)
            .unwrap();
        drop(file);
        cache.tidy().unwrap();
        assert!(!old.exists() && new.exists());
        cache.clear().unwrap();
        assert!(cache.list().unwrap().is_empty() && other.exists());
        std::fs::remove_dir_all(&cache.folder).unwrap();
        cache.clear().unwrap();
    }
}
