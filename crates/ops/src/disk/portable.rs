//! Built on the standard library, for developing and testing on systems other than Windows.

use super::{Disk, Facts, FileId, ItemKind};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::ffi::OsString;
use std::fs::{self, File, FileTimes, Metadata, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

pub const READ_ONLY: u32 = 0x1;
const DIRECTORY: u32 = 0x10;
/// Seconds from 1601 to 1970.
const EPOCH: i64 = 11_644_473_600;
const PIECE: usize = 1 << 20;

/// `bin` is the folder that serves as recycle bin; without one nothing can be recycled.
pub struct Portable {
    bin: Option<PathBuf>,
    recycled: AtomicU32,
}

impl Portable {
    pub fn new(bin: Option<PathBuf>) -> Self {
        // Another one may have used the folder before.
        let used = bin.as_ref().and_then(|bin| fs::read_dir(bin).ok());
        let number = |item: io::Result<fs::DirEntry>| {
            let name = item.ok()?.file_name();
            let name = name.to_str()?;
            // An item beside the bin keeps its number.
            let name = name.strip_prefix("~gf-kept-").unwrap_or(name);
            name.split_once('-')?.0.parse::<u32>().ok()
        };
        let last = used.and_then(|used| used.filter_map(number).max());
        let first = last.map_or(0, |last| last + 1);
        Self {
            bin,
            recycled: AtomicU32::new(first),
        }
    }
}

impl Disk for Portable {
    fn facts(&self, path: &Path) -> io::Result<Facts> {
        Ok(facts(path, &fs::symlink_metadata(path)?))
    }

    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        let (found, _) = list(folder, false)?;
        let without = |(name, facts)| (name, Facts { id: None, ..facts });
        Ok(found.into_iter().map(without).collect())
    }

    fn list_followed(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        let (found, _) = list(folder, true)?;
        let without = |(name, facts)| (name, Facts { id: None, ..facts });
        Ok(found.into_iter().map(without).collect())
    }

    fn list_judged(&self, folder: &Path, judged: &Facts) -> Result<Vec<(OsString, Facts)>> {
        let (found, facts) = list(folder, false).map_err(|e| super::unlisted(&e, folder))?;
        facts.must_be(judged, folder)?;
        Ok(found)
    }

    fn create_folder(&self, path: &Path, _like: Option<&Path>) -> io::Result<()> {
        fs::create_dir(path)
    }

    fn copy(&self, from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        let unread = |e: io::Error| crate::paths::failed(&e, from);
        let failed = |e: io::Error| crate::paths::failed(&e, to);
        let data = fs::symlink_metadata(from).map_err(unread)?;
        if data.is_symlink() {
            let target = fs::read_link(from).map_err(unread)?;
            return symlink(target, to).map_err(failed);
        }
        let mut source = File::open(from).map_err(unread)?;
        let mut copy = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(to)
            .map_err(failed)?;
        let mut work = || {
            let mut piece = vec![0; PIECE.min(data.len() as usize + 1)];
            loop {
                let read = source.read(&mut piece).map_err(unread)?;
                if read == 0 {
                    break;
                }
                copy.write_all(&piece[..read]).map_err(failed)?;
                step(read as u64)?;
            }
            let times = FileTimes::new().set_modified(data.modified().map_err(unread)?);
            copy.set_times(times).map_err(failed)?;
            fs::set_permissions(to, data.permissions()).map_err(failed)
        };
        work().inspect_err(|_| {
            let _ = fs::remove_file(to);
        })
    }

    fn flush(&self, files: &[&Path]) -> io::Result<()> {
        for file in files {
            if !fs::symlink_metadata(file)?.is_symlink() {
                File::open(file)?.sync_all()?;
            }
        }
        Ok(())
    }

    fn same_contents(
        &self,
        a: &Path,
        b: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        let kind = |path| fs::symlink_metadata(path).map(|data| data.is_symlink());
        let failed = |e: io::Error| crate::paths::failed(&e, a);
        if kind(a).map_err(failed)? || kind(b).map_err(failed)? {
            return Ok(fs::read_link(a).ok() == fs::read_link(b).ok());
        }
        let open = |path| File::open(path).map(|file| file.take(PIECE as u64));
        let (mut a, mut b) = (open(a).map_err(failed)?, open(b).map_err(failed)?);
        loop {
            let (mut left, mut right) = (vec![], vec![]);
            a.read_to_end(&mut left).map_err(failed)?;
            b.read_to_end(&mut right).map_err(failed)?;
            if left != right || left.is_empty() {
                return Ok(left == right);
            }
            step(left.len() as u64)?;
            a.set_limit(PIECE as u64);
            b.set_limit(PIECE as u64);
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        // Another program could take the name in between; only Windows needs to be exact. But no
        // other thread of a test does.
        static ONE: Mutex<()> = Mutex::new(());
        let _alone = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if fs::symlink_metadata(to).is_ok() {
            return Err(ErrorKind::AlreadyExists.into());
        }
        fs::rename(from, to)
    }

    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }

    fn finish_folder(&self, path: &Path, like: &Facts) -> io::Result<()> {
        self.set_attributes(path, like.attributes)?;
        if like.modified == 0 {
            return Ok(());
        }
        let since = like.modified - EPOCH * 10_000_000;
        let ticks = Duration::from_nanos(since.unsigned_abs() * 100);
        let modified = if since < 0 {
            SystemTime::UNIX_EPOCH - ticks
        } else {
            SystemTime::UNIX_EPOCH + ticks
        };
        File::open(path)?.set_times(FileTimes::new().set_modified(modified))
    }

    fn set_attributes(&self, path: &Path, attributes: u32) -> io::Result<()> {
        let data = fs::symlink_metadata(path)?;
        if data.is_symlink() {
            // Has none here, and the call below would change what it points to.
            return Err(ErrorKind::Unsupported.into());
        }
        let mode = if attributes & READ_ONLY != 0 {
            data.mode() & !0o222
        } else {
            data.mode() | 0o200
        };
        fs::set_permissions(path, Permissions::from_mode(mode))
    }

    fn remove_file(&self, path: &Path, expected: &Facts) -> Result<()> {
        let failed = |e: io::Error| crate::paths::failed(&e, path);
        if !self.facts(path).map_err(failed)?.is_still(expected) {
            return Err(ErrorInfo::new(ErrorCode::Changed).at(crate::paths::shown(path)));
        }
        fs::remove_file(path).map_err(failed)
    }

    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir(path)
    }

    fn bin_limit(&self, _path: &Path) -> Option<u64> {
        self.bin.as_ref().map(|_| u64::MAX)
    }

    fn recycle(&self, path: &Path) -> Result<PathBuf> {
        let failed = |e: io::Error| crate::paths::failed(&e, path);
        let Some(bin) = &self.bin else {
            return Err(ErrorInfo::new(ErrorCode::NoRecycleBin).at(crate::paths::shown(path)));
        };
        let number = self.recycled.fetch_add(1, Ordering::Relaxed);
        let mut name = OsString::from(format!("{number}-"));
        name.push(path.file_name().unwrap_or_default());
        let place = bin.join(name);
        self.rename(path, &place).map_err(failed)?;
        Ok(place)
    }

    fn recycled(&self, path: &Path, _since: i64) -> io::Result<Option<PathBuf>> {
        let (Some(name), Some(bin)) = (path.file_name().and_then(|name| name.to_str()), &self.bin)
        else {
            return Ok(None);
        };
        let places = fs::read_dir(bin)?;
        let number = |place: std::io::Result<fs::DirEntry>| {
            let place = place.ok()?.path();
            let (number, rest) = place.file_name()?.to_str()?.split_once('-')?;
            (rest == name).then_some((number.parse::<u32>().ok()?, place.clone()))
        };
        Ok(places.filter_map(number).max().map(|(_, place)| place))
    }

    fn unrecycle(&self, recycled: &Path, to: &Path) -> io::Result<()> {
        self.rename(recycled, to)
    }
}

