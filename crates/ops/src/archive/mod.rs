//! Archives: packing, looking inside, unpacking.
//!
//! Independent of the operations around it: [`pack`] writes one new file, [`unpack`] fills an
//! empty folder that nobody else uses. Moving the results into place, conflicts and undo are up
//! to the caller.
//!
//! Nothing an archive says about itself is trusted. Limits count the bytes that were really
//! written, names go through [`safe`], and links are never created.

mod ahead;
mod dictionary;
mod pack;
mod rar;
mod safe;
mod sevenz;
mod steady;
mod system;
mod tar;
#[cfg(test)]
mod tests;
mod text;
mod threads;
mod unpack;
mod zip;

pub use ahead::{Outer, has_contents, outermost};
pub use pack::pack;
pub use steady::patiently;
pub use unpack::{Again, unlock, unpack, unpack_again};

use crate::control::Control;
use crate::paths::{failed, shown};
use gf_contracts::{ErrorCode, ErrorInfo, Secret};
use gf_runtime::Result;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, BufReader, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::SystemTime;
use steady::Steady;

/// More entries than any real archive has.
const MOST_ENTRIES: usize = 1_000_000;

/// Bytes of all names together. A compressed archive can contain names that take up a thousand
/// times its own size, and every name is kept in memory.
const MOST_NAMES: usize = 256 << 20;

/// The most memory a decoder may ask for. The archive decides how much it needs; 7-Zip and WinRAR
/// use up to 1 GB with unusual settings.
const MEMORY: u64 = 1100 << 20;

/// The most memory for the index of an archive, which is much larger than the names in it. It
/// suffices for [`MOST_ENTRIES`] with names of common length.
const INDEX: u64 = 512 << 20;

/// So much of an encrypted file is decoded to find out whether the password is right. The decoders
/// recognize wrong data after a few bytes; without one, only the checksum at the end does.
const ENOUGH: u64 = 4 << 20;

const BUFFER: usize = 256 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZip,
    Tar(Option<Filter>),
    /// Can only be read.
    Rar,
    /// One compressed file that is not an archive, such as `log.txt.gz`. Can only be read.
    Single(Filter),
}

/// What a TAR archive is compressed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

impl Format {
    /// The format that belongs to the extension of a file name.
    pub fn of(name: &OsStr) -> Option<Self> {
        let name = name.to_string_lossy().to_ascii_lowercase();
        let (stem, extension) = name.rsplit_once('.')?;
        let filter = match extension {
            "zip" => return Some(Self::Zip),
            "7z" => return Some(Self::SevenZip),
            "rar" => return Some(Self::Rar),
            "tar" => return Some(Self::Tar(None)),
            "tgz" => return Some(Self::Tar(Some(Filter::Gzip))),
            "tbz" | "tbz2" => return Some(Self::Tar(Some(Filter::Bzip2))),
            "txz" => return Some(Self::Tar(Some(Filter::Xz))),
            "tzst" => return Some(Self::Tar(Some(Filter::Zstd))),
            "gz" => Filter::Gzip,
            "bz2" => Filter::Bzip2,
            "xz" => Filter::Xz,
            "zst" => Filter::Zstd,
            _ => return None,
        };
        Some(if stem.ends_with(".tar") {
            Self::Tar(Some(filter))
        } else {
            Self::Single(filter)
        })
    }

