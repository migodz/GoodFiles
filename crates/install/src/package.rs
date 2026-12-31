//! Turns a signed release and the content of its package into an installed version.

use crate::Installation;
use crate::installation::{is_name, patiently};
use crate::manifest::{Manifest, PackedFile, RELEASE, Release, Sha256};
use lzma_rust2::XzReader;
use semver::Version;
use sha2::Digest;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufReader, ErrorKind, Read, Take, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{error, fmt};

/// The largest window that a packed file may use. Reading one takes as much memory.
pub const WINDOW: u32 = 64 << 20;

/// In KiB, with what decompression needs besides the window.
const MEMORY: u32 = (WINDOW >> 10) + 1024;

/// Unchanged files up to this size between two changed ones are read along: a further request
/// takes longer.
const GAP: u64 = 64 << 10;

const CHUNK: usize = 64 << 10;
const PAUSE: Duration = Duration::from_millis(100);

/// Virus scanners look at every new program, and Windows neither renames nor removes a folder
/// with open files. A failure would cost the whole download.
const PATIENCE: Duration = Duration::from_secs(5);

/// Where the package comes from.
pub trait Source {
    /// The bytes from `offset` on. Everything after `length` is ignored, less is a failure.
    ///
    /// Return from every call within a few seconds, with an error when nothing arrives: only
    /// then can the user cancel.
    fn read(&mut self, offset: u64, length: u64) -> io::Result<Box<dyn Read + '_>>;
}

/// In bytes of the package. What the installed versions already have is not part of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    /// Grows when a file of an installed version turns out to be damaged. Final as soon as
    /// `done` is not zero.
    pub total: u64,
    pub done: u64,
}

#[derive(Debug)]
pub enum PackageError {
    /// No trusted key has signed the release.
    Signature,
    /// The release or the package is not what the publisher made. Says where.
    Damaged(String),
    /// This version is installed, and newer than the release.
    Older(Version),
    /// The [`Source`] failed.
    Source(io::Error),
    /// The installation folder failed; [`ErrorKind::StorageFull`] when the disk is full.
    Write(io::Error),
    Cancelled,
}

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Signature => f.write_str("the release has no valid signature"),
            Self::Damaged(what) => write!(f, "damaged: {what}"),
            Self::Older(installed) => write!(f, "older than {installed}, which is installed"),
            Self::Source(error) => write!(f, "the package cannot be read: {error}"),
            Self::Write(error) => write!(f, "the version cannot be written: {error}"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl error::Error for PackageError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Source(error) | Self::Write(error) => Some(error),
            _ => None,
        }
    }
}

/// For the one who waits, and may cancel. Shared by what reads the package and what writes the
/// files: either can take long without the other.
struct Reporter<'a> {
    call: RefCell<&'a mut dyn FnMut(Progress) -> ControlFlow<()>>,
    progress: Cell<Progress>,
}

impl Reporter<'_> {
    /// These are the files that have to come from the package.
    fn expect(&self, missing: &[&PackedFile]) {
        self.progress.set(Progress {
            total: download_size(missing),
            done: 0,
        });
    }

    fn report(&self) -> Result<(), PackageError> {
        match (self.call.borrow_mut())(self.progress.get()) {
            ControlFlow::Continue(()) => Ok(()),
            ControlFlow::Break(()) => Err(PackageError::Cancelled),
        }
    }
}

