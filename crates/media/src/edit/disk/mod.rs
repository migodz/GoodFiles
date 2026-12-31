//! Reads, writes and exchanges files so that at every moment the user has either the old or
//! the new one, whatever fails.
//!
//! New contents never go into an existing file. They are written into a temporary one beside
//! it, which takes its place when it is complete and on the disk.

mod faults;
#[cfg(not(windows))]
#[path = "other.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

pub use faults::{Step, reach};
#[cfg(test)]
pub use faults::{fail_at, run_at};

use crate::pictures::Version;
use crate::source::only_in_cloud;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::CancelToken;
use sha2::{Digest, Sha256};
use std::fs::{File, Metadata};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const BLOCK: usize = 1 << 20;
/// Copies of one file in one folder, after which something is wrong.
const MOST_NAMES: u32 = 10_000;

/// Volume and number, by which the system tells files apart whatever their names are.
pub type Identity = (u64, u128);

/// Length and SHA-256 of the contents of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Contents {
    pub length: u64,
    pub hash: [u8; 32],
}

impl Contents {
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            length: bytes.len() as u64,
            hash: Sha256::digest(bytes).into(),
        }
    }
}

pub fn failed(error: &io::Error) -> ErrorInfo {
    ErrorInfo::from_io(error)
}

/// The file itself when the path is that of a link, so that the link stays.
pub fn behind_links(path: &Path) -> io::Result<PathBuf> {
    match std::fs::symlink_metadata(path)?.is_symlink() {
        true => std::fs::canonicalize(path),
        false => Ok(path.to_owned()),
    }
}

/// A file that is open. Unless it is only shown, nobody can write to it meanwhile on Windows.
pub struct Target {
    pub path: PathBuf,
    pub version: Version,
    pub identity: Option<Identity>,
    metadata: Metadata,
    file: File,
}

impl Target {
    /// Fails now for every file that could not be replaced later: one that is protected, in
    /// use, or whose contents are in the cloud.
    pub fn for_replacing(path: &Path) -> Result<Self, ErrorInfo> {
        Self::open(path, true, platform::open_for_replacing)
    }

    pub fn for_reading(path: &Path) -> Result<Self, ErrorInfo> {
        Self::open(path, false, platform::open_for_reading)
    }

    /// Does not keep others from writing.
    pub fn for_preview(path: &Path) -> Result<Self, ErrorInfo> {
        Self::open(path, false, |path| File::open(path))
    }

    fn open(
        path: &Path,
        replaced: bool,
        how: impl Fn(&Path) -> io::Result<File>,
    ) -> Result<Self, ErrorInfo> {
        let path = behind_links(path).map_err(|error| failed(&error))?;
        let metadata = std::fs::metadata(&path).map_err(|error| failed(&error))?;
        if !metadata.is_file() {
            return Err(ErrorCode::Unsupported.into());
        }
        if only_in_cloud(&metadata) {
            return Err(ErrorCode::OnlyInCloud.into());
        }
        if replaced && metadata.permissions().readonly() {
            return Err(ErrorCode::ReadOnly.into());
        }
        let open = || {
            let file = how(&path)?;
            Ok((file.metadata()?, file))
        };
        let (metadata, file) = open().map_err(|error| failed(&error))?;
        Ok(Self {
            path,
            version: Version::of(&metadata),
            identity: platform::identity(&file),
            metadata,
            file,
        })
    }

