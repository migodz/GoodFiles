//! Compresses the files of a version one by one into a package.

use crate::Error;
use gf_install::{ARCHITECTURE, Manifest, PackedFile, Sha256, WINDOW};
use lzma_rust2::{CheckType, FilterType, LzmaOptions, XzOptions, XzWriter};
use sha2::Digest;
use std::fs;
use std::io::Write;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

pub struct Package {
    pub manifest: Manifest,
    /// The compressed files, in the order of their paths.
    pub content: Vec<u8>,
}

/// The same files always give the same package.
pub fn pack(
    folder: &Path,
    version: semver::Version,
    notes: Option<String>,
) -> Result<Package, Error> {
    let mut files = Vec::new();
    find(folder, "", &mut files)?;
    // The largest first, so that none is left for a single thread at the end.
    files.sort_by(|a, b| (b.size, &a.path).cmp(&(a.size, &b.path)));

    let next = AtomicUsize::new(0);
    let work = || {
        let mut packed = Vec::new();
        while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            packed.push(compress(file)?);
        }
        Ok::<_, Error>(packed)
    };
    let threads = thread::available_parallelism().map_or(1, NonZero::get);
    let mut packed = thread::scope(|scope| {
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let mut packed = Vec::new();
        for thread in threads {
            packed.extend(thread.join().map_err(|_| "compressing failed")??);
        }
        Ok::<_, Error>(packed)
    })?;
    packed.sort_by(|(a, _), (b, _)| a.path.cmp(&b.path));

    let mut package = Package {
        manifest: Manifest {
            version,
            architecture: ARCHITECTURE.to_owned(),
            notes,
            files: Vec::new(),
        },
        content: Vec::new(),
    };
    for (mut file, bytes) in packed {
        file.offset = package.content.len() as u64;
        package.content.extend(bytes);
        package.manifest.files.push(file);
    }
    package.manifest.check()?;
    Ok(package)
}

struct Found {
    path: String,
    size: u64,
    from: PathBuf,
}

fn find(folder: &Path, prefix: &str, files: &mut Vec<Found>) -> Result<(), Error> {
    for entry in fs::read_dir(folder).map_err(|error| at(folder, error))? {
        let entry = entry?;
        let from = entry.path();
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| at(&from, "the name is not text"))?;
        let path = format!("{prefix}{name}");
        // Does not follow links: what they point to is not part of the folder.
        let metadata = entry.metadata()?;
        if metadata.is_dir() {
            find(&from, &format!("{path}/"), files)?;
        } else if metadata.is_file() {
            let size = metadata.len();
            files.push(Found { path, size, from });
        } else {
            return Err(at(&from, "neither a file nor a folder"));
        }
    }
    Ok(())
}

fn compress(file: &Found) -> Result<(PackedFile, Vec<u8>), Error> {
    let content = fs::read(&file.from).map_err(|error| at(&file.from, error))?;
    let mut lzma = LzmaOptions::with_preset(9);
    lzma.nice_len = LzmaOptions::NICE_LEN_MAX;
    lzma.dict_size = window(content.len());
    let mut options = XzOptions {
        lzma_options: lzma,
        check_type: CheckType::Crc32,
        ..XzOptions::default()
    };
    if content.starts_with(b"MZ") {
        // Makes the addresses in programs for x64 easier to compress.
        options.prepend_pre_filter(FilterType::BcjX86, 0);
    }
    let mut writer = XzWriter::new(Vec::new(), options)?;
    writer.write_all(&content)?;
    let packed = writer.finish()?;
    let entry = PackedFile {
        path: file.path.clone(),
        size: content.len() as u64,
        sha256: Sha256(sha2::Sha256::digest(&content).into()),
        offset: 0,
        packed: packed.len() as u64,
    };
    Ok((entry, packed))
}

/// More than the file has no use, but costs memory on both sides.
fn window(size: usize) -> u32 {
    u32::try_from(size).map_or(WINDOW, |size| size.clamp(4096, WINDOW).next_power_of_two())
}

pub fn at(path: &Path, error: impl std::fmt::Display) -> Error {
    format!("{}: {error}", path.display()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_file_needs_more_memory_than_installing_allows() {
        let sizes = [0, 4097, WINDOW as usize, WINDOW as usize + 1, usize::MAX];
        assert_eq!(sizes.map(window), [4096, 8192, WINDOW, WINDOW, WINDOW]);
    }
}
