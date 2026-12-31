//! Messages between the application and its elevated helper.
//!
//! Every message is its length, 4 bytes, and that many bytes. The application asks, the helper
//! answers. Only while a copy or comparison runs, the helper sends [`Reply::Step`] and waits
//! until the application says whether to go on. So a paused operation pauses the helper, too.
//!
//! Names go as they are stored: UTF-16, also when it is not valid Unicode.

use crate::disk::{Facts, FileId, ItemKind};
use crate::names::{from_wide, wide};
use gf_contracts::ErrorInfo;
use gf_contracts::ops::ProtectedEntry;
use std::ffi::OsString;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

/// Both sides come from the same build. An update between their starts must not mix them.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " 2");

/// Largest message: enough for a group of files with the longest paths.
const LARGEST: usize = 8 << 20;

/// Room for paths in one request, see [`size_of_path`].
pub const PATHS: usize = LARGEST / 2;

/// The largest number of bytes that a path takes in a message.
pub fn size_of_path(path: &Path) -> usize {
    // Units of two bytes, of which there are no more than bytes in the text, and their number.
    path.as_os_str().len() * 2 + 4
}

/// Entries of a folder that are sent together.
pub const PART: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    /// The first one on every connection.
    Hello {
        version: String,
        /// Security identifier of the user, whose recycle bin is meant.
        user: String,
    },
    Facts(PathBuf),
    List(PathBuf),
    ListFollowed(PathBuf),
    ListJudged(PathBuf, Facts),
    CreateFolder(PathBuf, Option<PathBuf>),
    Copy(PathBuf, PathBuf),
    Flush(Vec<PathBuf>),
    KeepsAll(PathBuf, PathBuf),
    SameContents(PathBuf, PathBuf),
    Rename(PathBuf, PathBuf),
    Replace(PathBuf, PathBuf),
    FinishFolder(PathBuf, Facts),
    SetAttributes(PathBuf, u32),
    SetAttributesJudged(PathBuf, Facts, u32),
    RemoveFile(PathBuf, Facts),
    RemoveFolder(PathBuf),
    RemoveFolderJudged(PathBuf, Facts),
    Recycle(PathBuf),
    Unrecycle(PathBuf, PathBuf),
    /// Contents of a folder for the interface, see `ops.readProtected`.
    Read(PathBuf),
    /// Asks for nothing, but shows that the application is still there while the user thinks
    /// about a question or has paused the operation.
    Wait,
}

#[derive(Debug)]
pub enum Reply {
    /// So many bytes since the last one. Expects [`write_answer`].
    Step(u64),
    /// Nothing more to say, also at the end of the parts of a folder.
    Done,
    Facts(Facts),
    /// A part of a folder.
    Entries(Vec<(OsString, Facts)>),
    Protected(Vec<ProtectedEntry>),
    Same(bool),
    Place(PathBuf),
    Io(io::Error),
    Failed(ErrorInfo),
}

/// Says whether to go on after a [`Reply::Step`].
pub fn write_answer(to: &mut dyn Write, go_on: bool) -> io::Result<()> {
    send(to, &[u8::from(go_on)])
}

pub fn read_answer(from: &mut dyn Read) -> io::Result<bool> {
    let message = receive(from)?;
    let mut input = Input(&message);
    let answer = input.flag()?;
    input.end(answer)
}

fn send(to: &mut dyn Write, message: &[u8]) -> io::Result<()> {
    if message.len() > LARGEST {
        return Err(ErrorKind::InvalidInput.into());
    }
    // In one piece, which costs only one switch between the two programs.
    let mut whole = Vec::with_capacity(message.len() + 4);
    whole.extend((message.len() as u32).to_le_bytes());
    whole.extend(message);
    to.write_all(&whole)?;
    to.flush()
}

