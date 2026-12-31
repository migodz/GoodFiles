use super::steady::{Steady, again, patiently};
use super::system::{self, FOLDER, KEPT};
use super::threads::Signals;
use super::{BUFFER, Data, Entry, Format, Kind, Visit, read, receive, sevenz, stopped, tar, zip};
use crate::control::Control;
use crate::names;
use crate::paths::{failed, shown};
use flate2::Crc;
use gf_contracts::ops::CompressionLevel;
use gf_contracts::{ErrorCode, ErrorInfo, Secret};
use gf_runtime::Result;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File, Metadata};
use std::io::{self, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

#[derive(Debug, Default)]
pub struct Packed {
    pub files: usize,
    /// Items that are not in the archive.
    pub failed: Vec<ErrorInfo>,
}

/// Packs files and folders into the new file `output`, whose name does not matter.
///
/// Items that cannot be read or change in the meantime are left out and reported. The finished
/// archive is read back and compared with what was read from the disk, so an archive that is
/// reported as finished can be unpacked. It still has to be flushed. After an error there is no
/// file.
///
/// Waits when the drive is full or a connection is lost. `without` is an earlier archive that is
/// not packed when it is in one of the folders.
///
/// With a password, ZIP and 7z use AES-256. 7z also hides the names; ZIP cannot. TAR has no
/// encryption.
pub fn pack(
    items: &[PathBuf],
    output: &Path,
    format: Format,
    level: CompressionLevel,
    password: Option<&Secret>,
    control: &Control,
    without: Option<&Path>,
) -> Result<Packed> {
    let password = password.filter(|password| !password.0.is_empty());
    match (format, password) {
        (Format::Zip | Format::SevenZip, _) | (Format::Tar(_), None) => {}
        _ => return Err(ErrorCode::Unsupported.into()),
    }
    let mut found = Found::default();
    found.collect(items, output, without, control)?;
    let sizes = found.items.iter().map(|item| item.stat.size);
    let rest = Arc::new(AtomicU64::new(sizes.sum()));
    let file = Steady::create(output, control, rest.clone()).map_err(|e| failed(&e, output))?;
    let job = Job {
        rest,
        ..Job::new(&found.items, output, level, password, control)
    };
    let signals = job.signals.clone();
    let result = signals.follow(control, || write(&job, file, format));
    let result = result.and_then(|()| job.verify(format, password));
    if let Err(error) = result {
        let _ = fs::remove_file(output);
        // Ends the work of the libraries as an error of the file.
        control.check()?;
        return Err(error);
    }
    let mut packed = Packed {
        failed: found.failed,
        ..Packed::default()
    };
    for (item, state) in found.items.iter().zip(job.states.into_inner()) {
        match state {
            State::Failed(error) => packed.failed.push(error),
            _ if item.folder => {}
            _ => packed.files += 1,
        }
    }
    Ok(packed)
}

fn write(job: &Job<'_>, file: Steady<'_>, format: Format) -> Result<()> {
    let file = BufWriter::with_capacity(BUFFER, file);
    let file = match format {
        Format::Zip => zip::write(job, file)?,
        Format::SevenZip => sevenz::write(job, file)?,
        Format::Tar(filter) => tar::write(job, file, filter)?,
        Format::Rar | Format::Single(_) => return Err(ErrorCode::Unsupported.into()),
    };
    let mut file = file
        .into_inner()
        .map_err(|e| failed(e.error(), job.output))?;
    // An item that was given up can leave its data behind the end.
    let end = file.stream_position();
    end.and_then(|end| file.file().set_len(end))
        .map_err(|e| failed(&e, job.output))
}

pub struct Item {
    path: PathBuf,
    /// Path in the archive.
    pub name: String,
    pub folder: bool,
    pub stat: Stat,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub attributes: u32,
}

impl Stat {
    fn of(data: &Metadata) -> Self {
        let folder = data.is_dir();
        Self {
            size: if folder { 0 } else { data.len() },
            modified: data.modified().ok(),
            attributes: system::attributes(data) | if folder { FOLDER } else { 0 },
        }
    }
}

#[derive(Default)]
struct Found {
    items: Vec<Item>,
    failed: Vec<ErrorInfo>,
}

impl Found {
    fn collect(
        &mut self,
        items: &[PathBuf],
        output: &Path,
        without: Option<&Path>,
        control: &Control,
    ) -> Result<()> {
        // Search results can have the same name in different folders.
        let mut taken = HashSet::new();
        let mut waiting = Vec::new();
        for path in items {
            let Some(own) = path.file_name() else {
                self.failed
                    .push(ErrorInfo::new(ErrorCode::InvalidRequest).at(shown(path)));
                continue;
            };
            let folder = path.is_dir();
            let mut name = own.to_owned();
            let mut number = 2;
            while !taken.insert(names::key(&name)) {
                name = names::numbered(own, folder, number);
                number += 1;
            }
            waiting.push((path.clone(), None, name));
        }
        waiting.reverse();
        while let Some((path, parent, name)) = waiting.pop() {
            control.check()?;
            // The new archive may be inside a folder that is being packed, in a folder of its own.
            let own = names::is_temporary(&name)
                && (output.parent()).is_some_and(|staging| is_same(staging, &path));
            if path == output || own || without.is_some_and(|other| is_same(other, &path)) {
                continue;
            }
            match self.add(&path, parent.as_deref(), &name, control) {
                Ok(Some(folder)) => {
                    let children = again(control, &path, || {
                        fs::read_dir(&path)?.collect::<io::Result<Vec<_>>>()
                    });
                    match children {
                        Ok(mut children) => {
                            children.sort_by_cached_key(fs::DirEntry::file_name);
                            waiting.extend(children.into_iter().rev().map(|child| {
                                (child.path(), Some(folder.clone()), child.file_name())
                            }))
                        }
                        Err(e) => self.failed.push(failed(&e, &path)),
                    }
                }
                Ok(None) => {}
                Err(error) => self.failed.push(error),
            }
        }
        Ok(())
    }

    /// Returns the path in the archive if the item is a folder.
    fn add(
        &mut self,
        path: &Path,
        parent: Option<&str>,
        name: &OsStr,
        control: &Control,
    ) -> Result<Option<String>> {
        let data = again(control, path, || fs::symlink_metadata(path));
        let data = data.map_err(|e| failed(&e, path))?;
        let refused = |code| Err(ErrorInfo::new(code).at(shown(path)));
        // Following links could pack the same files again and again.
        if !data.is_file() && !data.is_dir() {
            return refused(ErrorCode::Unsupported);
        }
        let name = match name.to_str() {
            Some(name) if !name.contains('\\') => name,
            _ => return refused(ErrorCode::InvalidName),
        };
        let name = parent.map_or_else(|| name.to_owned(), |parent| format!("{parent}/{name}"));
        self.items.push(Item {
            path: path.to_owned(),
            name: name.clone(),
            folder: data.is_dir(),
            stat: Stat::of(&data),
        });
        Ok(data.is_dir().then_some(name))
    }
}

/// Whether two paths, which can go through links, lead to one item.
fn is_same(a: &Path, b: &Path) -> bool {
    let key = |path: &Path| path.file_name().map(names::key);
    let real = |path: &Path| fs::canonicalize(path).ok();
    a == b || (key(a) == key(b) && real(a).is_some_and(|a| Some(a) == real(b)))
}

/// What the writers of all formats share.
pub struct Job<'a> {
    pub items: &'a [Item],
    pub level: CompressionLevel,
    pub password: Option<&'a str>,
    output: &'a Path,
    control: &'a Control,
    states: RefCell<Vec<State>>,
    /// Why a [`Source`] ended the work of a library.
    fault: RefCell<Option<Fault>>,
    /// Bytes read since the last call of [`Job::keep`].
    unsure: Cell<u64>,
    /// Bytes that are still to be read.
    rest: Arc<AtomicU64>,
    /// For encoders with threads of their own.
    pub signals: Signals,
}

