use super::{count_one, expect, size, walk};
use crate::disk::ItemKind;
use crate::paths::{failed, shown};
use crate::transfer::{Found, Phase};
use crate::work::{Tools, Work, take_chosen};
use gf_contracts::ops::{ChecksumAlgorithm, FileChecksum};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

/// Calculates the checksum of every file among the items and inside the folders among them.
pub struct Checksum {
    items: Vec<PathBuf>,
    algorithm: ChecksumAlgorithm,
}

/// Large enough that a hard disk rarely has to move between two files.
const PIECE: usize = 1 << 20;

impl Checksum {
    pub fn new(items: Vec<PathBuf>, algorithm: ChecksumAlgorithm) -> Self {
        Self { items, algorithm }
    }

    fn of(&self, tools: &Tools<'_>, path: &Path, piece: &mut [u8]) -> Result<String> {
        tools.control.check()?;
        tools.watch.current(path);
        let failed = |e: std::io::Error| failed(&e, path);
        let mut file = open(path).map_err(failed)?;
        let mut hash = Hash::new(self.algorithm)?;
        let mut bytes = 0;
        let mut read = || -> Result<()> {
            loop {
                match file.read(piece) {
                    Ok(0) => return Ok(()),
                    Ok(length) => {
                        hash.add(&piece[..length])?;
                        bytes += length as u64;
                        tools.control.moved(length as u64)?;
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) => return Err(failed(e)),
                }
            }
        };
        if let Err(error) = read() {
            tools.control.forget(bytes);
            return Err(error);
        }
        let digest = hash.finish()?;
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

impl Work for Checksum {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        let mut errors = vec![];
        let mut found = vec![];
        tools.watch.phase(Phase::Preparing);
        for item in std::mem::take(&mut self.items) {
            let facts = tools.disk.facts(&item).and_then(|facts| {
                if let ItemKind::Link { folder: false } = facts.kind {
                    // What the user sees when opening it.
                    let target = std::fs::metadata(&item)?.len();
                    return Ok(crate::disk::Facts {
                        kind: ItemKind::File,
                        size: target,
                        ..facts
                    });
                }
                Ok(facts)
            });
            match facts {
                Ok(facts) if facts.kind == (ItemKind::Link { folder: true }) => {
                    // What it leads to is not what was chosen, and can contain this link again.
                    count_one(tools);
                    errors.push(ErrorInfo::new(ErrorCode::Unsupported).at(shown(&item)));
                    self.items.push(item);
                }
                Ok(facts) => {
                    expect(tools, &item, &facts, size)?;
                    found.push((item, facts));
                }
                Err(e) => {
                    count_one(tools);
                    errors.push(failed(&e, &item));
                    self.items.push(item);
                }
            }
        }
        tools.watch.phase(Phase::Running);
        let mut piece = vec![0; PIECE];
        let mut again = vec![];
        for (item, facts) in found {
            let unread = walk(tools, &item, &facts, &mut |path, facts| {
                if facts.kind == ItemKind::File {
                    match self.of(tools, path, &mut piece) {
                        Ok(value) => tools.watch.found(Found::Checksum(
                            self.algorithm,
                            FileChecksum {
                                path: shown(path),
                                value,
                            },
                        )),
                        Err(error) if error.code == ErrorCode::Cancelled => return Err(error),
                        Err(error) => {
                            tools.watch.total(0, -size(facts));
                            errors.push(error.at(shown(path)));
                            again.push(path.to_owned());
                        }
                    }
                }
                tools.control.finished_item();
                Ok(())
            })?;
            for (folder, error) in unread {
                again.push(folder);
                errors.push(error);
            }
        }
        self.items.extend(again);
        Ok(errors)
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        Some(Box::new(Self {
            items: take_chosen(&mut self.items, chosen),
            algorithm: self.algorithm,
        }))
    }
}

/// Tells Windows to read ahead.
#[cfg(windows)]
fn open(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::FILE_FLAG_SEQUENTIAL_SCAN;
    let mut options = File::options();
    options.read(true).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN.0);
    options.open(path)
}

#[cfg(not(windows))]
fn open(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

#[cfg(windows)]
pub(super) use system::Hash;

/// The implementation that Windows brings along, which uses the special instructions of the
/// processor.
#[cfg(windows)]
mod system {
    use super::*;
    use windows::Win32::Security::Cryptography::{
        BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_MD5_ALG_HANDLE, BCRYPT_SHA1_ALG_HANDLE,
        BCRYPT_SHA256_ALG_HANDLE, BCRYPT_SHA512_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash,
        BCryptFinishHash, BCryptHashData,
    };

    pub struct Hash {
        handle: BCRYPT_HASH_HANDLE,
        length: usize,
    }

    impl Hash {
        pub fn new(algorithm: ChecksumAlgorithm) -> Result<Self> {
            let (provider, length): (BCRYPT_ALG_HANDLE, usize) = match algorithm {
                ChecksumAlgorithm::Md5 => (BCRYPT_MD5_ALG_HANDLE, 16),
                ChecksumAlgorithm::Sha1 => (BCRYPT_SHA1_ALG_HANDLE, 20),
                ChecksumAlgorithm::Sha256 => (BCRYPT_SHA256_ALG_HANDLE, 32),
                ChecksumAlgorithm::Sha512 => (BCRYPT_SHA512_ALG_HANDLE, 64),
            };
            let mut handle = BCRYPT_HASH_HANDLE::default();
            // SAFETY: The handle is destroyed once, when this value is dropped. Windows
            // allocates the object itself.
            unsafe { BCryptCreateHash(provider, &mut handle, None, None, 0) }
                .ok()
                .map_err(|e| crate::com::failed(&e))?;
            Ok(Self { handle, length })
        }

        pub fn add(&mut self, bytes: &[u8]) -> Result<()> {
            // SAFETY: The handle is valid until it is dropped.
            unsafe { BCryptHashData(self.handle, bytes, 0) }
                .ok()
                .map_err(|e| crate::com::failed(&e))
        }

        pub fn finish(self) -> Result<Vec<u8>> {
            let mut digest = vec![0; self.length];
            // SAFETY: As above; the length is the one that belongs to the algorithm.
            unsafe { BCryptFinishHash(self.handle, &mut digest, 0) }
                .ok()
                .map_err(|e| crate::com::failed(&e))?;
            Ok(digest)
        }
    }

    impl Drop for Hash {
        fn drop(&mut self) {
            // SAFETY: Created by `new` and not used after this.
            let _ = unsafe { BCryptDestroyHash(self.handle) };
        }
    }
}

/// Stands in for the real one in tests of everything around it: the sum of all bytes.
#[cfg(not(windows))]
pub(super) struct Hash(u32);

#[cfg(not(windows))]
impl Hash {
    pub fn new(_algorithm: ChecksumAlgorithm) -> Result<Self> {
        if cfg!(test) {
            Ok(Self(0))
        } else {
            Err(ErrorCode::Unsupported.into())
        }
    }

    pub fn add(&mut self, bytes: &[u8]) -> Result<()> {
        self.0 = bytes
            .iter()
            .fold(self.0, |sum, byte| sum.wrapping_add((*byte).into()));
        Ok(())
    }

    pub fn finish(self) -> Result<Vec<u8>> {
        Ok(self.0.to_be_bytes().into())
    }
}
