//! LZMA and XZ in ZIP archives. The library gives them as much memory as the archive asks for, so
//! they are decoded here.

use super::{MEMORY, Side, Summed, copy, damaged};
use ::zip::CompressionMethod;
use gf_contracts::{ErrorCode, ErrorInfo};
use lzma_rust2::{LzmaReader, XzReader, lzma_get_memory_usage_by_props};
use std::io::{self, Read, Seek, SeekFrom, Write};

/// Why the content of a file could not be passed on.
pub enum Fault {
    /// Whoever receives it did not want more.
    Place,
    Data(ErrorInfo),
}

impl From<Side> for Fault {
    fn from(side: Side) -> Self {
        match side {
            Side::From(e) if e.kind() == io::ErrorKind::OutOfMemory => {
                Self::Data(ErrorCode::TooLarge.into())
            }
            Side::From(e) => Self::Data(damaged(&e)),
            Side::To(_) => Self::Place,
        }
    }
}

pub fn has_dictionary(method: CompressionMethod) -> bool {
    matches!(method, CompressionMethod::Lzma | CompressionMethod::Xz)
}

/// Decodes the data of a file. `size` and checksum are those of the content; without a checksum,
/// `raw` fails at its end when it was changed.
pub fn unpack(
    mut raw: impl Read,
    method: CompressionMethod,
    (size, sum): (u64, Option<u32>),
    to: &mut dyn Write,
) -> Result<(), Fault> {
    let corrupt = || Fault::Data(ErrorCode::Corrupt.into());
    let wrong = |e: io::Error| Fault::from(Side::From(e));
    let most = u32::try_from(MEMORY >> 10).unwrap_or(u32::MAX);
    let decoder: Box<dyn Read + '_> = if method == CompressionMethod::Xz {
        Box::new(XzReader::new_mem_limit(&mut raw, false, most))
    } else {
        // Version of the program, length of the properties, properties.
        let mut head = [0; 9];
        raw.read_exact(&mut head).map_err(wrong)?;
        let [_, _, 5, 0, properties, dictionary @ ..] = head else {
            return Err(corrupt());
        };
        // More than the size of the file is of no use.
        let dictionary = u64::from(u32::from_le_bytes(dictionary)).min(size);
        let dictionary = u32::try_from(dictionary).unwrap_or(u32::MAX);
        let needed = lzma_get_memory_usage_by_props(dictionary, properties);
        if needed.map_err(wrong)? > most {
            return Err(Fault::Data(ErrorCode::TooLarge.into()));
        }
        let decoder = LzmaReader::new_with_props(&mut raw, size, properties, dictionary, None);
        Box::new(decoder.map_err(wrong)?)
    };
    // One byte more shows that the size is wrong.
    let mut decoder = decoder.take(size.saturating_add(1));
    let mut content = Summed::new(&mut decoder);
    let length = copy(&mut content, to)?;
    if length != size || sum.is_some_and(|sum| content.crc.sum() != sum) {
        return Err(corrupt());
    }
    drop(decoder);
    copy(&mut raw, &mut io::sink())?;
    Ok(())
}

/// A ZIP archive that says about some files that they are not compressed. The library then only
/// decrypts them, for which it offers no other way.
pub struct Relabelled<R> {
    file: R,
    position: u64,
    /// Bytes that are different, by their position in ascending order.
    changes: Vec<(u64, u8)>,
}

impl<R> Relabelled<R> {
    /// `file` is at its start.
    pub fn new(file: R, changes: Vec<(u64, u8)>) -> Self {
        Self {
            file,
            position: 0,
            changes,
        }
    }
}

impl<R: Read> Read for Relabelled<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = self.file.read(buffer)?;
        let end = self.position + length as u64;
        let first = self.changes.partition_point(|(at, _)| *at < self.position);
        for (at, byte) in &self.changes[first..] {
            if *at >= end {
                break;
            }
            // Smaller than the length of the buffer.
            buffer[(at - self.position) as usize] = *byte;
        }
        self.position = end;
        Ok(length)
    }
}

impl<R: Seek> Seek for Relabelled<R> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.position = self.file.seek(position)?;
        Ok(self.position)
    }
}
