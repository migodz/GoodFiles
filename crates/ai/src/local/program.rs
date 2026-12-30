//! The files of the program that runs the model. Nothing is started that is not known.

use super::catalog::ProgramFile;
use super::{digest, failure, system};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{CancelToken, Result};
use std::fs::{self, File};
use std::io::{self, BufReader, ErrorKind, Read, Write};
use std::path::Path;
use zip::ZipArchive;

/// Whether everything seems to be there, without reading it.
pub fn is_present(folder: &Path, files: &[ProgramFile]) -> bool {
    files
        .iter()
        .all(|file| super::length(&folder.join(file.name)) == file.bytes)
}

/// Takes `files` out of the archive into a new folder. Only these names are looked for, so the
/// archive cannot decide where anything is written. `false` when it is not as expected.
pub fn extract(
    archive: &Path,
    files: &[ProgramFile],
    to: &Path,
    cancel: &CancelToken,
) -> Result<bool> {
    let failed = |error: io::Error| ErrorInfo::from_io(&error).at(to.to_string_lossy());
    let archive = File::open(archive).map_err(failed)?;
    let Ok(mut archive) = ZipArchive::new(BufReader::new(archive)) else {
        return Ok(false);
    };
    fs::create_dir(to).map_err(failed)?;
    for file in files {
        let Ok(entry) = archive.by_name(file.name) else {
            return Ok(false);
        };
        let target = File::create_new(to.join(file.name)).map_err(failed)?;
        let copy = Copy {
            from: entry.take(file.bytes + 1),
            to: target,
        };
        match digest(copy, cancel) {
            Ok(digest) if digest == file.sha256 => {}
            // A damaged archive shows as either.
            Ok(_) => return Ok(false),
            Err(error) if error.code == ErrorCode::Internal => return Ok(false),
            Err(error) => return Err(error.at(to.to_string_lossy())),
        }
    }
    Ok(true)
}

/// Writes down what is read from it.
struct Copy<R> {
    from: R,
    to: File,
}

impl<R: Read> Read for Copy<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // Told apart from a failure to write.
        let read = self.from.read(buffer);
        let read = read.map_err(|_| ErrorKind::InvalidData)?;
        self.to.write_all(&buffer[..read])?;
        Ok(read)
    }
}

/// Makes sure that the folder contains exactly `files`, unchanged. They stay so for as long as
/// the result is held. Libraries are loaded by their names, so one too many is just as bad.
pub fn check(folder: &Path, files: &[ProgramFile], cancel: &CancelToken) -> Result<Vec<File>> {
    let failed = |error| unreadable(&error, folder);
    let held = files
        .iter()
        .map(|file| {
            let open = system::open_unchanging(&folder.join(file.name)).map_err(failed)?;
            if digest(&open, cancel)? == file.sha256 {
                Ok(open)
            } else {
                Err(ErrorCode::VerificationFailed.into())
            }
        })
        .collect::<Result<Vec<_>>>()?;
    for entry in fs::read_dir(folder).map_err(failed)? {
        let name = entry.map_err(failed)?.file_name();
        if !files.iter().any(|file| name == file.name) {
            return Err(ErrorCode::VerificationFailed.into());
        }
    }
    Ok(held)
}

pub(super) fn unreadable(error: &io::Error, folder: &Path) -> ErrorInfo {
    match error.kind() {
        ErrorKind::NotFound => ErrorCode::VerificationFailed.into(),
        _ => failure(error).at(folder.to_string_lossy()),
    }
}