/// Everything in a folder, and what the folder is. The folder is open while its name is
/// compared, so that nothing can come between.
fn list(folder: &Path, follow: bool) -> io::Result<(Vec<(OsString, Facts)>, Facts)> {
    let open = File::open(folder)?;
    let own = facts(folder, &open.metadata()?);
    if !follow && facts(folder, &fs::symlink_metadata(folder)?).id != own.id {
        return Err(ErrorKind::NotADirectory.into());
    }
    // Leads to what is open, whatever happens to the name.
    let mut place = PathBuf::from(format!("/proc/self/fd/{}", open.as_raw_fd()));
    if !place.exists() {
        folder.clone_into(&mut place);
    }
    let mut found = vec![];
    for entry in fs::read_dir(place)? {
        let entry = entry?;
        match entry.metadata() {
            Ok(data) => found.push((entry.file_name(), facts(&entry.path(), &data))),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok((found, own))
}

fn facts(path: &Path, data: &Metadata) -> Facts {
    let kind = if data.is_symlink() {
        ItemKind::Link {
            folder: fs::metadata(path).is_ok_and(|target| target.is_dir()),
        }
    } else if data.is_dir() {
        ItemKind::Folder
    } else {
        ItemKind::File
    };
    let folder = kind == ItemKind::Folder;
    let read_only = data.permissions().readonly();
    let modified = (data.mtime() + EPOCH) * 10_000_000 + data.mtime_nsec() / 100;
    Facts {
        kind,
        size: if folder { 0 } else { data.len() },
        modified,
        created: data.created().map_or(modified, |created| {
            let since = created.duration_since(SystemTime::UNIX_EPOCH);
            since.map_or(modified, |since| {
                (since.as_nanos() / 100) as i64 + EPOCH * 10_000_000
            })
        }),
        attributes: if folder { DIRECTORY } else { 0 } | if read_only { READ_ONLY } else { 0 },
        id: Some(FileId {
            volume: data.dev(),
            file: data.ino().into(),
        }),
    }
}
