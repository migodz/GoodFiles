//! Runs the local model in `llama-server.exe`, only while there is work for it.
//!
//! The process listens on this computer only and answers nobody without a key that is new each
//! time. It receives the key in its environment, because every program can read command lines.

use super::ModelFiles;
use super::{hex, program, system};
use crate::http::{Http, Method, Request};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{CancelToken, Result};
use std::io::{self, ErrorKind, Read};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Tokens for the prompt and the answer together.
pub const CONTEXT: usize = 8_192;

/// Longest time from the start of the process until the model answers, from a slow disk.
const START_LIMIT: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_millis(50);
/// End of the log that is kept to find out why the process ended.
const LOG: usize = 16 << 10;

/// Where the model answers, in the form of the OpenAI Chat Completions API.
#[derive(Clone)]
pub struct Endpoint {
    /// Without a slash at the end; `/chat/completions` follows.
    pub base_url: String,
    pub key: String,
}

pub struct Server {
    shared: Arc<Shared>,
    http: Arc<dyn Http>,
    launch: Box<dyn Launch>,
    /// Held by the caller that starts the process, while others wait.
    starting: Mutex<()>,
    idle: Duration,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    active: Option<Active>,
    /// Processes that were started, to tell them apart.
    count: u64,
    /// Grows with each `stop`, so that a start in progress notices it.
    stops: u64,
    /// The graphics card did not work, so it is not tried again until the application ends.
    without_graphics: bool,
}

struct Active {
    process: Box<dyn Process>,
    endpoint: Endpoint,
    leases: usize,
    used: Instant,
    graphics: bool,
    /// `State::count` at its start.
    number: u64,
}

/// Keeps the process running for as long as it is held.
pub struct Lease {
    endpoint: Endpoint,
    shared: Arc<Shared>,
    number: u64,
}

impl Lease {
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        if let Some(active) = state.active.as_mut()
            && active.number == self.number
        {
            active.leases -= 1;
            active.used = Instant::now();
            drop(state);
            self.shared.changed.notify_all();
        }
    }
}

struct Start<'a> {
    files: &'a ModelFiles,
    port: u16,
    key: &'a str,
    graphics: bool,
}

trait Launch: Send + Sync {
    fn launch(&self, start: &Start) -> io::Result<Box<dyn Process>>;
}

/// Dropping it ends the process.
trait Process: Send {
    fn ended(&mut self) -> Option<End>;
}

struct End {
    code: Option<u32>,
    /// Its last lines.
    log: String,
}

/// The process ended by itself.
pub struct Fault {
    pub reason: ErrorInfo,
    /// It used the graphics card.
    pub graphics: bool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end_when_idle(&self, number: u64, idle: Duration) {
        let mut state = self.lock();
        while let Some(active) = state.active.as_ref().filter(|a| a.number == number) {
            let left = idle.saturating_sub(active.used.elapsed());
            state = if active.leases > 0 {
                let waited = self.changed.wait(state);
                waited.unwrap_or_else(PoisonError::into_inner)
            } else if left.is_zero() {
                let active = state.active.take();
                drop(state);
                drop(active);
                return;
            } else {
                let waited = self.changed.wait_timeout(state, left);
                waited.unwrap_or_else(PoisonError::into_inner).0
            };
        }
    }
}

impl Server {
    /// The process ends after nobody needed it for `idle`.
    pub fn new(http: Arc<dyn Http>, idle: Duration) -> Self {
        Self::with(http, Box::new(Program("llama-server.exe")), idle)
    }

    fn with(http: Arc<dyn Http>, launch: Box<dyn Launch>, idle: Duration) -> Self {
        Self {
            shared: Arc::default(),
            http,
            launch,
            starting: Mutex::default(),
            idle,
        }
    }

    /// Starts the process unless it runs, and waits until the model is loaded.
    ///
    /// Fails with `verificationFailed` when the program is not the one that was installed, with
    /// `accessDenied` when Windows or a virus scanner blocks it, with `unavailable` when Windows
    /// lacks a library that it needs, and with `outOfMemory`.
    pub fn open(&self, files: &ModelFiles, cancel: &CancelToken) -> Result<Lease> {
        if !files.model.is_file() || !files.vision.is_file() {
            return Err(ErrorCode::ModelMissing.into());
        }
        let _starting = loop {
            cancel.check()?;
            if let Some(lease) = self.join() {
                return Ok(lease);
            }
            if let Ok(guard) = self.starting.try_lock() {
                break guard;
            }
            thread::sleep(LOOK);
        };
        // It may have been started between the two looks.
        if let Some(lease) = self.join() {
            return Ok(lease);
        }
        let (stops, without_graphics) = {
            let state = self.shared.lock();
            (state.stops, state.without_graphics)
        };
        // Cannot be changed until the process has loaded them.
        let _held = program::check(&files.program, files.contents, cancel)?;
        if without_graphics {
            return self.start(files, false, stops, cancel);
        }
        match self.start(files, true, stops, cancel) {
            Err(error) if matches!(error.code, ErrorCode::Internal | ErrorCode::OutOfMemory) => {
                let lease = self.start(files, false, stops, cancel)?;
                self.shared.lock().without_graphics = true;
                Ok(lease)
            }
            result => result,
        }
    }

