//! What goes through the pipes: frames of a kind, two lengths (`u32`, little endian), a JSON
//! text and binary contents.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// Once read, a JSON text can take many times its length in memory, so it stays short. Long
/// contents belong in the binary part.
const LONGEST_TEXT: u32 = 16 << 20;
const LONGEST_BYTES: u32 = 1 << 30;
/// Reserved at once for binary contents; more only when it arrives.
const RESERVED: u32 = 32 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// To the separate process, with a [`Request`].
    Call,
    /// The process has started and gave up the rights it does not need.
    Ready,
    /// The call goes on.
    Alive,
    /// With the result.
    Done,
    /// With an `ErrorInfo`.
    Failed,
}

impl Kind {
    const ALL: [Self; 5] = [
        Self::Call,
        Self::Ready,
        Self::Alive,
        Self::Done,
        Self::Failed,
    ];
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Request {
    pub name: String,
    /// Whether the call has a time limit.
    pub limited: bool,
    pub params: Value,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    pub kind: Kind,
    /// JSON, or empty.
    pub text: Vec<u8>,
    pub bytes: Vec<u8>,
}

impl Frame {
    /// Fails with `FileTooLarge` for contents that do not fit in a frame.
    pub fn new(kind: Kind, message: &impl Serialize, bytes: Vec<u8>) -> io::Result<Self> {
        let text = serde_json::to_vec(message)?;
        if text.len() > LONGEST_TEXT as usize || bytes.len() > LONGEST_BYTES as usize {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        Ok(Self { kind, text, bytes })
    }

    pub fn empty(kind: Kind) -> Self {
        Self {
            kind,
            text: vec![],
            bytes: vec![],
        }
    }

    pub fn write(&self, pipe: &mut impl Write) -> io::Result<()> {
        let mut head = Vec::with_capacity(9 + self.text.len());
        head.push(self.kind as u8);
        for part in [&self.text, &self.bytes] {
            let length = u32::try_from(part.len()).map_err(|_| io::ErrorKind::FileTooLarge)?;
            head.extend_from_slice(&length.to_le_bytes());
        }
        head.extend_from_slice(&self.text);
        pipe.write_all(&head)?;
        pipe.write_all(&self.bytes)?;
        pipe.flush()
    }

    /// The other side is not trusted: memory grows with what really arrives, not with what
    /// the lengths promise.
    pub fn read(pipe: &mut impl Read) -> io::Result<Self> {
        let mut kind = [0; 1];
        pipe.read_exact(&mut kind)?;
        let mut lengths = [[0; 4]; 2];
        for length in &mut lengths {
            pipe.read_exact(length)?;
        }
        let [text, bytes] = lengths.map(u32::from_le_bytes);
        let kind = Kind::ALL.get(usize::from(kind[0]));
        match kind {
            Some(&kind) if text <= LONGEST_TEXT && bytes <= LONGEST_BYTES => Ok(Self {
                kind,
                text: read_part(pipe, text)?,
                bytes: read_part(pipe, bytes)?,
            }),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

fn read_part(pipe: &mut impl Read, length: u32) -> io::Result<Vec<u8>> {
    let mut part = Vec::with_capacity(length.min(RESERVED) as usize);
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
        let first = Frame::new(Kind::Done, &"图片", vec![1, 2, 3]).unwrap();
        first.write(&mut pipe).unwrap();
        Frame::empty(Kind::Ready).write(&mut pipe).unwrap();
        let mut pipe = pipe.as_slice();
        assert_eq!(Frame::read(&mut pipe).unwrap(), first);
        assert_eq!(Frame::read(&mut pipe).unwrap(), Frame::empty(Kind::Ready));
        assert!(Frame::read(&mut pipe).is_err());
    }

    #[test]
    fn false_frames_are_refused() {
        // Cut off.
        let mut frame = Vec::new();
        let whole = Frame::new(Kind::Done, &"text", vec![7; 100]).unwrap();
        whole.write(&mut frame).unwrap();
        frame.pop();
        assert!(Frame::read(&mut frame.as_slice()).is_err());
        // An unknown kind.
        assert!(Frame::read(&mut [0xFF, 0, 0, 0, 0, 0, 0, 0, 0].as_slice()).is_err());
        // A text that would take gigabytes once read, although all of it arrives.
        let length = LONGEST_TEXT + 1;
        let mut frame = vec![Kind::Done as u8];
        frame.extend_from_slice(&length.to_le_bytes());
        frame.extend_from_slice(&[0; 4]);
        frame.resize(frame.len() + length as usize, b' ');
        let error = Frame::read(&mut frame.as_slice()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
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
