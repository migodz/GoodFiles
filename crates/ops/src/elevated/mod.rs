//! Administrator rights for a single operation.
//!
//! The application itself never runs with more rights than it was started with. For one
//! attempt at an operation it starts the helper `goodfiles-elevated.exe`, for which Windows
//! asks the user. The helper knows nothing of operations: it carries out the steps of
//! [`Disk`], one by one, for the application. Journal, progress, conflicts and cancelling stay
//! where they are, so an elevated operation can lose a file no more easily than any other.
//! Contents never pass between the two; the helper copies by itself and only tells how far it
//! is.
//!
//! # Who may give orders
//!
//! Orders arrive through a pipe that the application creates:
//!
//! - Its name is random, it must not exist before, and there are exactly as many instances as
//!   are used. Computers in the network are refused, and other users except administrators,
//!   because the user may enter the account of one.
//! - The helper is the client. It asks Windows which process created the pipe and only obeys
//!   `goodfiles.exe` from its own folder. It forbids the other side to act in its name.
//! - The application asks Windows which process connected and only speaks to the one that it
//!   started. It holds on to that process, so that the number cannot be used again.
//! - The helper takes exact paths only, serves one attempt, and ends with the application, with
//!   the attempt, or when nothing was asked for half an hour.
//!
//! What remains: a program that already runs as this user can start the real helper itself, or
//! change `goodfiles.exe` in memory, as it could change any installer that the user is about to
//! confirm. Windows does not separate programs of one user; the question that it asks, with the
//! signature of the helper, is the limit.
//!
//! # When the connection breaks
//!
//! Then nobody knows whether the last step happened. All steps fail from then on, and
//! [`Records`] stops the journal from hearing that something did not happen. To the journal this is
//! the same as a crash: drop [`Elevated`], which waits until the helper has ended, drop the
//! running operation without finishing it, and call `recover`, which looks at the disk. What recovery must clean up may need administrator rights as well;
//! it then waits until it can be reached, see `Journal::recover`.

#[cfg(windows)]
mod drives;
#[cfg(windows)]
mod folder;
#[cfg(windows)]
mod helper;
#[cfg(windows)]
mod pipe;
#[cfg(windows)]
mod process;
mod protocol;
mod serve;
#[cfg(windows)]
mod start;
#[cfg(test)]
mod tests;

#[cfg(windows)]
pub use helper::run as run_helper;

use crate::disk::{Disk, Facts};
use crate::effects::{Effect, Recorder};
use crate::paths::shown;
use gf_contracts::ops::ProtectedEntries;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use protocol::{Reply, Request, write_answer};
use std::ffi::OsString;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};

/// Steps that can run at the same time: the threads of a transfer, and some more.
const CONNECTIONS: usize = 12;

/// Both ends of a connection. Dropping it ends the other side.
trait Link: Read + Write + Send {}

impl<T: Read + Write + Send> Link for T {}

/// The disk as administrators can use it. Dropping it ends the helper.
pub struct Elevated {
    state: Mutex<State>,
    changed: Condvar,
    /// Waits until the helper has ended.
    ended: Box<dyn Fn() + Send + Sync>,
}

struct State {
    idle: Vec<Box<dyn Link>>,
    broken: bool,
}

/// Lists a folder that needs administrator rights, see `ops.readProtected`. Windows asks the
/// user first; `cancelled` when the user declines. The caller has checked the setting
/// `settings.protectedFolders`.
pub fn read_protected(folder: &Path, window: Option<isize>) -> Result<ProtectedEntries> {
    Elevated::start(window)?.read(folder)
}

impl Elevated {
    /// Asks the user for administrator rights and waits for the answer. The question appears in
    /// front of `window`. `cancelled` when the user declines.
    #[cfg(windows)]
    pub fn start(window: Option<isize>) -> Result<Self> {
        start::start(window)
    }

    #[cfg(not(windows))]
    pub fn start(_window: Option<isize>) -> Result<Self> {
        Err(ErrorCode::Unsupported.into())
    }

    /// `links` all lead to the same helper, for whose end `ended` waits.
    fn new(
        links: Vec<Box<dyn Link>>,
        user: &str,
        ended: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let elevated = Self {
            state: Mutex::new(State {
                idle: links,
                broken: false,
            }),
            changed: Condvar::new(),
            ended: Box::new(ended),
        };
        let mut links = std::mem::take(&mut elevated.lock().idle);
        for link in &mut links {
            let hello = Request::Hello {
                version: protocol::VERSION.into(),
                user: user.into(),
            };
            hello.write(link)?;
            if !matches!(Reply::read(link)?, Reply::Done) {
                return Err(ErrorKind::ConnectionRefused.into());
            }
        }
        elevated.lock().idle = links;
        Ok(elevated)
    }

    /// The helper is gone, and it is not known whether the last steps happened.
    pub fn is_broken(&self) -> bool {
        self.lock().broken
    }

