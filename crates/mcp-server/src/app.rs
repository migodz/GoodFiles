//! The connection to the running application, which starts it when necessary.

use crate::installation::is_app_of;
use crate::launch;
use crate::pipe::{Address, Closer, Connection, Peer, Reader, Writer, connect};
use crate::wire::{self, Caller, FromApp, ToApp, VERSION};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{self, BufReader, ErrorKind};
use std::path::PathBuf;
use std::sync::mpsc::{Sender, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

pub struct Call {
    /// Unique in this process.
    pub id: u64,
    pub caller: Caller,
    pub tool: String,
    pub arguments: Value,
}

/// What happens to a call. Only `Waiting` is followed by more.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Waiting(String),
    Done(Value),
    Failed(String),
}

pub trait Link: Send + Sync {
    /// Announces a call. Returns at once.
    fn open(&self, id: u64, steps: Sender<Step>);

    /// Sends an announced call, unless it was cancelled since. Takes as long as the application
    /// needs to start.
    fn call(&self, call: Call);

    /// No step follows for this call.
    fn cancel(&self, id: u64);
}

/// How long the application has to start and to listen.
const STARTING: Duration = Duration::from_secs(10);
const GREETING: Duration = Duration::from_secs(5);

type Start = Box<dyn Fn() -> Result<(), String> + Send + Sync>;

pub struct App {
    address: Address,
    /// This program, whose application alone may answer; `None` accepts every program of the
    /// user.
    own: Option<PathBuf>,
    /// Makes sure that somebody will listen, or tells why not.
    start: Start,
    patience: Duration,
    current: Mutex<Current>,
    calls: Calls,
}

type Calls = Arc<Mutex<HashMap<u64, Open>>>;

struct Open {
    steps: Sender<Step>,
    /// Once it was sent.
    session: Option<Arc<Session>>,
}

#[derive(Default)]
struct Current {
    session: Option<Arc<Session>>,
    failed: Option<(Instant, String)>,
}

struct Session {
    /// `None` after the end.
    writer: Mutex<Option<Writer>>,
    closer: Closer,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    /// The application that belongs to this program.
    pub fn installed() -> io::Result<Self> {
        let mut app = Self::new(Address::of_app()?, Box::new(launch::start));
        // Tests put another program in its place.
        if !cfg!(debug_assertions) {
            app.own = Some(std::env::current_exe()?);
        }
        Ok(app)
    }

    fn new(address: Address, start: Start) -> Self {
        Self {
            address,
            own: None,
            start,
            patience: STARTING,
            current: Mutex::default(),
            calls: Calls::default(),
        }
    }

    fn send(&self, call: Call) -> Result<(), String> {
        let id = call.id;
        let message = ToApp::Call {
            id,
            caller: call.caller,
            tool: call.tool,
            arguments: call.arguments,
        };
        // The application may have ended since the last call.
        for _ in 0..2 {
            let session = self.session()?;
            let mut writer = lock(&session.writer);
            let Some(to) = writer.as_mut() else { continue };
            match lock(&self.calls).get_mut(&id) {
                // While `writer` is locked, so a later cancellation follows the call.
                Some(open) => open.session = Some(session.clone()),
                None => return Ok(()),
            }
            match wire::send(to, &message) {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == ErrorKind::InvalidData => {
                    return Err("The arguments are too long. Split the request.".into());
                }
                Err(_) => {
                    session.closer.close();
                    *writer = None;
                }
            }
        }
        Err(LOST.into())
    }

    fn session(&self) -> Result<Arc<Session>, String> {
        let asked = Instant::now();
        let mut current = lock(&self.current);
        if let Some(session) = &current.session
            && lock(&session.writer).is_some()
        {
            return Ok(session.clone());
        }
        // Calls that waited for the same attempt share its outcome.
        if let Some((when, message)) = &current.failed
            && *when > asked
        {
            return Err(message.clone());
        }
        let result = self.reach().and_then(|connection| self.greet(connection));
        match &result {
            Ok(session) => current.session = Some(session.clone()),
            Err(message) => current.failed = Some((Instant::now(), message.clone())),
        }
        result
    }

