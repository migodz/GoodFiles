//! The processes of one kind, as the application sees them.

use crate::process::{LOOK, Process};
use crate::wire::{Frame, Kind, Request};
use crate::{Answer, Call, Failure, Profile};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::CancelToken;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(30);

/// Separate processes that start when they are needed and end when they have been idle.
/// Cheap to clone; all clones share the processes.
#[derive(Clone)]
pub struct Workers(Arc<Shared>);

struct Shared {
    profile: Profile,
    most: usize,
    idle: Duration,
    /// `None` when the folder of the application is unknown.
    program: Option<PathBuf>,
    state: Mutex<State>,
    /// A process became free, or there is room for another one.
    freed: Condvar,
}

#[derive(Default)]
struct State {
    /// Longest idle first.
    idle: Vec<(Instant, Process)>,
    /// Idle and reserved processes.
    count: usize,
    /// Whether a thread waits to end idle processes.
    watched: bool,
}

impl Workers {
    /// At most `most` processes, each handling one call at a time. None is started yet.
    ///
    /// Further calls wait until one is free, so allow for those that take long: a command of
    /// another application occupies its process until its dialog is closed.
    pub fn new(profile: Profile, most: usize) -> Self {
        let program = std::env::current_exe().ok().map(|application| {
            application.with_file_name(format!("goodfiles-worker{}", std::env::consts::EXE_SUFFIX))
        });
        Self::build(profile, most, program, IDLE)
    }

    /// Ends processes after this time without a call, instead of 30 seconds.
    pub fn idle_for(self, idle: Duration) -> Self {
        Self::build(self.0.profile, self.0.most, self.0.program.clone(), idle)
    }

    /// Starts another program than `goodfiles-worker.exe` beside the application. For tests.
    pub fn program(self, program: PathBuf) -> Self {
        Self::build(self.0.profile, self.0.most, Some(program), self.0.idle)
    }

    fn build(profile: Profile, most: usize, program: Option<PathBuf>, idle: Duration) -> Self {
        Self(Arc::new(Shared {
            profile,
            most: most.max(1),
            idle,
            program,
            state: Mutex::default(),
            freed: Condvar::new(),
        }))
    }

    /// Calls a function in any of the processes and waits for its answer; when all are busy,
    /// first for one of them. Cancelling takes effect within 200 ms.
    ///
    /// When a process that has handled calls before crashes, an earlier file may be the cause.
    /// The call then runs a second time in a new process, so it must be safe to repeat.
    pub fn call<C: Call>(
        &self,
        params: &C::Params,
        cancel: &CancelToken,
    ) -> Result<Answer<C::Result>, Failure> {
        let mut worker = self.take(false, cancel)?;
        let used = worker.used;
        match worker.call::<C>(params, cancel) {
            Err(Failure::Crashed) if used => {
                drop(worker);
                self.take(true, cancel)?.call::<C>(params, cancel)
            }
            result => result,
        }
    }

    /// Takes one process for calls that belong together, such as building a menu and then
    /// running one of its commands, or reading a document page by page to show progress.
    /// Dropping the result returns the process, with everything that the functions keep in
    /// it, such as the menu; the first of the calls should replace that.
    ///
    /// Prefers a process that has loaded its libraries. When [`Worker::used`] says so and the
    /// calls end with [`Failure::Crashed`], something earlier may be the cause: begin again
    /// with [`Workers::reserve_new`] before blaming the file or the extension.
    pub fn reserve(&self, cancel: &CancelToken) -> Result<Worker, Failure> {
        self.take(false, cancel)
    }

    /// Like [`Workers::reserve`], but always a process that has not handled any call.
    pub fn reserve_new(&self, cancel: &CancelToken) -> Result<Worker, Failure> {
        self.take(true, cancel)
    }

