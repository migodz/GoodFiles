//! Pictures inside archives.

use crate::text::Stop;
use crate::text::zipped::Archive;
use gf_contracts::ErrorCode;
use std::io::Read;
use zip::result::ZipError;

/// A picture that is longer is not shown.
const LONGEST: u64 = super::archive::LONGEST_PICTURE;

/// Name and contents of a picture as the archive stores it, such as a PNG or JPEG file.
/// `number` is its place in the archive.
pub fn read(archive: &mut Archive, number: usize) -> Result<(String, Vec<u8>), Stop> {
    let mut bytes = Vec::new();
    let part = match archive.by_index(number) {
        Err(ZipError::FileNotFound) => return Err(ErrorCode::NotFound.into()),
        part => part?,
    };
    let name = String::from_utf8_lossy(part.name_raw()).into_owned();
    part.take(LONGEST + 1).read_to_end(&mut bytes)?;
    match bytes.len() as u64 > LONGEST {
        true => Err(ErrorCode::TooLarge.into()),
        false => Ok((name, bytes)),
    }
}