#[derive(Clone)]
enum State {
    Waiting,
    /// Size and checksum of what was read.
    Read(u64, u32),
    Failed(ErrorInfo),
}

enum Fault {
    /// Only this item is affected.
    Item(usize, ErrorInfo),
    /// The archive cannot be finished.
    Archive(ErrorInfo),
}

impl<'a> Job<'a> {
    fn new(
        items: &'a [Item],
        output: &'a Path,
        level: CompressionLevel,
        password: Option<&'a Secret>,
        control: &'a Control,
    ) -> Self {
        Self {
            items,
            level,
            password: password.map(|password| password.0.as_str()),
            output,
            control,
            states: RefCell::new(vec![State::Waiting; items.len()]),
            fault: RefCell::default(),
            unsure: Cell::default(),
            rest: Arc::default(),
            signals: Signals::default(),
        }
    }

    /// How much there is to read, as far as that is known.
    pub fn size(&self) -> u64 {
        self.items.iter().map(|item| item.stat.size).sum()
    }

    pub fn check(&self) -> Result<()> {
        self.control.check()
    }

    pub fn is_failed(&self, index: usize) -> bool {
        matches!(self.states.borrow()[index], State::Failed(_))
    }

    /// What was read so far is in the archive for good.
    pub fn keep(&self) {
        self.unsure.set(0);
    }

