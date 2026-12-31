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
//!   `goodfiles.exe` from its own folder. It holds on to that process and to its file while it
//!   checks them, and forbids the other side to act in its name.
//! - The application asks Windows which process connected and only speaks to the one that it
//!   started. It holds on to that process, so that the number cannot be used again.
//! - Both check that the program of the other side is signed by the same publisher, see `trust`.
//!   The application does so before it starts the helper, whose file it holds until then.
//! - The helper loads libraries from the folder of Windows only, also those that Windows loads
//!   before `main`, see `build.rs`: its own folder can usually be written by the user.
//! - The helper takes exact paths only, serves one attempt, and ends with the application, with
//!   the attempt, or when the application has been silent for half an hour.
//!
//! What remains: a program that already runs as this user can change `goodfiles.exe` in memory,
//! or have it load a foreign library, as it could with any installer that the user is about to
//! confirm. Windows does not separate programs of one user; the question that it asks is the
//! limit. An operation works with paths, too: whoever may write to a folder can replace a folder
//! inside with a link between two steps. The steps do not follow a link that is the item itself
//! or the folder that is listed; links above that are not refused, because the user may well work
//! in a folder that is reached through one.
//!
//! # When the connection breaks
//!
//! Then nobody knows whether the last step happened. All steps fail from then on, and
//! [`Records`] stops the journal from hearing that something did not happen. To the journal this
//! is the same as a crash: call [`Elevated::end`], and only when the helper has ended drop the
//! running operation without finishing it and call `recover`, which looks at the disk. A step on a
//! network drive that does not answer can keep the helper for long; [`Elevated::wait`] waits for
//! that. When the application itself is gone, the helper does not finish such a step but ends
//! within about a second, before a new application begins to recover. Only a request that a
//! driver does not give up can keep it longer. What recovery must clean up may need administrator rights as well; it then waits until it
//! can be reached, see `Journal::recover`.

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
mod trust;

#[cfg(windows)]
pub use helper::run as run_helper;
#[cfg(windows)]
pub use trust::is_signed;

use crate::disk::{Disk, Facts};
use crate::effects::{Effect, Recorder, Stamp};
use crate::paths::shown;
use gf_contracts::ops::ProtectedEntries;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use protocol::{Reply, Request, write_answer};
use std::ffi::OsString;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Steps that can run at the same time: the threads of a transfer, and some more.
const CONNECTIONS: usize = 12;

/// Both ends of a connection. Dropping it ends the other side.
trait Link: Read + Write + Send {}

impl<T: Read + Write + Send> Link for T {}

/// How often the helper hears that the application is still there, well within the time after
/// which it gives up.
const SIGN_OF_LIFE: Duration = Duration::from_secs(10 * 60);

/// How long the end of the helper is waited for: longer than writing out what a fast drive has in
/// its memory.
const PATIENCE: Duration = Duration::from_secs(60);

/// Waits for the end of the helper, and tells whether it ended in that time.
type Ended = Box<dyn Fn(Duration) -> bool + Send + Sync>;

/// The disk as administrators can use it. Dropping it ends the helper.
pub struct Elevated {
    links: Arc<Links>,
    ended: Ended,
}