    fn reach(&self) -> Result<Connection, String> {
        let mut deadline = None;
        loop {
            match connect(&self.address) {
                Ok(connection) => {
                    return self.recognise(&connection.peer).map(|()| connection);
                }
                Err(error) if error.kind() == ErrorKind::NotFound => match deadline {
                    None => {
                        (self.start)()?;
                        deadline = Some(Instant::now() + self.patience);
                    }
                    Some(deadline) if Instant::now() >= deadline => {
                        return Err(
                            "GoodFiles did not start its MCP server in time. Ask the user \
                                    to open GoodFiles and look at Settings > MCP server, then \
                                    try again."
                                .into(),
                        );
                    }
                    Some(_) => thread::sleep(Duration::from_millis(50)),
                },
                Err(error) => return Err(format!("Could not connect to GoodFiles: {error}")),
            }
        }
    }

    /// Only for a program that is known to be GoodFiles.
    fn recognise(&self, peer: &Peer) -> Result<(), String> {
        let Some(own) = &self.own else {
            return Ok(());
        };
        let Some(actual) = &peer.program else {
            return Err(
                "The program that answers for GoodFiles could not be identified. If the user runs \
                 GoodFiles as administrator, ask them to restart it normally, then try again."
                    .into(),
            );
        };
        if is_app_of(own, actual) {
            return Ok(());
        }
        Err(
            "Another copy of GoodFiles is running. Ask the user to close it, or to connect this \
             application with the command that GoodFiles shows under Settings > MCP server."
                .into(),
        )
    }

    fn greet(&self, mut connection: Connection) -> Result<Arc<Session>, String> {
        let failed = |_| LOST.to_string();
        wire::send(&mut connection.writer, &ToApp::Hello { version: VERSION })
            .map_err(|_| LOST.to_string())?;
        let session = Arc::new(Session {
            writer: Mutex::new(Some(connection.writer)),
            closer: connection.closer,
        });
        let (ready, version) = sync_channel(1);
        let (reader, reading, calls) = (connection.reader, session.clone(), self.calls.clone());
        thread::Builder::new()
            .spawn(move || {
                listen(reader, &reading, &calls, &ready);
                end(&reading, &calls);
            })
            .map_err(|_| LOST.to_string())?;
        match version.recv_timeout(GREETING).map_err(failed) {
            Ok(VERSION) => Ok(session),
            Ok(_) => {
                session.closer.close();
                Err(
                    "GoodFiles was updated. Ask the user to restart GoodFiles and this \
                     application."
                        .into(),
                )
            }
            Err(message) => {
                session.closer.close();
                Err(message)
            }
        }
    }
}

const LOST: &str = "The connection to GoodFiles ended before it answered. If this was a request \
    for changes, check with `search_files` what has changed before you try again.";

fn listen(reader: Reader, session: &Arc<Session>, calls: &Calls, ready: &SyncSender<u32>) {
    let mut from = BufReader::new(reader);
    while let Ok(Some(message)) = wire::receive(&mut from) {
        let (id, step) = match message {
            FromApp::Ready { version } => {
                let _ = ready.try_send(version);
                continue;
            }
            FromApp::Waiting { id, message } => (id, Step::Waiting(message)),
            FromApp::Done { id, result } => (id, Step::Done(result)),
            FromApp::Failed { id, message } => (id, Step::Failed(message)),
        };
        let mut calls = lock(calls);
        let Some(open) = calls.get(&id).filter(|open| open.belongs_to(session)) else {
            continue;
        };
        let last = !matches!(step, Step::Waiting(_));
        let _ = open.steps.send(step);
        if last {
            calls.remove(&id);
        }
    }
}

fn end(session: &Arc<Session>, calls: &Calls) {
    // First, so that nobody can send any more when the open calls are answered.
    session.closer.close();
    *lock(&session.writer) = None;
    lock(calls).retain(|_, open| {
        let lost = open.belongs_to(session);
        if lost {
            let _ = open.steps.send(Step::Failed(LOST.into()));
        }
        !lost
    });
}

impl Open {
    fn belongs_to(&self, session: &Arc<Session>) -> bool {
        self.session
            .as_ref()
            .is_some_and(|own| Arc::ptr_eq(own, session))
    }
}

impl Link for App {
    fn open(&self, id: u64, steps: Sender<Step>) {
        let session = None;
        lock(&self.calls).insert(id, Open { steps, session });
    }