    /// A library gave up. Fails unless this is about an item, which is then left out. What was
    /// read since the last call of [`Job::keep`] has to be read again.
    pub fn leave_out(&self, error: impl FnOnce() -> io::Error) -> Result<()> {
        match self.fault.take() {
            Some(Fault::Item(index, error)) => {
                self.fail(index, error);
                let unsure = self.unsure.take();
                self.control.forget(unsure);
                self.rest.fetch_add(unsure, Ordering::Relaxed);
                Ok(())
            }
            Some(Fault::Archive(error)) => Err(error),
            None => Err(failed(&error(), self.output)),
        }
    }

    pub fn failed(&self, error: &io::Error) -> ErrorInfo {
        failed(error, self.output)
    }

    fn open(&self, index: usize) -> Result<Source<'_>> {
        let path = &self.items[index].path;
        let file = again(self.control, path, || system::open_source(path));
        let file = file.map_err(|e| failed(&e, path))?;
        let data = file.metadata().map_err(|e| failed(&e, path))?;
        if !data.is_file() {
            return Err(ErrorInfo::new(ErrorCode::Changed).at(shown(path)));
        }
        Ok(Source {
            job: self,
            index,
            stat: Stat::of(&data),
            file: Some(file),
            size: 0,
            crc: Crc::new(),
        })
    }

    /// Opens a file with its current size and date. `None`: it is left out.
    pub fn source(&self, index: usize) -> Option<Source<'_>> {
        self.open(index)
            .map_err(|error| self.fail(index, error))
            .ok()
    }

    /// Like [`Job::source`] in the middle of the work of a library: a file that is not as `stat`
    /// says ends it.
    pub fn source_like(&self, index: usize, stat: Stat) -> io::Result<Source<'_>> {
        let changed = || ErrorInfo::new(ErrorCode::Changed).at(shown(&self.items[index].path));
        let source = self.open(index);
        let source = source.and_then(|s| {
            if s.stat == stat {
                Ok(s)
            } else {
                Err(changed())
            }
        });
        source.map_err(|error| {
            *self.fault.borrow_mut() = Some(Fault::Item(index, error));
            stopped()
        })
    }

    /// The current size and date of a file. `None`: it is left out.
    pub fn stat(&self, index: usize) -> Option<Stat> {
        let path = &self.items[index].path;
        let data = again(self.control, path, || fs::symlink_metadata(path));
        let data = data.map_err(|e| self.fail(index, failed(&e, path)));
        data.ok().map(|data| Stat::of(&data))
    }

    fn fail(&self, index: usize, error: ErrorInfo) {
        self.states.borrow_mut()[index] = State::Failed(error);
    }

    /// Reads the finished archive and compares it with what was read from the disk.
    fn verify(&self, format: Format, password: Option<&Secret>) -> Result<()> {
        let states = self.states.borrow();
        let mut check = Check {
            expected: HashMap::new(),
            control: self.control,
        };
        for (item, state) in self.items.iter().zip(states.iter()) {
            match state {
                State::Failed(_) => {}
                State::Read(size, crc) => {
                    check.expected.insert(&item.name, Some((*size, *crc)));
                }
                State::Waiting if item.folder => {
                    check.expected.insert(&item.name, None);
                }
                State::Waiting => return Err(ErrorCode::Internal.into()),
            }
        }
        read(
            self.output,
            format,
            password,
            (self.control, true),
            &mut check,
        )?;
        if check.expected.is_empty() {
            Ok(())
        } else {
            Err(ErrorInfo::new(ErrorCode::VerificationFailed).at(shown(self.output)))
        }
    }
}

