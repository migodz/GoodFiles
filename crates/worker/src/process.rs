//! One separate process and the thread that talks to it.

use crate::wire::{self, Reply};
use crate::{Failure, Profile};
use gf_runtime::CancelToken;
use serde_json::Value;
use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// How often a waiting call looks at its cancel token. An answer wakes it at once.
pub(crate) const LOOK: Duration = Duration::from_millis(50);
/// A cancelled call may still finish within this time, which is cheaper than a new process.
const GRACE: Duration = Duration::from_millis(100);

/// Dropping it lets the process end by itself.
pub(crate) struct Process {
    child: Child,
    requests: Sender<Vec<u8>>,
    replies: Receiver<io::Result<(Reply, Vec<u8>)>>,
}

impl Process {
    pub fn start(program: &Path, profile: Profile) -> io::Result<Self> {
        let mut command = Command::new(program);
        command
            .arg(profile.name())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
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
        let (requests, next) = channel::<Vec<u8>>();
        let (reply, replies) = channel();
        // Reading a pipe cannot time out, so a thread does it. It ends with the process, or
        // when `requests` is dropped; the process then sees the end of its input.
        std::thread::Builder::new()
            .name("worker pipe".into())
            .spawn(move || {
                for request in next {
                    if let Err(error) = io::Write::write_all(&mut to, &request) {
                        let _ = reply.send(Err(error));
                        return;
                    }
                    loop {
                        let answer = wire::read(&mut from);
                        let more = matches!(answer, Ok((Reply::Alive, _)));
                        let failed = answer.is_err();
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
        })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Unless the result is `Ok` or `Refused`, the process is of no more use.
    pub fn call(
        &mut self,
        request: Vec<u8>,
        limit: Option<Duration>,
        cancel: &CancelToken,
    ) -> Result<(Value, Vec<u8>), Failure> {
        let result = self.talk(request, limit, cancel);
        if !matches!(result, Ok(_) | Err(Failure::Refused(_))) {
            // Without waiting for the end: a process that reads from a network drive which does
            // not respond can take long to go.
            let _ = self.child.kill();
        }
        result
    }

    fn talk(
        &mut self,
        request: Vec<u8>,
        limit: Option<Duration>,
        cancel: &CancelToken,
    ) -> Result<(Value, Vec<u8>), Failure> {
        self.requests.send(request).map_err(|_| Failure::Crashed)?;
        let mut heard = Instant::now();
        let mut cancelled = None;
        loop {
            match self.replies.recv_timeout(LOOK) {
                Ok(Ok((Reply::Alive, _))) => heard = Instant::now(),
                Ok(Ok((Reply::Done(result), bytes))) => return Ok((result, bytes)),
                Ok(Ok((Reply::Failed(error), _))) => return Err(Failure::Refused(error)),
                Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return Err(Failure::Crashed),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if cancel.is_cancelled()
                && cancelled.get_or_insert_with(Instant::now).elapsed() >= GRACE
            {
                return Err(Failure::Cancelled);
            }
            if limit.is_some_and(|limit| heard.elapsed() >= limit) {
                return Err(Failure::NoAnswer);
            }
        }
    }
}