    /// The content decides; the name only helps where the content says nothing.
    fn detect(archive: &Path) -> Result<Self> {
        let named = archive.file_name().and_then(Self::of);
        let mut head = [0; 512];
        let mut file = File::open(archive).map_err(|e| failed(&e, archive))?;
        let length = fill(&mut file, &mut head).map_err(|e| failed(&e, archive))?;
        // The other signatures are so short that they can be the name of the first entry in a TAR
        // archive, such as a folder `BZhang`.
        if tar::starts(&head[..length]) {
            return Ok(Self::Tar(None));
        }
        let filter = match &head[..length] {
            [b'P', b'K', 3, 4, ..] | [b'P', b'K', 5, 6, ..] => return Ok(Self::Zip),
            [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, ..] => return Ok(Self::SevenZip),
            [b'R', b'a', b'r', b'!', 0x1A, 7, ..] => return Ok(Self::Rar),
            [0x1F, 0x8B, ..] => Filter::Gzip,
            [b'B', b'Z', b'h', ..] => Filter::Bzip2,
            [0xFD, b'7', b'z', b'X', b'Z', 0, ..] => Filter::Xz,
            [0x28, 0xB5, 0x2F, 0xFD, ..] => Filter::Zstd,
            // Damaged at the start, or something else with this extension. Reading tells.
            _ => {
                return named
                    .ok_or_else(|| ErrorInfo::new(ErrorCode::Unsupported).at(shown(archive)));
            }
        };
        file.seek(SeekFrom::Start(0))
            .map_err(|e| failed(&e, archive))?;
        let length = tar::decoder(filter, file).and_then(|mut data| fill(&mut data, &mut head));
        let is_tar = named == Some(Self::Tar(Some(filter)))
            || length.is_ok_and(|length| tar::starts(&head[..length]));
        Ok(if is_tar {
            Self::Tar(Some(filter))
        } else {
            Self::Single(filter)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// As the archive has it, with `/` between the names. It may lead outside the archive or be
    /// invalid on Windows, so it is only fit for display and for choosing entries.
    pub path: String,
    pub kind: Kind,
    /// Unknown for single compressed files.
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
    /// Attributes of Windows, 0 when the archive was made elsewhere.
    pub attributes: u32,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// Links and devices. They are listed and never unpacked.
    Special,
}

#[derive(Debug, Default)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// The archive is damaged after these entries.
    pub damaged: Option<ErrorInfo>,
    /// Encrypted entries cannot be read with any password.
    pub sealed: bool,
    tally: Tally,
}

/// Counts what the entries of an archive take up in memory.
#[derive(Debug, Default)]
struct Tally {
    entries: usize,
    names: usize,
}

impl Tally {
    fn add(&mut self, name: usize, (entries, names): (usize, usize)) -> Result<()> {
        self.entries += 1;
        self.names += name;
        if self.entries > entries || self.names > names {
            return Err(ErrorCode::TooLarge.into());
        }
        Ok(())
    }
}

/// Lists an archive without unpacking it. A compressed TAR has no index and is read as a whole.
///
/// Fails with `passwordRequired` when even the names are encrypted and the password is missing or
/// wrong.
pub fn list(archive: &Path, password: Option<&Secret>, control: &Control) -> Result<Listing> {
    let format = Format::detect(archive)?;
    let mut listing = Listing {
        sealed: format == Format::Rar,
        ..Listing::default()
    };
    let result = read(archive, format, password, (control, false), &mut listing);
    if let Err(error) = result {
        if listing.entries.is_empty() || error.code != ErrorCode::Corrupt {
            return Err(error);
        }
        listing.damaged = Some(error);
    }
    Ok(listing)
}

impl Visit for Listing {
    fn wants(&self, _entry: &Entry) -> bool {
        false
    }

    fn entry(&mut self, entry: &Entry, _data: &mut Data<'_>) -> Result<()> {
        self.tally
            .add(entry.path.len(), (MOST_ENTRIES, MOST_NAMES))?;
        self.entries.push(entry.clone());
        Ok(())
    }
}

/// Receives the entries of an archive in the order in which they are read best.
trait Visit {
    /// Whether [`Visit::entry`] will ask for the content of this file. Compressed blocks without
    /// a wanted entry are skipped. With encrypted ones, the password is checked for one of them
    /// before the first entry: the reading fails with `passwordRequired` when it is missing or
    /// wrong. Files can have different passwords, and for the others that shows later.
    fn wants(&self, entry: &Entry) -> bool;

    /// Whether the password is checked for all wanted entries before the first one.
    fn checks_only(&self) -> bool {
        false
    }

    /// An error ends the reading.
    fn entry(&mut self, entry: &Entry, data: &mut Data<'_>) -> Result<()>;

    /// So many bytes had to be decoded only to reach a later entry. An error ends the reading.
    fn skip(&mut self, _bytes: u64) -> Result<()> {
        Ok(())
    }
}

/// Writes the content of an entry to the given place, once. The error is about the archive; the
/// place keeps its own.
type Data<'a> = dyn FnMut(&mut dyn Write) -> Result<()> + 'a;

/// A `patient` reader waits for a lost connection, which needs somebody who can cancel that.
fn read(
    archive: &Path,
    format: Format,
    password: Option<&Secret>,
    (control, patient): (&Control, bool),
    visit: &mut dyn Visit,
) -> Result<()> {
    let password = password.map(|secret| secret.0.as_str());
    let password = password.filter(|password| !password.is_empty());
    let open = || Input::open(archive, control, patient);
    let result = match format {
        Format::Zip => zip::read(&open, password, control, visit),
        Format::SevenZip => sevenz::read(&open, password, control, visit),
        Format::Tar(filter) => tar::read(&open, filter, control, visit),
        Format::Rar => rar::read(archive, (control, patient), visit),
        Format::Single(filter) => tar::read_single(archive, open()?, filter, visit),
    };
    // A cancelled read reaches this point as a damaged archive.
    control.check()?;
    result.map_err(|error| match error.path {
        None => error.at(shown(archive)),
        Some(_) => error,
    })
}

/// The file of an archive.
struct Input<'a> {
    file: BufReader<Steady<'a>>,
    position: u64,
}

impl<'a> Input<'a> {
    fn open(archive: &Path, control: &'a Control, patient: bool) -> Result<Self> {
        let file = Steady::open(archive, control, patient).map_err(|e| failed(&e, archive))?;
        Ok(Self {
            file: BufReader::with_capacity(BUFFER, file),
            position: 0,
        })
    }
}

impl Read for Input<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = self.file.read(buffer)?;
        self.position += length as u64;
        Ok(length)
    }
}

