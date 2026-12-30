//! Reads parts of files that may claim anything about themselves. Every function returns
//! `None` for what is not there.

use std::io::{Read, Seek, SeekFrom};

/// More parts at one level of a file have no meaning, but would take time.
pub const MOST_PARTS: usize = 4096;

pub trait Contents: Read + Seek {}
impl<T: Read + Seek> Contents for T {}

pub fn go(file: &mut impl Seek, to: u64) -> Option<()> {
    file.seek(SeekFrom::Start(to)).ok().map(drop)
}

/// A part of the file. `None` when it is longer than `most` or not completely there, before
/// any memory is used for it.
pub fn part(file: &mut impl Contents, start: u64, length: u64, most: u64) -> Option<Vec<u8>> {
    if length > most {
        return None;
    }
    go(file, start)?;
    let bytes = beginning(file, length)?;
    (bytes.len() as u64 == length).then_some(bytes)
}

/// As much as there is, up to this length, from the current position.
pub fn beginning(file: &mut impl Read, most: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The last bytes of the file, and where they begin.
pub fn end(file: &mut impl Contents, length: u64, most: u64) -> Option<(u64, Vec<u8>)> {
    let start = length.saturating_sub(most);
    go(file, start)?;
    Some((start, beginning(file, most)?))
}

/// A number at a place of some bytes, by its type.
pub trait Number: Sized {
    fn big(data: &[u8], at: usize) -> Option<Self>;
    fn little(data: &[u8], at: usize) -> Option<Self>;
}

macro_rules! numbers {
    ($($number:ty),*) => {$(
        impl Number for $number {
            fn big(data: &[u8], at: usize) -> Option<Self> {
                Some(Self::from_be_bytes(*data.get(at..)?.first_chunk()?))
            }
            fn little(data: &[u8], at: usize) -> Option<Self> {
                Some(Self::from_le_bytes(*data.get(at..)?.first_chunk()?))
            }
        }
    )*};
}
numbers!(u8, u16, u32, u64, i32, f32, f64);

pub fn big<T: Number>(data: &[u8], at: usize) -> Option<T> {
    T::big(data, at)
}

pub fn little<T: Number>(data: &[u8], at: usize) -> Option<T> {
    T::little(data, at)
}

/// Where a text stands in some bytes, seen from the end.
pub fn last_place(data: &[u8], text: &[u8]) -> Option<usize> {
    data.windows(text.len()).rposition(|found| found == text)
}

pub fn place(data: &[u8], text: &[u8]) -> Option<usize> {
    data.windows(text.len()).position(|found| found == text)
}