/// The connections to the helper.
struct Links {
    state: Mutex<State>,
    changed: Condvar,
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
        mut links: Vec<Box<dyn Link>>,
        user: &str,
        sign_of_life: Duration,
        ended: impl Fn(Duration) -> bool + Send + Sync + 'static,
    ) -> io::Result<Self> {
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
        let links = Arc::new(Links {
            state: Mutex::new(State {
                idle: links,
                broken: false,
            }),
            changed: Condvar::new(),
        });
        let living = links.clone();
        std::thread::Builder::new()
            .name("elevated".into())
            .spawn(move || living.show_life(sign_of_life))?;
        Ok(Self {
            links,
            ended: Box::new(ended),
        })
    }

    /// The helper is gone, and it is not known whether the last steps happened.
    pub fn is_broken(&self) -> bool {
        self.links.lock().broken
    }

    /// Contents of a folder, for the interface.
    pub fn read(&self, folder: &Path) -> Result<ProtectedEntries> {
        let mut entries = vec![];
        self.links
            .ask(&Request::Read(there(folder)), &mut never, &mut |reply| {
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

    /// What is in a folder, and the reply after that.
    fn entries(&self, request: &Request) -> io::Result<(Vec<(OsString, Facts)>, Reply)> {
        let mut entries = vec![];
        let reply = self
            .links
            .ask(request, &mut never, &mut |reply| match reply {
                Reply::Entries(part) => {
                    entries.extend(part);
                    None
                }
                other => Some(other),
            })?;
        Ok((entries, reply))
    }

    fn simple(&self, request: &Request) -> io::Result<Reply> {
        self.links.ask(request, &mut never, &mut Some)
    }

    /// Ends the helper. Every step fails from now on. `false` when the helper is still in the
    /// middle of a step after a minute: then the disk cannot be asked yet what happened.
    pub fn end(&self) -> bool {
        // It may be in the middle of steps whose answers nobody hears.
        !self.links.cut() || (self.ended)(PATIENCE)
    }

    /// Waits until the helper has ended, however long that takes. After [`Elevated::end`].
    pub fn wait(&self) {
        while !(self.ended)(PATIENCE) {}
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
        let reply = self.links.ask(request, &mut step, &mut Some);
        match (reply, stopped) {
            // Its own reason, not that of the helper, which only knows that it was stopped.
            (Ok(Reply::Io(_) | Reply::Failed(_)) | Err(_), Some(stopped)) => Err(stopped),
            (Ok(Reply::Failed(error)), None) => Err(error),
            (Ok(reply), _) => Ok(reply),
            (Err(error), None) => Err(ErrorInfo::from_io(&error)),
        }
    }
}

impl Links {
    /// Says at intervals that the application is still there.
    fn show_life(&self, interval: Duration) {
        loop {
            let (mut state, _) = self
                .changed
                .wait_timeout_while(self.lock(), interval, |state| !state.broken)
                .unwrap_or_else(|e| e.into_inner());
            if state.broken {
                return;
            }
            // When all are busy, the helper has something to do.
            let link = state.idle.pop();
            drop(state);
            if let Some(link) = link {
                let _ = self.ask_on(link, &Request::Wait, &mut never, &mut Some);
            }
        }
    }

    /// Closes the connections, and tells whether they were broken before.
    fn cut(&self) -> bool {
        let mut state = self.lock();
        state.idle.clear();
        let broken = std::mem::replace(&mut state.broken, true);
        drop(state);
        self.changed.notify_all();
        broken
    }

    /// Sends a request and returns the last reply. `part` receives the ones before and returns
    /// those that it does not know.
    fn ask(
        &self,
        request: &Request,
        step: &mut dyn FnMut(u64) -> Result<()>,
        part: &mut dyn FnMut(Reply) -> Option<Reply>,
    ) -> io::Result<Reply> {
        self.ask_on(self.take()?, request, step, part)
    }

    fn ask_on(
        &self,
        mut link: Box<dyn Link>,
        request: &Request,
        step: &mut dyn FnMut(u64) -> Result<()>,
        part: &mut dyn FnMut(Reply) -> Option<Reply>,
    ) -> io::Result<Reply> {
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

/// Names an item in an error as the application knows it.
fn as_asked(mut error: ErrorInfo, asked: &[&Path]) -> ErrorInfo {
    let names = asked.iter().map(|path| (shown(&there(path)), shown(path)));
    error.path = error.path.map(|path| named(path, names));
    error
}

/// `names` tells under which path the helper finds an item, and which one the user sees.
fn named(path: String, names: impl IntoIterator<Item = (String, String)>) -> String {
    let below = |(there, here): (String, String)| {
        let rest = path.strip_prefix(&there)?;
        let inside = rest.is_empty() || rest.starts_with(std::path::is_separator);
        inside.then(|| format!("{here}{rest}"))
    };
    names.into_iter().find_map(below).unwrap_or(path)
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

    #[cfg(windows)]
    fn volume(&self, path: &Path) -> Option<u64> {
        // Everyone may ask for that.
        crate::disk::windows::WindowsDisk.volume(path)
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
        self.with_steps(&Request::Copy(there(from), there(to)), step)
            .and_then(|reply| done_or_info(Ok(reply)))
            .map_err(|error| as_asked(error, &[from, to]))
    }

    fn flush(&self, files: &[&Path]) -> io::Result<()> {
        let mut files = files.iter().map(|file| there(file)).peekable();
        while files.peek().is_some() {
            // Usually all of them. A request that is too large would break the connection.
            let mut room = protocol::PATHS;
            let part = std::iter::from_fn(|| {
                let size = protocol::size_of_path(files.peek()?);
                // Never none: one path fits in any case.
                if size > room && room < protocol::PATHS {
                    return None;
                }
                room = room.saturating_sub(size);
                files.next()
            });
            let part = part.collect();
            done(self.simple(&Request::Flush(part))?)?;
        }
        Ok(())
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
        let reply = self.with_steps(&Request::SameContents(there(a), there(b)), step);
        match reply.map_err(|error| as_asked(error, &[a, b]))? {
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
            .map_err(|error| as_asked(error, &[path]))
    }

    fn remove_folder(&self, path: &Path) -> io::Result<()> {
        done(self.simple(&Request::RemoveFolder(there(path)))?)
    }

    fn remove_folder_judged(&self, path: &Path, judged: &Facts) -> Result<()> {
        let request = Request::RemoveFolderJudged(there(path), *judged);
        done_or_info(self.simple(&request)).map_err(|e| e.at(shown(path)))
    }

    fn bin_limit(&self, path: &Path) -> Option<u64> {
        // The settings of the user, for which no rights are needed.
        crate::recycle::limit(path)
    }

    fn recycle(&self, path: &Path) -> Result<PathBuf> {
        match self.simple(&Request::Recycle(there(path))) {
            Ok(Reply::Place(place)) => Ok(place),
            reply => done_or_info(reply)
                .map_err(|error| as_asked(error, &[path]))
                .and(Err(ErrorCode::Internal.into())),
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

    fn reversed(&self, effects: &[u64]) -> Result<()> {
        self.check()?;
        self.recorder.reversed(effects)
    }

    fn kept(&self, effect: u64, stamp: Stamp) -> Result<()> {
        self.check()?;
        self.recorder.kept(effect, stamp)
    }

    fn set_aside(&self, places: &[(PathBuf, Option<u64>)]) -> Result<()> {
        self.check()?;
        self.recorder.set_aside(places)
    }

    fn nothing_aside(&self) -> Result<()> {
        self.check()?;
        self.recorder.nothing_aside()
    }

    fn refine(&self, effect: u64, parts: &[Effect]) -> Result<Vec<u64>> {
        self.check()?;
        self.recorder.refine(effect, parts)
    }
}