impl Seek for Input<'_> {
    /// The libraries seek before every small file or even before every read. The buffer is only
    /// given up when the new position is outside.
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let distance = match position {
            SeekFrom::Start(position) => position.checked_signed_diff(self.position),
            SeekFrom::Current(distance) => Some(distance),
            SeekFrom::End(_) => None,
        };
        match distance {
            Some(distance) if self.position.checked_add_signed(distance).is_some() => {
                self.file.seek_relative(distance)?;
                self.position = self.position.wrapping_add_signed(distance);
            }
            _ => self.position = self.file.seek(position)?,
        }
        Ok(self.position)
    }
}

/// Ends the work of a library. The real error is kept elsewhere.
fn stopped() -> io::Error {
    io::Error::other("stopped")
}

/// Passes data on, and keeps the error that the libraries in between would lose.
struct Sink<'a> {
    write: &'a mut dyn FnMut(&[u8]) -> Result<()>,
    error: Option<ErrorInfo>,
}

impl Write for Sink<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match (self.write)(data) {
            Ok(()) => Ok(data.len()),
            Err(error) => {
                self.error = Some(error);
                Err(stopped())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Reads the content of an entry.
fn receive(data: &mut Data<'_>, write: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let mut sink = Sink { write, error: None };
    let result = data(&mut sink);
    sink.error.map_or(result, Err)
}

/// Decodes what is only in the way of a later entry. An error ends the reading.
fn discard<T>(
    control: &Control,
    visit: &mut dyn Visit,
    decode: impl FnOnce(&mut Sink<'_>) -> T,
) -> Result<T> {
    let mut nowhere = Sink {
        write: &mut |data| {
            control.check()?;
            visit.skip(data.len() as u64)
        },
        error: None,
    };
    let result = decode(&mut nowhere);
    nowhere.error.map_or(Ok(result), Err)
}

/// Computes the checksum of what passes.
struct Summed<'a, R: ?Sized> {
    from: &'a mut R,
    crc: flate2::Crc,
}

impl<'a, R: Read + ?Sized> Summed<'a, R> {
    fn new(from: &'a mut R) -> Self {
        Self {
            from,
            crc: flate2::Crc::new(),
        }
    }
}

impl<R: Read + ?Sized> Read for Summed<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = self.from.read(buffer)?;
        self.crc.update(&buffer[..length]);
        Ok(length)
    }
}

/// Which side of a [`copy`] failed.
enum Side {
    From(io::Error),
    To(io::Error),
}

fn copy(
    from: &mut (impl Read + ?Sized),
    to: &mut (impl Write + ?Sized),
) -> std::result::Result<u64, Side> {
    let mut buffer = [0; 64 << 10];
    let mut total = 0;
    loop {
        let length = match from.read(&mut buffer) {
            Ok(0) => return Ok(total),
            Ok(length) => length,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(Side::From(e)),
        };
        to.write_all(&buffer[..length]).map_err(Side::To)?;
        total += length as u64;
    }
}

/// Reads until the buffer is full or the data ends.
fn fill(from: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut length = 0;
    while length < buffer.len() {
        match from.read(&mut buffer[length..]) {
            Ok(0) => break,
            Ok(read) => length += read,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(length)
}

/// A decoder failed: the file could not be read, or its content makes no sense.
fn damaged(error: &io::Error) -> ErrorInfo {
    if error.raw_os_error().is_some() {
        ErrorInfo::from_io(error)
    } else {
        ErrorCode::Corrupt.into()
    }
}