    /// Reads everything, and hands it on.
    fn read(
        &mut self,
        cancel: &CancelToken,
        mut work: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> Result<Contents, ErrorInfo> {
        self.file.rewind().map_err(|error| failed(&error))?;
        let mut block = vec![0; BLOCK];
        let mut hash = Sha256::new();
        let mut length = 0;
        loop {
            cancel.check()?;
            let read = match self.file.read(&mut block) {
                Ok(0) => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                read => read.map_err(|error| failed(&error))?,
            };
            hash.update(&block[..read]);
            length += read as u64;
            work(&block[..read]).map_err(|error| failed(&error))?;
        }
        if length != self.version.size {
            return Err(ErrorCode::Changed.into());
        }
        Ok(Contents {
            length,
            hash: hash.finalize().into(),
        })
    }

    pub fn contents(&mut self, cancel: &CancelToken) -> Result<Contents, ErrorInfo> {
        self.read(cancel, |_| Ok(()))
    }

    /// Copies the contents into a new file. When this returns, they are on the disk if
    /// `durable` is set.
    pub fn copy_to(
        &mut self,
        path: &Path,
        durable: bool,
        cancel: &CancelToken,
    ) -> Result<Contents, ErrorInfo> {
        let new = || {
            reach(Step::KeepOriginal)?;
            File::create_new(path)
        };
        let mut copy = new().map_err(|error| failed(&error))?;
        let copied = self.read(cancel, |block| copy.write_all(block));
        let copied = copied.and_then(|contents| {
            let flush = || {
                reach(Step::FlushOriginal)?;
                if durable { copy.sync_all() } else { Ok(()) }
            };
            flush().map_err(|error| failed(&error))?;
            // What was read while somebody wrote is worth nothing.
            self.check_unchanged()?;
            Ok(contents)
        });
        if copied.is_err() {
            drop(copy);
            let _ = std::fs::remove_file(path);
        }
        copied
    }

    /// Fails with `changed` unless the path still leads to the file as it was opened.
    pub fn check_unchanged(&self) -> Result<(), ErrorInfo> {
        let same = |metadata: &Metadata| Version::of(metadata) == self.version;
        match look(&self.path) {
            // First, because Windows may say nothing more about a file that was replaced.
            Ok((named, identity)) if !same(&named) || identity != self.identity => {
                Err(ErrorCode::Changed.into())
            }
            Ok(_) => {
                let own = self.file.metadata().map_err(|error| failed(&error))?;
                same(&own).then_some(()).ok_or(ErrorCode::Changed.into())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(ErrorCode::Changed.into()),
            Err(error) => Err(failed(&error)),
        }
    }
}

/// What the system says about the file that has this name now.
fn look(path: &Path) -> io::Result<(Metadata, Option<Identity>)> {
    let file = platform::look(path)?;
    Ok((file.metadata()?, platform::identity(&file)))
}

/// `None` when the location has no such numbers.
fn identity(path: &Path) -> Option<Identity> {
    look(path).ok()?.1
}

/// Where the parts of one exchange lie. The names are noted before the files exist, so that
/// they are cleaned up after a crash.
#[derive(Debug, Clone)]
pub struct Beside {
    pub temporary: PathBuf,
    /// Where Windows moves the old file for the moment of the exchange.
    pub backup: PathBuf,
}

impl Beside {
    /// `None` without a source of random numbers.
    pub fn new(path: &Path) -> Option<Self> {
        let number = random_name()?;
        Some(Self {
            temporary: path.with_file_name(format!("~gf-{number}.tmp")),
            backup: path.with_file_name(format!("~gf-{number}.old")),
        })
    }

    /// For what a database says: nothing else may ever be removed or moved.
    pub fn is_own(path: &Path) -> bool {
        let name = path.file_name().and_then(|name| name.to_str());
        let number = name.and_then(|name| name.strip_prefix("~gf-"));
        let number = number.and_then(|name| {
            let name = name.strip_suffix(".tmp").or(name.strip_suffix(".old"));
            name.filter(|number| number.len() == 16)
        });
        number.is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_hexdigit()))
    }
}

pub fn random_name() -> Option<String> {
    let mut bytes = [0; 8];
    platform::fill_with_random(&mut bytes).ok()?;
    Some(format!("{:016x}", u64::from_be_bytes(bytes)))
}

/// Complete contents under a temporary name. Removed when they are not used.
pub struct Prepared {
    path: PathBuf,
    used: bool,
}

/// How an exchange ended.
#[derive(Debug)]
pub enum Exchanged {
    Yes,
    /// The old file is in its place.
    No(ErrorInfo),
    /// The location no longer answers, or the old file is still under its other name. What
    /// was noted has to stay.
    Unclear(ErrorInfo),
}

