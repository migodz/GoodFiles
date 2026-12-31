//! The part of the helper that carries out requests.

use super::protocol::{PART, Reply, Request, VERSION, read_answer};
use crate::disk::{Disk, Facts};
use crate::paths::{exact, shown};
use gf_contracts::ops::ProtectedEntry;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::ffi::OsString;
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

pub struct Serve<'a> {
    pub disk: &'a dyn Disk,
    /// Lists a folder with everything that the interface shows.
    pub read: fn(&Path) -> io::Result<Vec<ProtectedEntry>>,
    /// The user whose recycle bin the disk uses.
    pub user: &'a str,
    pub busy: &'a Busy,
}

/// Tells since when nothing has been asked.
pub struct Busy(Mutex<(usize, Instant)>);

impl Busy {
    pub fn new() -> Self {
        Self(Mutex::new((0, Instant::now())))
    }

    fn change(&self, change: isize) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *state = (state.0.saturating_add_signed(change), Instant::now());
    }

    /// `None` while something is being done. An operation that the user paused in the middle of
    /// a file counts as that.
    pub fn idle_since(&self) -> Option<Instant> {
        let state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        (state.0 == 0).then_some(state.1)
    }
}

impl Serve<'_> {
    /// Answers requests until the other side closes the connection or breaks the rules.
    pub fn serve(&self, mut link: impl Read + Write) -> io::Result<()> {
        let Request::Hello { version, user } = Request::read(&mut link)? else {
            return Err(ErrorKind::InvalidData.into());
        };
        if version != VERSION {
            Reply::Io(ErrorKind::Unsupported.into()).write(&mut link)?;
            return Ok(());
        }
        Reply::Done.write(&mut link)?;
        // The user can enter the account of another person. Items that went to the recycle bin
        // of that person would be out of reach.
        let own_bin = user == self.user;
        loop {
            let request = match Request::read(&mut link) {
                Ok(request) => request,
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(()),
                Err(error) => return Err(error),
            };
            self.busy.change(1);
            let answered = self.answer(&request, own_bin, &mut link);
            self.busy.change(-1);
            answered?;
        }
    }

    fn answer(
        &self,
        request: &Request,
        own_bin: bool,
        link: &mut (impl Read + Write),
    ) -> io::Result<()> {
        let is_exact = |path: &&Path| exact(path).is_ok_and(|exact| exact == **path);
        if !request.paths().iter().all(is_exact) {
            return Err(ErrorKind::InvalidData.into());
        }
        let disk = self.disk;
        let mut lost = None;
        let mut step = |bytes| {
            let answer = Reply::Step(bytes)
                .write(link)
                .and_then(|()| read_answer(link));
            match answer {
                Ok(true) => Ok(()),
                Ok(false) => Err(ErrorCode::Cancelled.into()),
                Err(error) => {
                    lost = Some(error);
                    Err(ErrorCode::Cancelled.into())
                }
            }
        };
        let reply = match request {
            Request::Hello { .. } => return Err(ErrorKind::InvalidData.into()),
            Request::Wait => Reply::Done,
            Request::Facts(path) => of_io(disk.facts(path).map(Reply::Facts)),
            Request::List(folder) => entries(disk.list(folder).map_err(Reply::Io), link)?,
            Request::ListFollowed(folder) => {
                entries(disk.list_followed(folder).map_err(Reply::Io), link)?
            }
            Request::ListJudged(folder, judged) => {
                let found = disk.list_judged(folder, judged);
                entries(found.map_err(Reply::Failed), link)?
            }
            Request::Read(folder) => match (self.read)(folder) {
                Ok(entries) => {
                    for part in entries.chunks(PART) {
                        Reply::Protected(part.to_vec()).write(link)?;
                    }
                    Reply::Done
                }
                Err(error) => Reply::Io(error),
            },
            Request::CreateFolder(path, like) => plain(disk.create_folder(path, like.as_deref())),
            Request::Copy(from, to) => {
                of_info(disk.copy(from, to, &mut step).map(|()| Reply::Done))
            }
            Request::Flush(files) => {
                plain(disk.flush(&files.iter().map(|file| &**file).collect::<Vec<_>>()))
            }
            Request::KeepsAll(original, copy) => {
                of_io(disk.keeps_all(original, copy).map(Reply::Same))
            }
            Request::SameContents(a, b) => {
                of_info(disk.same_contents(a, b, &mut step).map(Reply::Same))
            }
            Request::Rename(from, to) => plain(disk.rename(from, to)),
            Request::Replace(from, to) => plain(disk.replace(from, to)),
            Request::FinishFolder(path, like) => plain(disk.finish_folder(path, like)),
            Request::SetAttributes(path, attributes) => {
                plain(disk.set_attributes(path, *attributes))
            }
            Request::SetAttributesJudged(path, judged, attributes) => {
                let set = disk.set_attributes_judged(path, judged, *attributes);
                of_info(set.map(|()| Reply::Done))
            }
            Request::RemoveFile(path, expected) => {
                of_info(disk.remove_file(path, expected).map(|()| Reply::Done))
            }
            Request::RemoveFolder(path) => plain(disk.remove_folder(path)),
            Request::RemoveFolderJudged(path, judged) => {
                let removed = disk.remove_folder_judged(path, judged);
                of_info(removed.map(|()| Reply::Done))
            }
            Request::Recycle(path) if own_bin => of_info(disk.recycle(path).map(Reply::Place)),
            Request::Recycle(path) => {
                Reply::Failed(ErrorInfo::new(ErrorCode::NoRecycleBin).at(shown(path)))
            }
            Request::Unrecycle(..) if !own_bin => Reply::Io(ErrorKind::PermissionDenied.into()),
            Request::Unrecycle(place, to) => plain(disk.unrecycle(place, to)),
        };
        match lost {
            Some(error) => Err(error),
            None => reply.write(link),
        }
    }
}

/// Sends what is in a folder in parts, and returns what follows them.
fn entries(
    found: std::result::Result<Vec<(OsString, Facts)>, Reply>,
    link: &mut impl Write,
) -> io::Result<Reply> {
    let found = match found {
        Ok(found) => found,
        Err(reply) => return Ok(reply),
    };
    for part in found.chunks(PART) {
        Reply::Entries(part.to_vec()).write(link)?;
    }
    Ok(Reply::Done)
}

fn plain(result: io::Result<()>) -> Reply {
    of_io(result.map(|()| Reply::Done))
}

fn of_io(result: io::Result<Reply>) -> Reply {
    result.unwrap_or_else(Reply::Io)
}

fn of_info(result: Result<Reply>) -> Reply {
    result.unwrap_or_else(Reply::Failed)
}