impl Installation {
    /// Puts the release into `versions` and returns its name there. Nothing else changes: the
    /// caller stores the name in the [`crate::State`]. Until then, [`Installation::tidy`] may
    /// remove the version again, which only means that it has to be prepared once more.
    ///
    /// Refuses to go back to a version before [`Installation::installed_version`]: its signature
    /// is still valid, so whoever controls the source could bring back what an update repaired.
    /// Whether to install the same version again, or one that [`crate::State::has_failed`], is
    /// up to the caller.
    ///
    /// Files that an installed version already has are copied, the others come from the
    /// package. Without a complete result, nothing stays behind. `progress` is called at least
    /// every 64 KiB that are read or written, and while this waits for another process that
    /// prepares a version. When other programs have files open, it can pause for a few seconds.
    ///
    /// When this version is already there but damaged, the new one is called `1.2.0+2`: the
    /// damaged one may be running.
    pub fn prepare(
        &self,
        release: &Release,
        source: &mut dyn Source,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<String, PackageError> {
        use PackageError::Write;

        let reporter = Reporter {
            call: RefCell::new(progress),
            progress: Cell::default(),
        };
        let manifest = release.manifest();
        fs::create_dir_all(self.versions()).map_err(Write)?;
        let _preparing = loop {
            match self.preparing().map_err(Write)? {
                Some(lock) => break lock,
                None => reporter.report()?,
            }
            std::thread::sleep(PAUSE);
        };

        let installed = self.installed_version().map_err(Write)?;
        if let Some(installed) = installed.filter(|installed| *installed > manifest.version) {
            return Err(PackageError::Older(installed));
        }

        let mut repair = 1;
        let name = loop {
            let name = match repair {
                1 => manifest.version.to_string(),
                _ => format!("{}+{repair}", manifest.version),
            };
            let folder = self.version(&name);
            if !folder.try_exists().map_err(Write)? {
                let unfinished = format!("~{name}");
                let is_free = self.owner(&unfinished).is_removable()
                    || !self.version(&unfinished).try_exists().map_err(Write)?;
                if is_free {
                    break name;
                }
                repair += 1;
                continue;
            }
            if is_intact(&folder, release, &reporter)? {
                return Ok(name);
            }
            repair += 1;
        };

        let unfinished = Unfinished::new(self, &format!("~{name}")).map_err(Write)?;
        let folder = &unfinished.0;
        // First of all, because it tells whose the folder is if this is interrupted.
        let mut file = File::create_new(folder.join(RELEASE)).map_err(Write)?;
        file.write_all(release.envelope())
            .and_then(|()| file.sync_all())
            .map_err(Write)?;
        drop(file);
        for file in &manifest.files {
            if let Some(parent) = folder.join(&file.path).parent() {
                fs::create_dir_all(parent).map_err(Write)?;
            }
        }
        let missing = self.copy_installed(manifest, folder, &reporter)?;
        unpack(&missing, folder, source, &reporter)?;
        patiently(PATIENCE, || fs::rename(folder, self.version(&name))).map_err(Write)?;
        Ok(name)
    }

    /// Held while a version is being prepared, which can take many minutes. Unlike
    /// [`Installation::lock`], it does not keep the application from starting. `None` while
    /// another process has it.
    pub(crate) fn preparing(&self) -> io::Result<Option<File>> {
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root().join("prepare.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Copies what the installed versions have. Returns the other files, in the order of the
    /// package.
    fn copy_installed<'a>(
        &self,
        manifest: &'a Manifest,
        folder: &Path,
        reporter: &Reporter,
    ) -> Result<Vec<&'a PackedFile>, PackageError> {
        let installed = self.installed_files();
        let (copies, mut missing): (Vec<_>, Vec<_>) = manifest
            .files
            .iter()
            .partition(|file| installed.contains_key(&file.sha256));
        reporter.expect(&missing);
        for file in copies {
            let mut copied = false;
            for from in installed.get(&file.sha256).into_iter().flatten() {
                // Files may be damaged or gone since they were installed.
                let Ok(mut content) = File::open(from) else {
                    continue;
                };
                match write(&mut content, file, folder, reporter) {
                    Err(error @ (PackageError::Write(_) | PackageError::Cancelled)) => {
                        return Err(error);
                    }
                    Err(_) => {}
                    Ok(()) => {
                        copied = true;
                        break;
                    }
                }
            }
            if !copied {
                missing.push(file);
                reporter.expect(&missing);
            }
        }
        missing.sort_by_key(|file| file.offset);
        Ok(missing)
    }

    /// Where files with this content should be, according to the installed versions.
    fn installed_files(&self) -> HashMap<Sha256, Vec<PathBuf>> {
        let mut files = HashMap::<_, Vec<_>>::new();
        for entry in fs::read_dir(self.versions())
            .into_iter()
            .flatten()
            .flatten()
        {
            let folder = entry.path();
            if !entry.file_name().to_str().is_some_and(is_name) {
                continue;
            }
            let manifest = fs::read(folder.join(RELEASE))
                .ok()
                .and_then(|envelope| Release::unverified(&envelope).ok());
            for file in manifest.into_iter().flat_map(|manifest| manifest.files) {
                files
                    .entry(file.sha256)
                    .or_default()
                    .push(folder.join(file.path));
            }
        }
        files
    }
}

/// The folder of a version that is not complete. Its name is not one of a version, so nothing
/// starts it, and it goes away with this value unless it was renamed.
struct Unfinished(PathBuf);

impl Unfinished {
    fn new(installation: &Installation, name: &str) -> io::Result<Self> {
        let folder = installation.version(name);
        patiently(PATIENCE, || {
            if installation.owner(name).is_removable() {
                installation.remove(name)?;
            }
            fs::create_dir(&folder)
        })?;
        Ok(Self(folder))
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn is_intact(folder: &Path, release: &Release, reporter: &Reporter) -> Result<bool, PackageError> {
    if fs::read(folder.join(RELEASE)).ok().as_deref() != Some(release.envelope()) {
        return Ok(false);
    }
    for file in &release.manifest().files {
        let Ok(mut content) = File::open(folder.join(&file.path)) else {
            return Ok(false);
        };
        match copy(&mut content, file, &mut io::sink(), reporter) {
            Ok(()) => {}
            Err(PackageError::Cancelled) => return Err(PackageError::Cancelled),
            Err(_) => return Ok(false),
        }
    }
    Ok(true)
}

/// Files that follow each other in the package, with few others between them.
fn runs<'a>(files: &'a [&'a PackedFile]) -> impl Iterator<Item = (u64, u64, &'a [&'a PackedFile])> {
    files
        .chunk_by(|file, next| next.offset - (file.offset + file.packed) <= GAP)
        .filter_map(|run| {
            let (first, last) = (run.first()?, run.last()?);
            Some((first.offset, last.offset + last.packed - first.offset, run))
        })
}

fn download_size(files: &[&PackedFile]) -> u64 {
    let mut files = files.to_vec();
    files.sort_by_key(|file| file.offset);
    runs(&files).map(|(_, length, _)| length).sum()
}

fn unpack(
    files: &[&PackedFile],
    folder: &Path,
    source: &mut dyn Source,
    reporter: &Reporter,
) -> Result<(), PackageError> {
    reporter.expect(files);
    for (start, length, run) in runs(files) {
        let stream = source.read(start, length).map_err(PackageError::Source)?;
        let input = Watched {
            input: stream.take(length),
            reporter,
            failure: None,
        };
        let mut input = BufReader::with_capacity(CHUNK, input);
        let mut position = start;
        for file in run {
            // When this fails, so does everything that is read after it.
            let _ = io::copy(
                &mut input.by_ref().take(file.offset - position),
                &mut io::sink(),
            );
            let mut packed = input.by_ref().take(file.packed);
            let mut content = XzReader::new_mem_limit(&mut packed, false, MEMORY);
            let written = write(&mut content, file, folder, reporter);
            drop(content);
            let unread = packed.limit();
            input.get_mut().outcome(written)?;
            if unread > 0 {
                return Err(damaged(file));
            }
            position = file.offset + file.packed;
        }
    }
    Ok(())
}

fn write(
    content: &mut dyn Read,
    file: &PackedFile,
    folder: &Path,
    reporter: &Reporter,
) -> Result<(), PackageError> {
    // Overwrites what a damaged copy left.
    let mut output = File::create(folder.join(&file.path)).map_err(PackageError::Write)?;
    copy(content, file, &mut output, reporter)?;
    output.sync_all().map_err(PackageError::Write)
}

/// Reads no more than the file should have, whatever the content claims.
fn copy(
    content: &mut dyn Read,
    file: &PackedFile,
    output: &mut dyn Write,
    reporter: &Reporter,
) -> Result<(), PackageError> {
    let mut hash = sha2::Sha256::new();
    let mut left = file.size;
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = match content.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return Err(damaged(file)),
        };
        left = left.checked_sub(read as u64).ok_or_else(|| damaged(file))?;
        let bytes = chunk.get(..read).unwrap_or_default();
        hash.update(bytes);
        output.write_all(bytes).map_err(PackageError::Write)?;
        reporter.report()?;
    }
    if left > 0 || hash.finalize() != file.sha256.0 {
        return Err(damaged(file));
    }
    Ok(())
}

fn damaged(file: &PackedFile) -> PackageError {
    PackageError::Damaged(file.path.clone())
}

/// The input from a [`Source`]. Reports every read, and keeps the reason when one fails: the
/// decompression only passes on that something was wrong.
struct Watched<'a, 'b> {
    /// Its limit is what the source still has to deliver.
    input: Take<Box<dyn Read + 'a>>,
    reporter: &'a Reporter<'b>,
    failure: Option<PackageError>,
}

impl Watched<'_, '_> {
    fn step(&mut self, buffer: &mut [u8]) -> Result<usize, PackageError> {
        let read = loop {
            match self.input.read(buffer) {
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                result => break result.map_err(PackageError::Source)?,
            }
        };
        if read == 0 && self.input.limit() > 0 {
            return Err(PackageError::Source(ErrorKind::UnexpectedEof.into()));
        }
        let mut progress = self.reporter.progress.get();
        progress.done += read as u64;
        self.reporter.progress.set(progress);
        self.reporter.report()?;
        Ok(read)
    }

    /// The reason for the result, when there is one.
    fn outcome(&mut self, result: Result<(), PackageError>) -> Result<(), PackageError> {
        self.failure.take().map_or(result, Err)
    }
}

impl Read for Watched<'_, '_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.failure.is_none() {
            match self.step(buffer) {
                Ok(read) => return Ok(read),
                Err(failure) => self.failure = Some(failure),
            }
        }
        Err(ErrorKind::Other.into())
    }
}