    /// Ends the process, also while it starts.
    pub fn stop(&self) {
        let mut state = self.shared.lock();
        state.stops += 1;
        let active = state.active.take();
        drop(state);
        drop(active);
        self.shared.changed.notify_all();
    }

    /// Why the process ended by itself, told once.
    pub fn fault(&self) -> Option<Fault> {
        let mut state = self.shared.lock();
        let active = state.active.as_mut()?;
        let end = active.process.ended()?;
        let graphics = active.graphics;
        state.active = None;
        state.without_graphics |= graphics;
        drop(state);
        self.shared.changed.notify_all();
        let reason = end.reason();
        Some(Fault { reason, graphics })
    }

    fn join(&self) -> Option<Lease> {
        self.fault();
        let mut state = self.shared.lock();
        let active = state.active.as_mut()?;
        active.leases += 1;
        Some(Lease {
            endpoint: active.endpoint.clone(),
            shared: self.shared.clone(),
            number: active.number,
        })
    }

    fn start(
        &self,
        files: &ModelFiles,
        graphics: bool,
        stops: u64,
        cancel: &CancelToken,
    ) -> Result<Lease> {
        let port = free_port().map_err(|error| ErrorInfo::from_io(&error))?;
        let key = new_key()?;
        let start = Start {
            files,
            port,
            key: &key,
            graphics,
        };
        let mut process = self
            .launch
            .launch(&start)
            .map_err(|error| not_started(&error, &files.program))?;
        self.wait(process.as_mut(), port, stops, cancel)?;

        let endpoint = Endpoint {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            key,
        };
        let mut state = self.shared.lock();
        if state.stops != stops {
            return Err(ErrorCode::Cancelled.into());
        }
        state.count += 1;
        let number = state.count;
        state.active = Some(Active {
            process,
            endpoint: endpoint.clone(),
            leases: 1,
            used: Instant::now(),
            graphics,
            number,
        });
        drop(state);
        let lease = Lease {
            endpoint,
            shared: self.shared.clone(),
            number,
        };
        let (shared, idle) = (self.shared.clone(), self.idle);
        let thread = thread::Builder::new()
            .name("local model".into())
            .spawn(move || shared.end_when_idle(number, idle));
        if let Err(error) = thread {
            self.stop();
            return Err(ErrorInfo::from_io(&error));
        }
        Ok(lease)
    }

    /// Until the model is loaded.
    fn wait(
        &self,
        process: &mut dyn Process,
        port: u16,
        stops: u64,
        cancel: &CancelToken,
    ) -> Result<()> {
        let health = Request {
            method: Method::Get,
            url: format!("http://127.0.0.1:{port}/health"),
            headers: Vec::new(),
            body: Vec::new(),
        };
        let began = Instant::now();
        while began.elapsed() < START_LIMIT {
            cancel.check()?;
            if self.shared.lock().stops != stops {
                return Err(ErrorCode::Cancelled.into());
            }
            let healthy = match self.http.send(&health, cancel) {
                Ok(answer) => answer.status == 200,
                Err(error)
                    if matches!(error.code, ErrorCode::Cancelled | ErrorCode::Unavailable) =>
                {
                    return Err(error);
                }
                Err(_) => false,
            };
            // Looked at last: when the process is gone, somebody else answered on its port.
            if let Some(end) = process.ended() {
                return Err(end.reason());
            }
            if healthy {
                return Ok(());
            }
            thread::sleep(LOOK);
        }
        Err(ErrorCode::Internal.into())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Another program can take the port before the process does. The process then ends at once.
fn free_port() -> io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port())
}

fn new_key() -> Result<String> {
    let bytes = system::random().map_err(|error| ErrorInfo::from_io(&error))?;
    Ok(hex(&bytes))
}