struct Check<'a> {
    /// Size and checksum by path, `None` for a folder.
    expected: HashMap<&'a str, Option<(u64, u32)>>,
    control: &'a Control,
}

impl Visit for Check<'_> {
    fn wants(&self, _entry: &Entry) -> bool {
        true
    }

    fn entry(&mut self, entry: &Entry, data: &mut Data<'_>) -> Result<()> {
        let mut crc = Crc::new();
        let mut size = 0;
        if entry.kind == Kind::File {
            let result = receive(data, &mut |data| {
                crc.update(data);
                size += data.len() as u64;
                self.control.check()
            });
            result.map_err(|error| match error.code {
                ErrorCode::Corrupt => ErrorCode::VerificationFailed.into(),
                _ => error,
            })?;
        }
        let found = (entry.kind == Kind::File).then(|| (size, crc.sum()));
        if self.expected.remove(entry.path.as_str()) == Some(found) {
            Ok(())
        } else {
            Err(ErrorCode::VerificationFailed.into())
        }
    }
}

/// A file while it is being packed.
pub struct Source<'a> {
    job: &'a Job<'a>,
    index: usize,
    pub stat: Stat,
    /// `None` at the end.
    file: Option<File>,
    size: u64,
    crc: Crc,
}

impl Read for Source<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.next(buffer).map_err(|fault| {
            *self.job.fault.borrow_mut() = Some(fault);
            stopped()
        })
    }
}

impl Source<'_> {
    fn next(&mut self, buffer: &mut [u8]) -> std::result::Result<usize, Fault> {
        let Some(file) = &mut self.file else {
            return Ok(0);
        };
        let path = &self.job.items[self.index].path;
        let on_item = |error| Fault::Item(self.index, error);
        let control = self.job.control;
        let length = loop {
            let error = match file.read(buffer) {
                Ok(length) => break length,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => failed(&e, path),
            };
            if error.code != ErrorCode::Offline {
                return Err(on_item(error));
            }
            // Waits, and opens the file again. Whether it is still the same shows at its end.
            let mut first = Some(error);
            *file = patiently(control, path, || match first.take() {
                Some(error) => Err(error),
                None => {
                    let mut file = system::open_source(path).map_err(|e| failed(&e, path))?;
                    let there = file.seek(SeekFrom::Start(self.size));
                    there.map(|_| file).map_err(|e| failed(&e, path))
                }
            })
            .map_err(|error| match error.code {
                ErrorCode::Cancelled => Fault::Archive(error),
                _ => on_item(error),
            })?;
        };
        self.size += length as u64;
        let changed = if length > 0 {
            self.size > self.stat.size
        } else {
            // The size and the date are written into the archive before the content.
            let now = file.metadata().map_err(|e| on_item(failed(&e, path)))?;
            let now = Stat::of(&now);
            self.size != self.stat.size || now.modified != self.stat.modified
        };
        if changed {
            let error = ErrorInfo::new(ErrorCode::Changed);
            return Err(on_item(error.at(shown(path))));
        }
        if length > 0 {
            self.crc.update(&buffer[..length]);
            self.job.unsure.set(self.job.unsure.get() + length as u64);
            let rest = self.job.rest.load(Ordering::Relaxed);
            let rest = rest.saturating_sub(length as u64);
            self.job.rest.store(rest, Ordering::Relaxed);
            let moved = self.job.control.moved(length as u64);
            moved.map_err(Fault::Archive)?;
        } else {
            self.file = None;
            let state = State::Read(self.size, self.crc.sum());
            let before = std::mem::replace(&mut self.job.states.borrow_mut()[self.index], state);
            if matches!(before, State::Waiting) {
                self.job.control.finished_item();
            }
        }
        Ok(length)
    }
}

/// The attributes as they are stored in an archive.
pub fn kept(attributes: u32) -> u32 {
    attributes & (KEPT | FOLDER)
}

/// The file that becomes the archive.
pub type Output<'a> = BufWriter<Steady<'a>>;

/// Starts again at the beginning of the file.
pub fn rewind(output: &mut Output<'_>) -> io::Result<()> {
    output.flush()?;
    output.rewind()?;
    output.get_ref().file().set_len(0)
}
