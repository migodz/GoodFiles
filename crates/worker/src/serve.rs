//! The side of the separate process.

use crate::wire::{Frame, Kind, Request};
use crate::{Answer, Call, Profile};
use gf_contracts::{ErrorCode, ErrorInfo};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

type Handler = Box<dyn Fn(&Task, Value) -> Result<Frame, ErrorInfo>>;

/// The functions that this process offers.
#[derive(Default)]
pub struct Services(HashMap<&'static str, Handler>);

impl Services {
    /// Functions run on the main thread, one at a time, and may keep something for the next
    /// call, such as an open menu. A panic is reported as `internal` and ends only the call.
    /// The JSON text of a result may have up to 16 MB, its binary contents up to 1 GB; longer
    /// ones are reported as `tooLarge`.
    ///
    /// The process may end as soon as a function has returned and no other call follows.
    /// A function that starts threads or opens windows, or runs an extension that does, waits
    /// for them; its call then has no [`Call::LIMIT`].
    pub fn add<C: Call>(
        &mut self,
        handler: impl Fn(&Task, C::Params) -> Result<Answer<C::Result>, ErrorInfo> + 'static,
    ) {
        let handler: Handler = Box::new(move |task, params| {
            let params = serde_json::from_value(params)
                .map_err(|_| ErrorInfo::new(ErrorCode::InvalidRequest))?;
            let Answer { result, bytes } = handler(task, params)?;
            Frame::new(Kind::Done, &result, bytes).map_err(|error| {
                ErrorInfo::new(match error.kind() {
                    io::ErrorKind::FileTooLarge => ErrorCode::TooLarge,
                    _ => ErrorCode::Internal,
                })
            })
        });
        let previous = self.0.insert(C::NAME, handler);
        debug_assert!(previous.is_none(), "{} is registered twice", C::NAME);
    }

    fn run(&self, task: &Task, request: Request) -> Result<Frame, ErrorInfo> {
        let handler = self
            .0
            .get(request.name.as_str())
            .ok_or_else(|| ErrorInfo::new(ErrorCode::UnknownCommand))?;
        catch_unwind(AssertUnwindSafe(|| handler(task, request.params)))
            .unwrap_or_else(|_| Err(ErrorCode::Internal.into()))
    }
}

/// The call that is being handled.
pub struct Task {
    pipe: RefCell<File>,
    told: Cell<Instant>,
}

impl Task {
    /// Tells the application that a long call makes progress, so that it does not count as
    /// hung. Use between units of work, such as the pages of a document; it is cheap.
    pub fn alive(&self) {
        if self.told.get().elapsed() >= Duration::from_secs(1) {
            self.told.set(Instant::now());
            // Fails only when the application is gone; then this process ends as well.
            let _ = Frame::empty(Kind::Alive).write(&mut *self.pipe.borrow_mut());
        }
    }
}

/// Handles calls until the application closes the pipe. The whole `main` of the separate
/// process; `register` runs after the process gave up the rights it does not need.
pub fn run(register: impl FnOnce(Profile, &mut Services)) -> ExitCode {
    let name = std::env::args().nth(1);
    let profile = Profile::ALL
        .into_iter()
        .find(|profile| Some(profile.name()) == name.as_deref());
    let Some(profile) = profile else {
        return ExitCode::from(2);
    };
    leave(serve(profile, register).is_ok())
}

fn serve(profile: Profile, register: impl FnOnce(Profile, &mut Services)) -> io::Result<()> {
    let (input, output) = take_pipes()?;
    #[cfg(windows)]
    crate::system::enter(profile)?;
    let mut services = Services::default();
    register(profile, &mut services);
    let task = Task {
        pipe: RefCell::new(output),
        told: Cell::new(Instant::now()),
    };
    let inbox = Inbox::open(input, profile)?;
    Frame::empty(Kind::Ready).write(&mut *task.pipe.borrow_mut())?;
    while let Some(request) = inbox.next() {
        task.told.set(Instant::now());
        let reply = match services.run(&task, request) {
            Ok(reply) => reply,
            Err(error) => Frame::new(Kind::Failed, &error, vec![])?,
        };
        inbox.unlimited.store(false, Ordering::Release);
        reply.write(&mut *task.pipe.borrow_mut())?;
    }
    Ok(())
}

/// Requests, read by a thread of its own so that the end of the application is noticed during
/// a call.
struct Inbox {
    requests: Receiver<Request>,
    /// A call without a time limit is running.
    unlimited: Arc<AtomicBool>,
    #[cfg(windows)]
    messages: Option<Arc<crate::system::Signal>>,
}

impl Inbox {
    fn open(mut input: File, profile: Profile) -> io::Result<Self> {
        let (send, requests) = std::sync::mpsc::channel();
        let unlimited = Arc::new(AtomicBool::new(false));
        #[cfg(windows)]
        let messages = match profile {
            Profile::Files => None,
            Profile::Extensions => Some(Arc::new(crate::system::Signal::new()?)),
        };
        #[cfg(not(windows))]
        let _ = profile;
        let inbox = Self {
            requests,
            unlimited: unlimited.clone(),
            #[cfg(windows)]
            messages: messages.clone(),
        };
        let wake = move || {
            #[cfg(windows)]
            if let Some(messages) = &messages {
                messages.set();
            }
        };
        std::thread::Builder::new()
            .name("requests".into())
            .spawn(move || {
                while let Ok(frame) = Frame::read(&mut input) {
                    let Ok(request) = serde_json::from_slice::<Request>(&frame.text) else {
                        break;
                    };
                    unlimited.store(!request.limited, Ordering::Release);
                    if send.send(request).is_err() {
                        break;
                    }
                    wake();
                }
                // The application is gone or no longer needs this process.
                drop(send);
                wake();
                if !unlimited.load(Ordering::Acquire) {
                    // Time to end in an orderly way, unless the call hangs.
                    std::thread::sleep(Duration::from_secs(1));
                    leave(true);
                }
            })?;
        Ok(inbox)
    }

    fn next(&self) -> Option<Request> {
        #[cfg(windows)]
        if let Some(messages) = &self.messages {
            return messages.receive(&self.requests);
        }
        self.requests.recv().ok()
    }
}

/// Ends the process without running code of libraries, which may be the reason why it hangs.
fn leave(orderly: bool) -> ! {
    let code = u8::from(!orderly).into();
    #[cfg(windows)]
    crate::system::terminate(code);
    #[cfg(not(windows))]
    std::process::exit(code)
}

/// The pipes to the application. They stop being the standard input and output, so that
/// nothing that a library prints gets between the answers.
#[cfg(windows)]
fn take_pipes() -> io::Result<(File, File)> {
    crate::system::take_pipes()
}

/// Other systems only run the tests, in which nothing prints.
#[cfg(not(windows))]
fn take_pipes() -> io::Result<(File, File)> {
    use std::os::fd::AsFd;
    let input = io::stdin().as_fd().try_clone_to_owned()?;
    let output = io::stdout().as_fd().try_clone_to_owned()?;
    Ok((input.into(), output.into()))
}