    fn take(&self, fresh: bool, cancel: &CancelToken) -> Result<Worker, Failure> {
        let shared = &self.0;
        let mut state = shared.lock();
        loop {
            if cancel.is_cancelled() {
                // The news that woke this call may be meant for another one.
                shared.freed.notify_one();
                return Err(Failure::Cancelled);
            }
            // The one used last, so that the others can end.
            if !fresh && let Some((_, mut process)) = state.idle.pop() {
                if process.running() {
                    return Ok(self.worker(process, true));
                }
                state.count -= 1;
            } else if state.count < shared.most {
                state.count += 1;
                drop(state);
                return self.start().map_err(|error| {
                    shared.lock().count -= 1;
                    shared.freed.notify_one();
                    Failure::NotStarted(error)
                });
            } else if !state.idle.is_empty() {
                state.idle.remove(0);
                state.count -= 1;
            } else {
                (state, _) = shared
                    .freed
                    .wait_timeout(state, LOOK)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
    }

    fn start(&self) -> io::Result<Worker> {
        let program = self.0.program.as_ref();
        let program = program.ok_or(io::ErrorKind::NotFound)?;
        Ok(self.worker(Process::start(program, self.0.profile)?, false))
    }

    fn worker(&self, process: Process, used: bool) -> Worker {
        Worker {
            shared: self.0.clone(),
            process: Some(process),
            used,
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ends processes that were idle for long enough. Returns when to look again.
    fn end_idle(&self) -> Option<Duration> {
        let mut state = self.lock();
        while let Some((since, _)) = state.idle.first() {
            let left = self.idle.saturating_sub(since.elapsed());
            if !left.is_zero() {
                return Some(left);
            }
            state.idle.remove(0);
            state.count -= 1;
        }
        state.watched = false;
        None
    }
}

/// Holds no reference while it sleeps, so it does not keep the processes running.
fn watch(shared: &Weak<Shared>, mut wait: Duration) {
    loop {
        std::thread::sleep(wait);
        match shared.upgrade().and_then(|shared| shared.end_idle()) {
            Some(left) => wait = left,
            None => return,
        }
    }
}

/// A process that nothing else uses. See [`Workers::reserve`].
pub struct Worker {
    shared: Arc<Shared>,
    /// `None` after it ended.
    process: Option<Process>,
    used: bool,
}

impl Worker {
    /// For `AllowSetForegroundWindow`, before a call that shows a window. `None` after the
    /// process ended.
    pub fn process_id(&self) -> Option<u32> {
        self.process.as_ref().map(Process::id)
    }

    /// Whether the process has handled calls, also before it was reserved.
    pub fn used(&self) -> bool {
        self.used
    }

    /// Calls a function in this process, once. After a crash, a missing answer or a
    /// cancellation of a running call the process is gone, and further calls fail with
    /// [`Failure::Crashed`].
    pub fn call<C: Call>(
        &mut self,
        params: &C::Params,
        cancel: &CancelToken,
    ) -> Result<Answer<C::Result>, Failure> {
        let request = Request {
            name: C::NAME.to_owned(),
            limited: C::LIMIT.is_some(),
            params: serde_json::to_value(params).map_err(|_| refused(ErrorCode::Internal))?,
        };
        let request =
            Frame::new(Kind::Call, &request, vec![]).map_err(|_| refused(ErrorCode::TooLarge))?;
        let process = self.process.as_mut().ok_or(Failure::Crashed)?;
        // Nothing may begin that the user no longer wants.
        if cancel.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        self.used = true;
        let answer = process
            .call(request, C::LIMIT, cancel)
            .and_then(understand::<C>);
        if !matches!(answer, Ok(_) | Err(Failure::Refused(_))) {
            process.end();
            self.process = None;
        }
        answer
    }
}

fn refused(code: ErrorCode) -> Failure {
    Failure::Refused(code.into())
}

/// Reads the text as the type it should have and nothing else, because the process may be
/// under the control of a malicious file.
fn understand<C: Call>(frame: Frame) -> Result<Answer<C::Result>, Failure> {
    let Frame { kind, text, bytes } = frame;
    if kind == Kind::Failed {
        let error: ErrorInfo = serde_json::from_slice(&text).map_err(|_| Failure::Crashed)?;
        return Err(Failure::Refused(error));
    }
    let result = serde_json::from_slice(&text).map_err(|_| Failure::Crashed)?;
    Ok(Answer { result, bytes })
}

impl Drop for Worker {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        match self.process.take() {
            Some(process) => state.idle.push((Instant::now(), process)),
            None => state.count -= 1,
        }
        let watch_now = !state.idle.is_empty() && !state.watched;
        if watch_now {
            let shared = Arc::downgrade(&self.shared);
            let wait = self.shared.idle;
            let started = std::thread::Builder::new()
                .name("worker watch".into())
                .spawn(move || watch(&shared, wait));
            state.watched = started.is_ok();
        }
        drop(state);
        self.shared.freed.notify_one();
    }
}