    fn call(&self, call: Call) {
        let id = call.id;
        if let Err(message) = self.send(call)
            && let Some(open) = lock(&self.calls).remove(&id)
        {
            let _ = open.steps.send(Step::Failed(message));
        }
    }

    fn cancel(&self, id: u64) {
        let open = lock(&self.calls).remove(&id);
        if let Some(session) = open.and_then(|open| open.session)
            && let Some(to) = lock(&session.writer).as_mut()
        {
            let _ = wire::send(to, &ToApp::Cancel { id });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installation::tests::Files;
    use crate::pipe::Listener;
    use serde_json::json;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc::{Receiver, channel};

    fn address() -> Address {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        Address::of(Some(format!("app-{}-{next}", std::process::id()).as_ref())).unwrap()
    }

    fn off() -> Start {
        Box::new(|| Err("off".into()))
    }

    fn call(id: u64) -> Call {
        Call {
            id,
            caller: Caller::default(),
            tool: "search_files".into(),
            arguments: json!({ "query": "a" }),
        }
    }

    fn begin(app: &Arc<App>, id: u64) -> Receiver<Step> {
        let (steps, arriving) = channel();
        app.open(id, steps);
        let app = app.clone();
        thread::spawn(move || app.call(call(id)));
        arriving
    }

    fn next(steps: &Receiver<Step>) -> Step {
        steps.recv_timeout(Duration::from_secs(20)).unwrap()
    }

    /// The application's side of one connection.
    struct Host {
        from: BufReader<Reader>,
        to: Writer,
    }

    impl Host {
        fn accept(listener: &Listener, version: u32) -> Self {
            let connection = listener.accept().unwrap().unwrap();
            let mut host = Self {
                from: BufReader::new(connection.reader),
                to: connection.writer,
            };
            assert_eq!(host.receive(), Some(ToApp::Hello { version: VERSION }));
            host.send(&FromApp::Ready { version });
            host
        }

        fn receive(&mut self) -> Option<ToApp> {
            wire::receive(&mut self.from).unwrap()
        }

        fn send(&mut self, message: &FromApp) {
            wire::send(&mut self.to, message).unwrap();
        }

        fn call(&mut self) -> u64 {
            match self.receive() {
                Some(ToApp::Call { id, tool, .. }) if tool == "search_files" => id,
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn calls_are_answered_in_any_order_over_one_connection() {
        let address = address();
        let listener = Listener::new(&address).unwrap();
        let app = Arc::new(App::new(address, off()));
        let first = begin(&app, 1);
        let mut host = Host::accept(&listener, VERSION);
        assert_eq!(host.call(), 1);
        let second = begin(&app, 2);
        assert_eq!(host.call(), 2);

        let result = json!({ "items": [] });
        host.send(&FromApp::Waiting {
            id: 1,
            message: "Waiting".into(),
        });
        host.send(&FromApp::Done {
            id: 2,
            result: result.clone(),
        });
        // Unknown ones are ignored.
        host.send(&FromApp::Done {
            id: 3,
            result: result.clone(),
        });
        host.send(&FromApp::Failed {
            id: 1,
            message: "No".into(),
        });
        assert_eq!(next(&second), Step::Done(result));
        assert_eq!(next(&first), Step::Waiting("Waiting".into()));
        assert_eq!(next(&first), Step::Failed("No".into()));
        assert!(first.recv().is_err() && second.recv().is_err());
    }

    #[test]
    fn the_application_is_started_once_for_all_calls() {
        let address = address();
        let starts = Arc::new(AtomicU32::new(0));
        let (started, starting) = channel();
        let app = Arc::new(App::new(address.clone(), {
            let starts = starts.clone();
            Box::new(move || {
                starts.fetch_add(1, Ordering::SeqCst);
                started.send(()).map_err(|error| error.to_string())
            })
        }));
        let calls: Vec<_> = (1..=3).map(|id| begin(&app, id)).collect();
        starting.recv().unwrap();
        thread::sleep(Duration::from_millis(120));
        let listener = Listener::new(&address).unwrap();
        let mut host = Host::accept(&listener, VERSION);
        for _ in 0..3 {
            let id = host.call();
            let result = json!({});
            host.send(&FromApp::Done { id, result });
        }
        for call in calls {
            assert_eq!(next(&call), Step::Done(json!({})));
        }
        assert_eq!(starts.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_failed_start_is_explained_and_tried_again_later() {
        let app = Arc::new(App::new(address(), off()));
        for id in 1..=2 {
            assert_eq!(next(&begin(&app, id)), Step::Failed("off".into()));
        }
        let mut app = App::new(address(), Box::new(|| Ok(())));
        app.patience = Duration::from_millis(100);
        let Step::Failed(message) = next(&begin(&Arc::new(app), 1)) else {
            panic!("it answered");
        };
        assert!(message.contains("did not start"), "{message}");
    }

    #[test]
    fn the_connection_comes_back_after_a_restart() {
        let address = address();
        let app = Arc::new(App::new(address.clone(), off()));
        let listener = Listener::new(&address).unwrap();
        let open = begin(&app, 1);
        let mut host = Host::accept(&listener, VERSION);
        host.call();
        drop((host, listener));
        assert_eq!(next(&open), Step::Failed(LOST.into()));

        let listener = Listener::new(&address).unwrap();
        let again = begin(&app, 2);
        let mut host = Host::accept(&listener, VERSION);
        assert_eq!(host.call(), 2);
        host.send(&FromApp::Done {
            id: 2,
            result: json!({}),
        });
        assert_eq!(next(&again), Step::Done(json!({})));
    }

    #[test]
    fn a_cancelled_call_is_withdrawn_or_never_sent() {
        let address = address();
        let listener = Listener::new(&address).unwrap();
        let app = Arc::new(App::new(address, off()));
        let sent = begin(&app, 1);
        let mut host = Host::accept(&listener, VERSION);
        host.call();
        app.cancel(1);
        assert_eq!(host.receive(), Some(ToApp::Cancel { id: 1 }));
        host.send(&FromApp::Done {
            id: 1,
            result: json!({}),
        });
        assert!(sent.recv().is_err());

        let (steps, early) = channel();
        app.open(2, steps);
        app.cancel(2);
        app.call(call(2));
        assert!(early.recv().is_err());
        let later = begin(&app, 3);
        assert_eq!(host.call(), 3);
        drop(host);
        assert_eq!(next(&later), Step::Failed(LOST.into()));
    }

    #[test]
    fn another_version_is_refused() {
        let address = address();
        let listener = Listener::new(&address).unwrap();
        let app = Arc::new(App::new(address, off()));
        let steps = begin(&app, 1);
        let mut host = Host::accept(&listener, VERSION + 1);
        let Step::Failed(message) = next(&steps) else {
            panic!("it answered");
        };
        assert!(message.contains("restart"), "{message}");
        assert_eq!(host.receive(), None);
    }

    #[test]
    fn a_connection_that_breaks_the_rules_is_ended() {
        let address = address();
        let listener = Listener::new(&address).unwrap();
        let app = Arc::new(App::new(address, off()));
        let steps = begin(&app, 1);
        let mut host = Host::accept(&listener, VERSION);
        host.call();
        wire::send(&mut host.to, &json!({ "kind": "unknown" })).unwrap();
        assert_eq!(next(&steps), Step::Failed(LOST.into()));
        assert_eq!(host.receive(), None);
    }

    #[test]
    fn only_the_application_of_this_program_may_answer() {
        let files = Files::new("answer", &["a/goodfiles-mcp.exe", "b/x"]);
        for folder in ["a", "b"] {
            std::fs::write(files.app(folder), "").unwrap();
        }
        let mut app = App::new(address(), off());
        let peer = |program: Option<PathBuf>| Peer {
            program,
            ..Peer::default()
        };
        assert!(app.recognise(&peer(Some(files.app("b")))).is_ok());
        let own = files.path("a/goodfiles-mcp.exe");
        app.own = Some(own.clone());
        assert!(app.recognise(&peer(Some(files.app("a")))).is_ok());
        for other in [own, files.app("b"), files.app("missing")] {
            let error = app.recognise(&peer(Some(other))).unwrap_err();
            assert!(error.contains("Another copy"), "{error}");
        }
        let error = app.recognise(&peer(None)).unwrap_err();
        assert!(error.contains("could not be identified"), "{error}");
    }
}
