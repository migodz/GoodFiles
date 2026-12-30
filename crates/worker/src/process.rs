//! One separate process and the thread that talks to it.

use crate::wire::{Frame, Kind};
use crate::{Failure, Profile};
use gf_runtime::CancelToken;
use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// How often a waiting call looks at its cancel token. An answer wakes it at once.
pub(crate) const LOOK: Duration = Duration::from_millis(20);
/// A cancelled call may still finish within this time, which is cheaper than a new process.
const GRACE: Duration = Duration::from_millis(100);
/// For the start of a process, which is not counted as part of the call.
const START_LIMIT: Duration = Duration::from_secs(10);

/// Dropping it lets the process end by itself.
pub(crate) struct Process {
    child: Child,
    requests: Sender<Frame>,
    replies: Receiver<io::Result<Frame>>,
    ready: bool,
}

impl Process {
    pub fn start(program: &Path, profile: Profile) -> io::Result<Self> {
        let mut command = Command::new(program);
        command
            .arg(profile.name())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Panics of the functions are visible during development.
            .stderr(if cfg!(debug_assertions) {
                Stdio::inherit()
            } else {
                Stdio::null()
            });
        // The folder in which the application was started must not stay in use, and no library
        // may be loaded from it.
        if let Some(folder) = program.parent() {
            command.current_dir(folder);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
        }
        let mut child = command.spawn()?;
        let (Some(mut to), Some(mut from)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        let (requests, next) = channel::<Frame>();
        let (reply, replies) = channel();
        // Reading a pipe cannot time out, so a thread does it. It ends with the process, or
        // when `requests` is dropped; the process then sees the end of its input.
        std::thread::Builder::new()
            .name("worker pipe".into())
            .spawn(move || {
                for request in next {
                    if let Err(error) = request.write(&mut to) {
                        let _ = reply.send(Err(error));
                        return;
                    }
                    loop {
                        let answer = Frame::read(&mut from);
                        let failed = answer.is_err();
                        let more = answer
                            .as_ref()
                            .is_ok_and(|frame| matches!(frame.kind, Kind::Ready | Kind::Alive));
                        if reply.send(answer).is_err() || failed {
                            return;
                        }
                        if !more {
                            break;
                        }
                    }
                }
            })?;
        Ok(Self {
            child,
            requests,
            replies,
            ready: false,
        })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Returns the frame that ends the call. Without one the process is of no more use.
    pub fn call(
        &mut self,
        request: Frame,
        limit: Option<Duration>,
        cancel: &CancelToken,
    ) -> Result<Frame, Failure> {
        let result = self.talk(request, limit, cancel);
        if result.is_err() {
            self.end();
        }
        result
    }

    /// Without waiting for the end: a process that reads from a network drive which does not
    /// respond can take long to go.
    pub fn end(&mut self) {
        let _ = self.child.kill();
    }

    fn talk(
        &mut self,
        request: Frame,
        limit: Option<Duration>,
        cancel: &CancelToken,
    ) -> Result<Frame, Failure> {
        self.requests.send(request).map_err(|_| Failure::Crashed)?;
        let mut heard = Instant::now();
        let mut cancelled = None;
        loop {
            match self.replies.recv_timeout(LOOK) {
                Ok(Ok(frame)) => match frame.kind {
                    Kind::Done | Kind::Failed => return Ok(frame),
                    Kind::Ready | Kind::Alive => {
                        self.ready = true;
                        heard = Instant::now();
                    }
                    Kind::Call => return Err(Failure::Crashed),
                },
                Ok(Err(error)) if !self.ready => return Err(Failure::NotStarted(error)),
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return Err(Failure::Crashed),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if cancel.is_cancelled()
                && cancelled.get_or_insert_with(Instant::now).elapsed() >= GRACE
            {
                return Err(Failure::Cancelled);
            }
            if !self.ready && heard.elapsed() >= START_LIMIT {
                return Err(Failure::NotStarted(io::ErrorKind::TimedOut.into()));
            }
            if self.ready && limit.is_some_and(|limit| heard.elapsed() >= limit) {
                return Err(Failure::NoAnswer);
            }
        }
    }
}