impl End {
    fn reason(&self) -> ErrorInfo {
        // The code with which Windows ends a process is an NTSTATUS.
        let code = match self.code {
            // Smart App Control or a rule of the administrator blocked a library, and did not
            // allow access to one.
            Some(0xC0E9_0000..=0xC0E9_FFFF | 0xC000_0022) => ErrorCode::AccessDenied,
            // No such library, which is mostly the Visual C++ runtime.
            Some(0xC000_0135) => ErrorCode::Unavailable,
            Some(0xC000_0017 | 0xC000_009A | 0xC000_012D) => ErrorCode::OutOfMemory,
            _ => self.logged(),
        };
        ErrorInfo {
            code,
            path: None,
            // As HRESULT_FROM_NT does.
            os_code: self.code.filter(|c| c >> 30 == 3).map(|c| c | 0x1000_0000),
        }
    }

    fn logged(&self) -> ErrorCode {
        let log = self.log.to_lowercase();
        let signs = [
            "out of memory",
            "outofhostmemory",
            "outofdevicememory",
            "failed to allocate",
            "unable to allocate",
            "bad allocation",
        ];
        if signs.iter().any(|sign| log.contains(sign)) {
            ErrorCode::OutOfMemory
        } else {
            ErrorCode::Internal
        }
    }
}

fn not_started(error: &io::Error, program: &Path) -> ErrorInfo {
    let code = match error.raw_os_error().filter(|_| cfg!(windows)) {
        // Virus found; blocked by a rule of the administrator, or by Smart App Control, which
        // tells its reasons apart.
        Some(225 | 226 | 1260 | 4550..=4559 | 4580..=4582) => ErrorCode::AccessDenied,
        Some(8 | 14 | 1455) => ErrorCode::OutOfMemory,
        _ => ErrorInfo::from_io(error).code,
    };
    ErrorInfo {
        code,
        ..ErrorInfo::from_io(error).at(program.to_string_lossy())
    }
}

/// Starts the program of this name.
struct Program(&'static str);

impl Launch for Program {
    fn launch(&self, start: &Start) -> io::Result<Box<dyn Process>> {
        let folder = &start.files.program;
        let mut command = Command::new(folder.join(self.0));
        // Settings of the user's own llama.cpp must not reach this one.
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("LLAMA_") {
                command.env_remove(name);
            }
        }
        command
            .env("LLAMA_API_KEY", start.key)
            .arg("--model")
            .arg(&start.files.model)
            .arg("--mmproj")
            .arg(&start.files.vision)
            .args(["--host", "127.0.0.1", "--port", &start.port.to_string()])
            .args(["--ctx-size", &CONTEXT.to_string(), "--parallel", "1"])
            // By default it keeps up to 8 GB of earlier prompts.
            .args(["--cache-ram", "0", "--reasoning", "off"])
            .args(["--offline", "--no-ui", "--cors-origins", "localhost"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if !start.graphics {
            command.args(["--device", "none", "--no-mmproj-offload"]);
        }
        // The folder in which the application was started must not stay in use, and no library
        // may be loaded from it.
        command.current_dir(folder);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows::Win32::System::Threading::{
                BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW,
            };
            // The interface goes first when the model needs the whole processor.
            command.creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0);
        }
        let mut child = Ended(system::quietly(|| command.spawn())?);
        #[cfg(windows)]
        let job = system::Job::around(&child.0)?;
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut from = child.0.stderr.take().ok_or(ErrorKind::BrokenPipe)?;
        let reader = thread::Builder::new().name("model log".into()).spawn({
            let log = log.clone();
            move || {
                let mut buffer = [0; 4096];
                while let Ok(read @ 1..) = from.read(&mut buffer) {
                    let mut log = log.lock().unwrap_or_else(PoisonError::into_inner);
                    log.extend_from_slice(&buffer[..read]);
                    let extra = log.len().saturating_sub(LOG);
                    log.drain(..extra);
                }
            }
        })?;
        Ok(Box::new(Running {
            child,
            #[cfg(windows)]
            _job: job,
            log,
            reader: Some(reader),
        }))
    }
}

struct Running {
    child: Ended,
    #[cfg(windows)]
    _job: system::Job,
    log: Arc<Mutex<Vec<u8>>>,
    reader: Option<thread::JoinHandle<()>>,
}

impl Process for Running {
    fn ended(&mut self) -> Option<End> {
        let code = match self.child.0.try_wait() {
            Ok(None) => return None,
            Ok(Some(status)) => status.code().map(i32::cast_unsigned),
            Err(_) => None,
        };
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        let log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        Some(End {
            code,
            log: String::from_utf8_lossy(&log).into_owned(),
        })
    }
}

/// Ends the process when dropped, and waits for it, because it keeps the model files open.
struct Ended(Child);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
pub(super) mod tests;
