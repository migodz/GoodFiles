//! What goes through the pipes: a frame is two lengths (`u32`, little endian), a JSON text
//! and binary contents.

use gf_contracts::ErrorInfo;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const LONGEST_TEXT: u32 = 256 << 20;
const LONGEST_BYTES: u32 = 1 << 30;

#[derive(Serialize, Deserialize)]
pub(crate) struct Request {
    pub name: String,
    /// Whether the call has a time limit.
    pub limited: bool,
    pub params: Value,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Reply {
    /// The call goes on.
    Alive,
    /// The binary contents follow in the same frame.
    Done(Value),
    Failed(ErrorInfo),
}

pub(crate) fn encode(message: &impl Serialize, bytes: &[u8]) -> io::Result<Vec<u8>> {
    let too_long = |_| io::Error::from(io::ErrorKind::FileTooLarge);
    let mut frame = vec![0; 8];
    serde_json::to_writer(&mut frame, message)?;
    let text = u32::try_from(frame.len() - 8).map_err(too_long)?;
    let binary = u32::try_from(bytes.len()).map_err(too_long)?;
    if text > LONGEST_TEXT || binary > LONGEST_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    frame[..4].copy_from_slice(&text.to_le_bytes());
    frame[4..8].copy_from_slice(&binary.to_le_bytes());
    frame.extend_from_slice(bytes);
    Ok(frame)
}

pub(crate) fn write(
    pipe: &mut impl Write,
    message: &impl Serialize,
    bytes: &[u8],
) -> io::Result<()> {
    pipe.write_all(&encode(message, bytes)?)?;
    pipe.flush()
}

/// The other side is not trusted: memory grows with what really arrives, not with what the
/// lengths promise.
pub(crate) fn read<T: for<'a> Deserialize<'a>>(pipe: &mut impl Read) -> io::Result<(T, Vec<u8>)> {
    let mut length = [0; 4];
    pipe.read_exact(&mut length)?;
    let text = u32::from_le_bytes(length);
    pipe.read_exact(&mut length)?;
    let bytes = u32::from_le_bytes(length);
    if text > LONGEST_TEXT || bytes > LONGEST_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let text = read_part(pipe, text)?;
    let message = serde_json::from_slice(&text)?;
    Ok((message, read_part(pipe, bytes)?))
}

fn read_part(pipe: &mut impl Read, length: u32) -> io::Result<Vec<u8>> {
    let mut part = Vec::with_capacity(length.min(1 << 20) as usize);
    pipe.take(length.into()).read_to_end(&mut part)?;
    if part.len() == length as usize {
        Ok(part)
    } else {
        Err(io::ErrorKind::UnexpectedEof.into())
    }
}

/// A path as a parameter of a call. Keeps names that are not valid Unicode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePath(pub PathBuf);

impl From<&Path> for FilePath {
    fn from(path: &Path) -> Self {
        Self(path.to_owned())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum PathText {
    Text(String),
    Units(Vec<u16>),
}

impl Serialize for FilePath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0.to_str() {
            Some(text) => serializer.serialize_str(text),
            None => PathText::Units(units(&self.0)).serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for FilePath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(match PathText::deserialize(deserializer)? {
            PathText::Text(text) => text.into(),
            PathText::Units(units) => from_units(&units).into(),
        }))
    }
}

#[cfg(windows)]
fn units(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().collect()
}

#[cfg(windows)]
fn from_units(units: &[u16]) -> OsString {
    use std::os::windows::ffi::OsStringExt;
    OsString::from_wide(units)
}

/// Other systems only run the tests; their names are bytes.
#[cfg(not(windows))]
fn units(path: &Path) -> Vec<u16> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str()
        .as_bytes()
        .iter()
        .map(|&b| b.into())
        .collect()
}

#[cfg(not(windows))]
fn from_units(units: &[u16]) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(units.iter().map(|&unit| unit.to_le_bytes()[0]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_keep_text_and_binary_contents() {
        let mut pipe = Vec::new();
        write(&mut pipe, &"图片", &[1, 2, 3]).unwrap();
        write(&mut pipe, &"", &[]).unwrap();
        let mut pipe = pipe.as_slice();
        let first: (String, _) = read(&mut pipe).unwrap();
        assert_eq!(first, ("图片".into(), vec![1, 2, 3]));
        let second: (String, _) = read(&mut pipe).unwrap();
        assert_eq!(second, (String::new(), vec![]));
        assert!(read::<String>(&mut pipe).is_err());
    }

    #[test]
    fn false_lengths_are_refused() {
        // Cut off.
        let mut frame = encode(&"text", &[7; 100]).unwrap();
        frame.pop();
        assert!(read::<String>(&mut frame.as_slice()).is_err());
        // Promises more than any answer has.
        let frame = [0xFF; 64];
        assert!(read::<String>(&mut frame.as_slice()).is_err());
    }

    #[test]
    fn a_path_that_is_not_unicode_arrives_unchanged() {
        #[cfg(windows)]
        let odd = from_units(&[0x44, 0x3A, 0x5C, 0xD800, 0x61]);
        #[cfg(not(windows))]
        let odd = from_units(&[0x2F, 0xFF, 0x61]);
        for path in [PathBuf::from(odd), PathBuf::from("D:\\工作\\a.jpg")] {
            let text = serde_json::to_string(&FilePath(path.clone())).unwrap();
            let back: FilePath = serde_json::from_str(&text).unwrap();
            assert_eq!(back.0, path);
        }
    }
}