fn receive(from: &mut dyn Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > LARGEST {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut message = vec![0; length];
    from.read_exact(&mut message)?;
    Ok(message)
}

impl Request {
    pub fn write(&self, to: &mut dyn Write) -> io::Result<()> {
        let mut out = Output(vec![]);
        match self {
            Self::Hello { version, user } => {
                out.byte(0);
                out.text(version);
                out.text(user);
            }
            Self::Facts(path) => out.paths(1, &[path]),
            Self::List(path) => out.paths(2, &[path]),
            Self::CreateFolder(path, None) => out.paths(3, &[path]),
            Self::CreateFolder(path, Some(like)) => out.paths(4, &[path, like]),
            Self::Copy(from, to) => out.paths(5, &[from, to]),
            Self::Flush(files) => {
                out.byte(6);
                out.size(files.len());
                files.iter().for_each(|file| out.path(file));
            }
            Self::SameContents(a, b) => out.paths(7, &[a, b]),
            Self::Rename(from, to) => out.paths(8, &[from, to]),
            Self::Replace(from, to) => out.paths(9, &[from, to]),
            Self::FinishFolder(path, like) => {
                out.paths(10, &[path]);
                out.facts(like);
            }
            Self::SetAttributes(path, attributes) => {
                out.paths(11, &[path]);
                out.0.extend(attributes.to_le_bytes());
            }
            Self::RemoveFile(path, expected) => {
                out.paths(12, &[path]);
                out.facts(expected);
            }
            Self::RemoveFolder(path) => out.paths(13, &[path]),
            Self::Recycle(path) => out.paths(14, &[path]),
            Self::Unrecycle(place, to) => out.paths(15, &[place, to]),
            Self::Read(path) => out.paths(16, &[path]),
            Self::Wait => out.byte(22),
            Self::KeepsAll(original, copy) => out.paths(17, &[original, copy]),
            Self::ListFollowed(path) => out.paths(18, &[path]),
            Self::ListJudged(path, judged) => {
                out.paths(19, &[path]);
                out.facts(judged);
            }
            Self::SetAttributesJudged(path, judged, attributes) => {
                out.paths(20, &[path]);
                out.facts(judged);
                out.0.extend(attributes.to_le_bytes());
            }
            Self::RemoveFolderJudged(path, judged) => {
                out.paths(21, &[path]);
                out.facts(judged);
            }
        }
        send(to, &out.0)
    }

    pub fn read(from: &mut dyn Read) -> io::Result<Self> {
        let message = receive(from)?;
        let mut input = Input(&message);
        let request = match input.byte()? {
            0 => Self::Hello {
                version: input.text()?,
                user: input.text()?,
            },
            1 => Self::Facts(input.path()?),
            2 => Self::List(input.path()?),
            3 => Self::CreateFolder(input.path()?, None),
            4 => Self::CreateFolder(input.path()?, Some(input.path()?)),
            5 => Self::Copy(input.path()?, input.path()?),
            6 => Self::Flush(input.many(Input::path)?),
            7 => Self::SameContents(input.path()?, input.path()?),
            8 => Self::Rename(input.path()?, input.path()?),
            9 => Self::Replace(input.path()?, input.path()?),
            10 => Self::FinishFolder(input.path()?, input.facts()?),
            11 => Self::SetAttributes(input.path()?, u32::from_le_bytes(input.take()?)),
            12 => Self::RemoveFile(input.path()?, input.facts()?),
            13 => Self::RemoveFolder(input.path()?),
            14 => Self::Recycle(input.path()?),
            15 => Self::Unrecycle(input.path()?, input.path()?),
            16 => Self::Read(input.path()?),
            17 => Self::KeepsAll(input.path()?, input.path()?),
            18 => Self::ListFollowed(input.path()?),
            19 => Self::ListJudged(input.path()?, input.facts()?),
            20 => {
                let (path, judged) = (input.path()?, input.facts()?);
                Self::SetAttributesJudged(path, judged, u32::from_le_bytes(input.take()?))
            }
            21 => Self::RemoveFolderJudged(input.path()?, input.facts()?),
            22 => Self::Wait,
            _ => return Err(ErrorKind::InvalidData.into()),
        };
        input.end(request)
    }

    /// Every path that the request names.
    pub fn paths(&self) -> Vec<&Path> {
        match self {
            Self::Hello { .. } | Self::Wait => vec![],
            Self::Facts(path)
            | Self::List(path)
            | Self::ListFollowed(path)
            | Self::ListJudged(path, _)
            | Self::CreateFolder(path, None)
            | Self::FinishFolder(path, _)
            | Self::SetAttributes(path, _)
            | Self::SetAttributesJudged(path, _, _)
            | Self::RemoveFile(path, _)
            | Self::RemoveFolder(path)
            | Self::RemoveFolderJudged(path, _)
            | Self::Recycle(path)
            | Self::Read(path) => vec![path],
            Self::CreateFolder(a, Some(b))
            | Self::Copy(a, b)
            | Self::KeepsAll(a, b)
            | Self::SameContents(a, b)
            | Self::Rename(a, b)
            | Self::Replace(a, b)
            | Self::Unrecycle(a, b) => vec![a, b],
            Self::Flush(files) => files.iter().map(|file| &**file).collect(),
        }
    }
}

impl Reply {
    pub fn write(&self, to: &mut dyn Write) -> io::Result<()> {
        let mut out = Output(vec![]);
        match self {
            Self::Step(bytes) => {
                out.byte(0);
                out.0.extend(bytes.to_le_bytes());
            }
            Self::Done => out.byte(1),
            Self::Facts(facts) => {
                out.byte(2);
                out.facts(facts);
            }
            Self::Entries(entries) => {
                out.byte(3);
                out.size(entries.len());
                for (name, facts) in entries {
                    out.units(&wide(name));
                    out.facts(facts);
                }
            }
            Self::Protected(entries) => {
                out.byte(4);
                out.size(entries.len());
                for entry in entries {
                    out.protected(entry);
                }
            }
            Self::Same(same) => {
                out.byte(5);
                out.byte(u8::from(*same));
            }
            Self::Place(path) => out.paths(6, &[path]),
            Self::Io(error) => {
                out.byte(7);
                let kind = KINDS.iter().position(|kind| *kind == error.kind());
                out.byte(kind.map_or(u8::MAX, |kind| kind as u8));
                let code = error.raw_os_error();
                out.byte(u8::from(code.is_some()));
                out.0.extend(code.unwrap_or_default().to_le_bytes());
            }
            Self::Failed(error) => {
                out.byte(8);
                out.0.extend(serde_json::to_vec(error)?);
            }
        }
        send(to, &out.0)
    }

    pub fn read(from: &mut dyn Read) -> io::Result<Self> {
        let message = receive(from)?;
        let mut input = Input(&message);
        let reply = match input.byte()? {
            0 => Self::Step(u64::from_le_bytes(input.take()?)),
            1 => Self::Done,
            2 => Self::Facts(input.facts()?),
            3 => Self::Entries(input.many(|input| Ok((input.name()?, input.facts()?)))?),
            4 => Self::Protected(input.many(Input::protected)?),
            5 => Self::Same(input.flag()?),
            6 => Self::Place(input.path()?),
            7 => {
                let kind = KINDS.get(usize::from(input.byte()?)).copied();
                let coded = input.flag()?;
                let code = i32::from_le_bytes(input.take()?);
                Self::Io(if coded {
                    io::Error::from_raw_os_error(code)
                } else {
                    kind.unwrap_or(ErrorKind::Other).into()
                })
            }
            8 => return Ok(Self::Failed(serde_json::from_slice(input.0)?)),
            _ => return Err(ErrorKind::InvalidData.into()),
        };
        input.end(reply)
    }
}

/// Kinds of errors that carry no number of the system and that operations tell apart.
const KINDS: [ErrorKind; 14] = [
    ErrorKind::NotFound,
    ErrorKind::PermissionDenied,
    ErrorKind::AlreadyExists,
    ErrorKind::CrossesDevices,
    ErrorKind::DirectoryNotEmpty,
    ErrorKind::NotADirectory,
    ErrorKind::IsADirectory,
    ErrorKind::StorageFull,
    ErrorKind::ReadOnlyFilesystem,
    ErrorKind::ResourceBusy,
    ErrorKind::InvalidInput,
    ErrorKind::InvalidFilename,
    ErrorKind::Unsupported,
    ErrorKind::BrokenPipe,
];

struct Output(Vec<u8>);

impl Output {
    fn byte(&mut self, byte: u8) {
        self.0.push(byte);
    }

    fn size(&mut self, size: usize) {
        self.0.extend((size as u32).to_le_bytes());
    }

    fn units(&mut self, units: &[u16]) {
        self.size(units.len());
        self.0
            .extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    }

    fn text(&mut self, text: &str) {
        self.units(&text.encode_utf16().collect::<Vec<_>>());
    }

    fn path(&mut self, path: &Path) {
        self.units(&wide(path.as_os_str()));
    }

    fn paths(&mut self, kind: u8, paths: &[&Path]) {
        self.byte(kind);
        paths.iter().for_each(|path| self.path(path));
    }

    fn facts(&mut self, facts: &Facts) {
        self.byte(match facts.kind {
            ItemKind::File => 0,
            ItemKind::Folder => 1,
            ItemKind::Link { folder: false } => 2,
            ItemKind::Link { folder: true } => 3,
        });
        self.0.extend(facts.size.to_le_bytes());
        self.0.extend(facts.modified.to_le_bytes());
        self.0.extend(facts.created.to_le_bytes());
        self.0.extend(facts.attributes.to_le_bytes());
        self.byte(u8::from(facts.id.is_some()));
        if let Some(id) = facts.id {
            self.0.extend(id.volume.to_le_bytes());
            self.0.extend(id.file.to_le_bytes());
        }
    }

    fn protected(&mut self, entry: &ProtectedEntry) {
        self.units(&entry.name);
        self.byte(u8::from(entry.size.is_some()));
        self.0.extend(entry.size.unwrap_or_default().to_le_bytes());
        self.0.extend(entry.modified_ms.to_le_bytes());
        self.0.extend(entry.created_ms.to_le_bytes());
        self.0.extend(entry.attributes.to_le_bytes());
        self.0.extend(entry.reparse_tag.to_le_bytes());
    }
}

/// What is left of a message.
struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn take<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let (taken, rest) = self.0.split_first_chunk().ok_or(ErrorKind::InvalidData)?;
        self.0 = rest;
        Ok(*taken)
    }

    fn byte(&mut self) -> io::Result<u8> {
        Ok(u8::from_le_bytes(self.take()?))
    }

    fn flag(&mut self) -> io::Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }

    fn many<T>(&mut self, read: impl Fn(&mut Self) -> io::Result<T>) -> io::Result<Vec<T>> {
        let count = u32::from_le_bytes(self.take()?);
        // Grows with what is really there, whatever the number says.
        (0..count).map(|_| read(self)).collect()
    }

    fn units(&mut self) -> io::Result<Vec<u16>> {
        let count = u32::from_le_bytes(self.take()?) as usize;
        let length = count.checked_mul(2).ok_or(ErrorKind::InvalidData)?;
        let (taken, rest) = self
            .0
            .split_at_checked(length)
            .ok_or(ErrorKind::InvalidData)?;
        self.0 = rest;
        let (pairs, _) = taken.as_chunks::<2>();
        Ok(pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect())
    }

    fn name(&mut self) -> io::Result<OsString> {
        Ok(from_wide(&self.units()?))
    }

    fn path(&mut self) -> io::Result<PathBuf> {
        Ok(self.name()?.into())
    }

    fn text(&mut self) -> io::Result<String> {
        String::from_utf16(&self.units()?).map_err(|_| ErrorKind::InvalidData.into())
    }

    fn facts(&mut self) -> io::Result<Facts> {
        Ok(Facts {
            kind: match self.byte()? {
                0 => ItemKind::File,
                1 => ItemKind::Folder,
                2 => ItemKind::Link { folder: false },
                3 => ItemKind::Link { folder: true },
                _ => return Err(ErrorKind::InvalidData.into()),
            },
            size: u64::from_le_bytes(self.take()?),
            modified: i64::from_le_bytes(self.take()?),
            created: i64::from_le_bytes(self.take()?),
            attributes: u32::from_le_bytes(self.take()?),
            id: if self.flag()? {
                Some(FileId {
                    volume: u64::from_le_bytes(self.take()?),
                    file: u128::from_le_bytes(self.take()?),
                })
            } else {
                None
            },
        })
    }

    fn protected(&mut self) -> io::Result<ProtectedEntry> {
        let name = self.units()?;
        let sized = self.flag()?;
        let size = f64::from_le_bytes(self.take()?);
        Ok(ProtectedEntry {
            name,
            size: sized.then_some(size),
            modified_ms: i64::from_le_bytes(self.take()?),
            created_ms: i64::from_le_bytes(self.take()?),
            attributes: u32::from_le_bytes(self.take()?),
            reparse_tag: u32::from_le_bytes(self.take()?),
        })
    }

    fn end<T>(&self, message: T) -> io::Result<T> {
        if self.0.is_empty() {
            Ok(message)
        } else {
            Err(ErrorKind::InvalidData.into())
        }
    }
}
