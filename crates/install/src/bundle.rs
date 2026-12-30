//! The installer as a single file: a program for Windows with a signed release and its package
//! behind it.
//!
//! ```text
//! program | release.json | package | padding | footer | signature by Windows, if any
//! ```
//!
//! Windows loads only the program itself, and signing the file appends the signature and notes
//! its place in the header. So the footer is found from there, whether the file is signed or not.
//!
//! The program may have a signature of its own already. The bundle hides it, since a program can
//! have only one, and gives the program back exactly as it was: the uninstaller stays signed.

use crate::Source;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;

const MAGIC: &[u8; 16] = b"GoodFiles bundle";
/// The magic, three lengths, and what [`Header`] keeps, filled up to a multiple of eight.
const FOOTER: usize = 56;

/// Signing fills a file up to a multiple of this first. A file that has such a length already
/// gets its signature directly behind the footer.
const ALIGNMENT: u64 = 8;

/// Far more than either needs; keeps a damaged file from using up the memory.
const MOST_PROGRAM: u64 = 64 << 20;
const MOST_RELEASE: u64 = 16 << 20;

/// What signing changes in a program for x64: the place of the signature, and the checksum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Header {
    checksum_at: usize,
    signature_at: usize,
    checksum: [u8; 4],
    /// Position in the file and length, as two numbers of 32 bits.
    signature: [u8; 8],
}

impl Header {
    /// `None` when this is not the beginning of such a program.
    fn read(program: &[u8]) -> Option<Self> {
        let at = u32::from_le_bytes(array(program, 0x3c)?) as usize;
        let optional = at.checked_add(24)?;
        let is_x64 = array(program, 0)? == *b"MZ"
            && array(program, at)? == *b"PE\0\0"
            && array(program, optional)? == 0x20b_u16.to_le_bytes();
        // Behind the magic and the fields of Windows: a count, then the entries. The one of the
        // signature is the fifth.
        let entries = u32::from_le_bytes(array(program, optional + 108)?);
        let (checksum_at, signature_at) = (optional + 64, optional + 112 + 4 * 8);
        (is_x64 && entries > 4).then_some(Self {
            checksum_at,
            signature_at,
            checksum: array(program, checksum_at)?,
            signature: array(program, signature_at)?,
        })
    }

    fn write(&self, program: &mut [u8]) {
        for (at, value) in [
            (self.checksum_at, &self.checksum[..]),
            (self.signature_at, &self.signature),
        ] {
            if let Some(place) = program.get_mut(at..at + value.len()) {
                place.copy_from_slice(value);
            }
        }
    }

    /// Where the signature starts, if there is one.
    fn signature(&self) -> Option<u64> {
        let at = u32::from_le_bytes(array(&self.signature, 0)?);
        (at != 0).then_some(at.into())
    }
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

/// An installer that was opened. Reads only the parts that are asked for.
#[derive(Debug)]
pub struct Bundle {
    file: File,
    program: u64,
    release: u64,
    package: u64,
    header: Header,
}

impl Bundle {
    /// `None` for a program with nothing behind it, which an incomplete download is as well.
    pub fn open(path: &Path) -> io::Result<Option<Self>> {
        let mut file = File::open(path)?;
        let mut start = Vec::new();
        (&file).take(4096).read_to_end(&mut start)?;
        let Some(header) = Header::read(&start) else {
            return Ok(None);
        };
        let length = file.metadata()?.len();
        let end = header.signature().unwrap_or(length);
        let Some(at) = end.checked_sub(FOOTER as u64).filter(|_| end <= length) else {
            return Ok(None);
        };
        let mut footer = [0; FOOTER];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut footer)?;
        let Some([program, release, package]) = lengths(&footer) else {
            return Ok(None);
        };
        let content = program
            .checked_add(release)
            .and_then(|sum| sum.checked_add(package));
        let fits = content.is_some_and(|content| content <= at && at - content < ALIGNMENT);
        if !fits || program > MOST_PROGRAM || release > MOST_RELEASE {
            return Err(ErrorKind::InvalidData.into());
        }
        let kept = array(&footer, 40).zip(array(&footer, 48));
        let (signature, checksum) = kept.ok_or(ErrorKind::InvalidData)?;
        Ok(Some(Self {
            file,
            program,
            release,
            package,
            header: Header {
                checksum,
                signature,
                ..header
            },
        }))
    }

    /// The envelope for [`crate::Release::open`].
    pub fn release(&mut self) -> io::Result<Vec<u8>> {
        self.part(self.program, self.release)
    }

    /// The program without what is behind it, as it was given to [`write_bundle`].
    pub fn program(&mut self) -> io::Result<Vec<u8>> {
        let mut program = self.part(0, self.program)?;
        self.header.write(&mut program);
        Ok(program)
    }

    pub fn program_size(&self) -> u64 {
        self.program
    }

    pub fn package_size(&self) -> u64 {
        self.package
    }

    fn part(&mut self, at: u64, length: u64) -> io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(at))?;
        let mut part = Vec::new();
        (&self.file).take(length).read_to_end(&mut part)?;
        if part.len() as u64 == length {
            Ok(part)
        } else {
            Err(ErrorKind::UnexpectedEof.into())
        }
    }
}

/// The package.
impl Source for Bundle {
    fn read(&mut self, offset: u64, _: u64) -> io::Result<Box<dyn Read + '_>> {
        let left = self
            .package
            .checked_sub(offset)
            .ok_or(ErrorKind::UnexpectedEof)?;
        let start = self.program + self.release + offset;
        self.file.seek(SeekFrom::Start(start))?;
        Ok(Box::new((&self.file).take(left)))
    }
}

fn lengths(footer: &[u8; FOOTER]) -> Option<[u64; 3]> {
    let length = |at| array(footer, at).map(u64::from_le_bytes);
    (footer.starts_with(MAGIC)).then_some([length(16)?, length(24)?, length(32)?])
}

/// Writes the installer. Sign it afterwards: the signature then covers everything.
pub fn write_bundle(
    program: &[u8],
    release: &[u8],
    package: &mut dyn Read,
    to: &mut dyn Write,
) -> io::Result<()> {
    let header = Header::read(program).ok_or(ErrorKind::InvalidInput)?;
    let mut unsigned = program.to_vec();
    Header {
        checksum: [0; 4],
        signature: [0; 8],
        ..header
    }
    .write(&mut unsigned);
    to.write_all(&unsigned)?;
    to.write_all(release)?;
    let package = io::copy(package, to)?;
    let lengths = [program.len() as u64, release.len() as u64, package];
    let padding =
        lengths.iter().sum::<u64>().next_multiple_of(ALIGNMENT) - lengths.iter().sum::<u64>();
    let mut footer = vec![0; padding as usize];
    footer.extend(MAGIC);
    footer.extend(lengths.map(u64::to_le_bytes).as_flattened());
    footer.extend(header.signature);
    footer.extend(header.checksum);
    footer.extend([0; 4]);
    to.write_all(&footer)
}