    /// Contents of a folder, for the interface.
    pub fn read(&self, folder: &Path) -> Result<ProtectedEntries> {
        let mut entries = vec![];
        self.ask(&Request::Read(there(folder)), &mut never, &mut |reply| {
            match reply {
                Reply::Protected(part) => entries.extend(part),
                other => return Some(other),
            }
            None
        })
        .and_then(done)
        .map_err(|e| crate::paths::failed(&e, folder))?;
        Ok(ProtectedEntries { entries })
    }

    /// Sends a request and returns the last reply. `part` receives the ones before and returns
    /// those that it does not know.
    fn ask(
        &self,
        request: &Request,
        step: &mut dyn FnMut(u64) -> Result<()>,
        part: &mut dyn FnMut(Reply) -> Option<Reply>,
    ) -> io::Result<Reply> {
        let mut link = self.take()?;
        let result = exchange(&mut *link, request, step, part);
        let mut state = self.lock();
        match result {
            Ok(reply) if !state.broken => {
                state.idle.push(link);
                drop(state);
                self.changed.notify_one();
                Ok(reply)
            }
            // This one still got its answer.
            Ok(reply) => Ok(reply),
            Err(_) => {
                state.broken = true;
                // Ends the helper, once the other threads are done.
                state.idle.clear();
                drop(state);
                self.changed.notify_all();
                Err(ErrorKind::BrokenPipe.into())
            }
        }
    }