/// What a new file consists of.
pub enum New<'a> {
    Bytes(&'a [u8]),
    /// The contents of a kept file, which must be these.
    Kept(&'a Path, Contents),
}

impl Prepared {
    /// Writes the contents to the disk. `modified` is the time that the file shall have.
    pub fn write(path: &Path, new: &New, modified: Option<i64>) -> Result<Self, ErrorInfo> {
        let kept = match new {
            New::Bytes(_) => None,
            // Not `notFound`, which would be said of the file of the user.
            New::Kept(kept, _) => Some(File::open(kept).map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => ErrorCode::Corrupt.into(),
                _ => failed(&error),
            })?),
        };
        let create = || {
            reach(Step::Write)?;
            platform::create_hidden(path)
        };
        let mut file = create().map_err(|error| failed(&error))?;
        let prepared = Self {
            path: path.to_owned(),
            used: false,
        };
        let write = || {
            match (new, kept) {
                (New::Kept(_, expected), Some(mut kept)) => {
                    if copy(&mut kept, &mut file)? != *expected {
                        // Better nothing than something else than the original.
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                }
                (New::Bytes(bytes), _) => file.write_all(bytes)?,
                (New::Kept(..), None) => return Err(io::ErrorKind::NotFound.into()),
            }
            if let Some(modified) = modified {
                file.set_modified(time(modified))?;
            }
            reach(Step::Flush)?;
            file.sync_all()
        };
        match write() {
            Ok(()) => Ok(prepared),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                Err(ErrorCode::Corrupt.into())
            }
            Err(error) => Err(failed(&error)),
        }
    }

    /// Takes the place of the file, which keeps its attributes, rights, further streams and
    /// time of creation. Fails with `changed` when the file is no longer the one that was
    /// read.
    pub fn exchange(mut self, target: Target, beside: &Beside) -> Exchanged {
        if let Err(error) = reach(Step::Check) {
            return Exchanged::No(failed(&error));
        }
        if let Err(error) = target.check_unchanged() {
            return Exchanged::No(error);
        }
        let (path, version, identity) = (target.path.clone(), target.version, target.identity);
        let own = self::identity(&self.path);
        let exchange = || {
            reach(Step::Exchange)?;
            platform::exchange(target, &self.path, &beside.backup)
        };
        if let Err(error) = exchange() {
            put_back(&path, &beside.backup);
            // A server may have done what it was asked for and only its answer was lost.
            let now = look(&path);
            match now.map(|(metadata, identity)| (Version::of(&metadata), identity)) {
                Ok((_, now)) if now.is_some() && now == own => {}
                Ok(now) if now == (version, identity) => return Exchanged::No(failed(&error)),
                _ => return Exchanged::Unclear(failed(&error)),
            }
        }
        self.used = true;
        let _ = std::fs::remove_file(&beside.backup);
        platform::flush_folder(&path);
        Exchanged::Yes
    }

    /// Gives the file the first name that is free: that of the path, or the same with a number.
    pub fn place(mut self, path: &Path) -> Result<PathBuf, ErrorInfo> {
        let stem = path.file_stem().unwrap_or_default().to_owned();
        let extension = path.extension().map(ToOwned::to_owned);
        platform::unhide(&self.path).map_err(|error| failed(&error))?;
        for number in 1..MOST_NAMES {
            let mut name = stem.clone();
            if number > 1 {
                name.push(format!(" ({number})"));
            }
            if let Some(extension) = &extension {
                name.push(".");
                name.push(extension);
            }
            let path = path.with_file_name(name);
            let place = || {
                reach(Step::Place)?;
                platform::rename_without_replacing(&self.path, &path)
            };
            match place() {
                Ok(()) => {
                    self.used = true;
                    platform::flush_folder(&path);
                    return Ok(path);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(failed(&error)),
            }
        }
        Err(ErrorCode::AlreadyExists.into())
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if !self.used {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Windows moves the old file away before it moves the new one to its place, and may fail in
/// between. Whether the old file is in its place again.
pub fn put_back(path: &Path, backup: &Path) -> bool {
    let gone = std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    gone && platform::rename_without_replacing(backup, path).is_ok()
}

fn copy(from: &mut File, to: &mut File) -> io::Result<Contents> {
    let mut block = vec![0; BLOCK];
    let mut hash = Sha256::new();
    let mut length = 0;
    loop {
        let read = match from.read(&mut block) {
            Ok(0) => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            read => read?,
        };
        hash.update(&block[..read]);
        length += read as u64;
        to.write_all(&block[..read])?;
    }
    Ok(Contents {
        length,
        hash: hash.finalize().into(),
    })
}

/// From nanoseconds since 1970, as [`Version`] has them.
fn time(nanoseconds: i64) -> SystemTime {
    let distance = Duration::from_nanos(nanoseconds.unsigned_abs());
    let time = match nanoseconds < 0 {
        true => UNIX_EPOCH.checked_sub(distance),
        false => UNIX_EPOCH.checked_add(distance),
    };
    time.unwrap_or(UNIX_EPOCH)
}

/// When this returns, the new name is on the disk. Never replaces a file.
pub fn rename_durably(from: &Path, to: &Path) -> io::Result<()> {
    platform::rename_without_replacing(from, to)?;
    platform::flush_folder(to);
    Ok(())
}