    fn take(&self) -> io::Result<Box<dyn Link>> {
        let mut state = self
            .changed
            .wait_while(self.lock(), |state| state.idle.is_empty() && !state.broken)
            .unwrap_or_else(|e| e.into_inner());
        state.idle.pop().ok_or(ErrorKind::BrokenPipe.into())
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn simple(&self, request: &Request) -> io::Result<Reply> {
        self.ask(request, &mut never, &mut Some)
    }

    /// What is in a folder, and the reply after that.
    fn entries(&self, request: &Request) -> io::Result<(Vec<(OsString, Facts)>, Reply)> {
        let mut entries = vec![];
        let reply = self.ask(request, &mut never, &mut |reply| match reply {
            Reply::Entries(part) => {
                entries.extend(part);
                None
            }
            other => Some(other),
        })?;
        Ok((entries, reply))
    }

    fn with_steps(
        &self,
        request: &Request,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<Reply> {
        let mut stopped = None;
        let mut step = |bytes| {
            step(bytes).inspect_err(|error| stopped = Some(error.clone()))?;
            Ok(())
        };
        let reply = self.ask(request, &mut step, &mut Some);
        match (reply, stopped) {
            // Its own reason, not that of the helper, which only knows that it was stopped.
            (Ok(Reply::Io(_) | Reply::Failed(_)) | Err(_), Some(stopped)) => Err(stopped),
            (Ok(Reply::Failed(error)), None) => Err(error),
            (Ok(reply), _) => Ok(reply),
            (Err(error), None) => Err(ErrorInfo::from_io(&error)),
        }
    }
}

impl Elevated {
    /// Ends the helper. Every step fails from now on.
    pub fn end(&self) {
        let mut state = self.lock();
        state.idle.clear();
        let broken = std::mem::replace(&mut state.broken, true);
        drop(state);
        self.changed.notify_all();
        if broken {
            // It may still be in the middle of steps whose answers nobody hears. The disk can
            // only be asked what happened when these are over.
            (self.ended)();
        }
    }
}

impl Drop for Elevated {
    fn drop(&mut self) {
        self.end();
    }
}

fn never(_: u64) -> Result<()> {
    Ok(())
}

fn exchange(
    link: &mut dyn Link,
    request: &Request,
    step: &mut dyn FnMut(u64) -> Result<()>,
    part: &mut dyn FnMut(Reply) -> Option<Reply>,
) -> io::Result<Reply> {
    let mut link = link;
    request.write(&mut link)?;
    loop {
        match Reply::read(&mut link)? {
            Reply::Step(bytes) => {
                let go_on = step(bytes).is_ok();
                write_answer(&mut link, go_on)?;
            }
            reply @ (Reply::Entries(_) | Reply::Protected(_)) => {
                if part(reply).is_some() {
                    return Err(ErrorKind::InvalidData.into());
                }
            }
            reply => return Ok(reply),
        }
    }
}

/// An answer that does not fit the question.
fn odd() -> io::Error {
    ErrorKind::InvalidData.into()
}

fn done(reply: Reply) -> io::Result<()> {
    match reply {
        Reply::Done => Ok(()),
        Reply::Io(error) => Err(error),
        _ => Err(odd()),
    }
}

fn done_or_info(reply: io::Result<Reply>) -> Result<()> {
    match reply {
        Ok(Reply::Failed(error)) => Err(error),
        reply => reply.and_then(done).map_err(|e| ErrorInfo::from_io(&e)),
    }
}

/// The path under which the helper finds an item.
#[cfg(windows)]
use drives::seen_by_helper as there;

#[cfg(not(windows))]
fn there(path: &Path) -> PathBuf {
    path.to_owned()
}

impl Disk for Elevated {
    fn facts(&self, path: &Path) -> io::Result<Facts> {
        match self.simple(&Request::Facts(there(path)))? {
            Reply::Facts(facts) => Ok(facts),
            reply => done(reply).and(Err(odd())),
        }
    }

    fn list(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        let (entries, reply) = self.entries(&Request::List(there(folder)))?;
        done(reply).map(|()| entries)
    }

    fn list_followed(&self, folder: &Path) -> io::Result<Vec<(OsString, Facts)>> {
        let (entries, reply) = self.entries(&Request::ListFollowed(there(folder)))?;
        done(reply).map(|()| entries)
    }

    fn list_judged(&self, folder: &Path, judged: &Facts) -> Result<Vec<(OsString, Facts)>> {
        let mut found = vec![];
        let reply = self.entries(&Request::ListJudged(there(folder), *judged));
        let reply = reply.map(|(entries, reply)| {
            found = entries;
            reply
        });
        done_or_info(reply).map_err(|e| e.at(shown(folder)))?;
        Ok(found)
    }

    fn create_folder(&self, path: &Path, like: Option<&Path>) -> io::Result<()> {
        done(self.simple(&Request::CreateFolder(there(path), like.map(there)))?)
    }

    fn copy(&self, from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> Result<()>) -> Result<()> {
        done_or_info(Ok(
            self.with_steps(&Request::Copy(there(from), there(to)), step)?
        ))
    }

    fn flush(&self, files: &[&Path]) -> io::Result<()> {
        let files = files.iter().map(|file| there(file)).collect();
        done(self.simple(&Request::Flush(files))?)
    }

    fn keeps_all(&self, original: &Path, copy: &Path) -> io::Result<bool> {
        match self.simple(&Request::KeepsAll(there(original), there(copy)))? {
            Reply::Same(all) => Ok(all),
            reply => done(reply).and(Err(odd())),
        }
    }

    fn same_contents(
        &self,
        a: &Path,
        b: &Path,
        step: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<bool> {
        match self.with_steps(&Request::SameContents(there(a), there(b)), step)? {
            Reply::Same(same) => Ok(same),
            reply => done_or_info(Ok(reply)).and(Err(ErrorCode::Internal.into())),
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        done(self.simple(&Request::Rename(there(from), there(to)))?)
    }

    fn replace(&self, from: &Path, to: &Path) -> io::Result<()> {
        done(self.simple(&Request::Replace(there(from), there(to)))?)
    }

    fn finish_folder(&self, path: &Path, like: &Facts) -> io::Result<()> {
        done(self.simple(&Request::FinishFolder(there(path), *like))?)
    }

    fn set_attributes(&self, path: &Path, attributes: u32) -> io::Result<()> {
        done(self.simple(&Request::SetAttributes(there(path), attributes))?)
    }

    fn set_attributes_judged(&self, path: &Path, judged: &Facts, attributes: u32) -> Result<()> {
        let request = Request::SetAttributesJudged(there(path), *judged, attributes);
        done_or_info(self.simple(&request)).map_err(|e| e.at(shown(path)))
    }

    fn remove_file(&self, path: &Path, expected: &Facts) -> Result<()> {
        done_or_info(self.simple(&Request::RemoveFile(there(path), *expected)))
    }

    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        done(self.simple(&Request::RemoveFolder(there(path)))?)
    }

    fn remove_folder_judged(&self, path: &Path, judged: &Facts) -> Result<()> {
        let request = Request::RemoveFolderJudged(there(path), *judged);
        done_or_info(self.simple(&request)).map_err(|e| e.at(shown(path)))
    }

    fn recycle(&self, path: &Path) -> Result<PathBuf> {
        match self.simple(&Request::Recycle(there(path))) {
            Ok(Reply::Place(place)) => Ok(place),
            reply => done_or_info(reply).and(Err(ErrorCode::Internal.into())),
        }
    }

    fn unrecycle(&self, recycled: &Path, to: &Path) -> io::Result<()> {
        done(self.simple(&Request::Unrecycle(there(recycled), there(to)))?)
    }
}

/// Records what an elevated operation does. Once the helper is gone it records nothing more,
/// because a step that seemed to fail may have happened.
pub struct Records<'a> {
    pub recorder: &'a dyn Recorder,
    pub elevated: &'a Elevated,
}

impl Records<'_> {
    fn check(&self) -> Result<()> {
        if self.elevated.is_broken() {
            return Err(ErrorInfo::from_io(&ErrorKind::BrokenPipe.into()));
        }
        Ok(())
    }
}

impl Recorder for Records<'_> {
    fn prefix(&self) -> &str {
        self.recorder.prefix()
    }

    fn staging(&self, folder: &Path) -> Result<()> {
        self.check()?;
        self.recorder.staging(folder)
    }

    fn announce(&self, changes: &[(Effect, Option<PathBuf>)]) -> Result<Vec<u64>> {
        self.check()?;
        self.recorder.announce(changes)
    }

    fn settle(&self, results: &[(u64, Option<Effect>)]) -> Result<()> {
        self.check()?;
        self.recorder.settle(results)
    }
}
