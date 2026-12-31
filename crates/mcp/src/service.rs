//! The open pipe and its connections. Whatever arrives here comes from a program that nobody
//! has checked, so everything is limited, and no connection waits for another one.

use crate::changes::Proposal;
use crate::clients::{Who, is_connector};
use crate::desk::{BROKEN, Caller, Desk, Grant};
use crate::reach::Reach;
use crate::{lock, reads};
use gf_contracts::ErrorInfo;
use gf_contracts::mcp::McpAccess;
use gf_mcp_server::installation::belong_together;
use gf_mcp_server::pipe::{Address, Closer, Connection, Listener, Peer, Writer};
use gf_mcp_server::tools::Call;
use gf_mcp_server::wire::{self, FromApp, ToApp, VERSION};
use gf_runtime::CancelToken;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader, ErrorKind};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const CONNECTIONS: usize = 64;
/// One program must not take the places of all others.
pub const CONNECTIONS_PER_PROGRAM: usize = 24;
/// Calls of one connection at the same time.
const CALLS: usize = 8;
/// Arguments of one call in bytes.
const LONGEST_ARGUMENTS: usize = 512 << 10;

const FOREIGN: &str = "This program belongs to another copy of GoodFiles than the one that is \
    running. Ask the user to connect this application with the command that GoodFiles shows under \
    Settings > MCP server.";

/// For connections and calls, never used twice.
fn number() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub struct Service {
    listener: Arc<Listener>,
    accepting: Option<JoinHandle<()>>,
    links: Links,
}

type Links = Arc<Mutex<HashMap<u64, Link>>>;

struct Link {
    closer: Closer,
    process: u32,
    program: Option<PathBuf>,
    ended: bool,
    since: Instant,
    greeted: bool,
    declined: bool,
    clients: HashSet<String>,
}

impl Service {
    pub fn start(desk: &Arc<Desk>, address: &Address) -> io::Result<Self> {
        let listener = Arc::new(Listener::new(address)?);
        let links = Links::default();
        let accepting = {
            let (desk, listener, links) = (desk.clone(), listener.clone(), links.clone());
            thread::Builder::new()
                .name("mcp-accept".into())
                .spawn(move || accept(&desk, &listener, &links))?
        };
        Ok(Self {
            listener,
            accepting: Some(accepting),
            links,
        })
    }

    pub fn close_all(&self) {
        for link in lock(&self.links).values() {
            link.closer.close();
        }
    }

    /// When this returns, the address is free. Not to be called while the state is locked.
    pub fn stop(mut self) {
        self.listener.stop();
        self.close_all();
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
        // One may have been accepted in between.
        self.close_all();
    }

    /// `client` is known. Names that the user has not let in would be without number.
    pub fn belongs_to(&self, connection: u64, client: &str) {
        if let Some(link) = lock(&self.links).get_mut(&connection) {
            link.clients.insert(client.into());
        }
    }

    pub fn close_client(&self, client: &str) {
        for link in lock(&self.links).values() {
            if link.clients.contains(client) {
                link.closer.close();
            }
        }
    }

    /// For an application that is known by its process, see [`Who::new`].
    pub fn has_process_of(&self, client: &str) -> bool {
        let is_of = |link: &Link| client.starts_with(&format!("#{}|", link.process));
        lock(&self.links)
            .values()
            .any(|link| !link.ended && is_of(link))
    }

    pub fn decline(&self, connections: impl Iterator<Item = u64>) {
        let mut links = lock(&self.links);
        for connection in connections {
            if let Some(link) = links.get_mut(&connection) {
                link.declined = true;
            }
        }
    }

    pub fn is_declined(&self, connection: u64) -> bool {
        lock(&self.links)
            .get(&connection)
            .is_some_and(|link| link.declined)
    }

    /// Ends connections that did not say what they want.
    pub fn close_silent(&self, greeting: Duration) {
        for link in lock(&self.links).values() {
            if !link.greeted && link.since.elapsed() >= greeting {
                link.closer.close();
            }
        }
    }

    pub fn has_silent(&self) -> bool {
        lock(&self.links).values().any(|link| !link.greeted)
    }
}

fn accept(desk: &Arc<Desk>, listener: &Listener, links: &Links) {
    let mut failures = 0;
    loop {
        match listener.accept() {
            Ok(Some(connection)) => {
                failures = 0;
                // A connection that finds no place is dropped, which ends it.
                let _ = open(desk, connection, links);
            }
            Ok(None) => return,
            Err(error) if failures == 20 => {
                desk.failed(ErrorInfo::from_io(&error));
                return;
            }
            Err(_) => {
                failures += 1;
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn open(desk: &Arc<Desk>, connection: Connection, links: &Links) -> io::Result<()> {
    let id = number();
    let Connection {
        reader,
        writer,
        closer,
        peer,
    } = connection;
    #[cfg(test)]
    let peer = desk.setup.peer(peer);
    {
        let mut links = lock(links);
        let program = peer.started_by.clone().or_else(|| peer.program.clone());
        let same = links.values().filter(|link| link.program == program);
        if links.len() >= CONNECTIONS || same.count() >= CONNECTIONS_PER_PROGRAM {
            closer.close();
            return Err(ErrorKind::QuotaExceeded.into());
        }
        let link = Link {
            closer,
            process: peer.process,
            program,
            ended: false,
            since: Instant::now(),
            greeted: false,
            declined: false,
            clients: HashSet::new(),
        };
        links.insert(id, link);
    }
    desk.connected();
    let line = Arc::new(Line {
        place: Taken {
            id,
            links: links.clone(),
        },
        desk: desk.clone(),
        peer,
        foreign: OnceLock::new(),
        writer: Mutex::new(Some(writer)),
        calls: Mutex::default(),
    });
    let listening = thread::Builder::new().name("mcp-link".into());
    listening.spawn(move || {
        // Errors mean the same as the end.
        let _ = line.listen(&mut BufReader::new(reader));
        for cancel in lock(&line.calls).values() {
            cancel.cancel();
        }
        line.place.end();
        // Calls that still have to end do not need it, and it would keep the address.
        *lock(&line.writer) = None;
        line.desk.disconnected();
    })?;
    Ok(())
}

/// The place of a connection. Free again when all calls have ended as well: an application
/// cannot have more of them at a time by connecting again.
struct Taken {
    id: u64,
    links: Links,
}

impl Taken {
    fn end(&self) {
        self.close();
        if let Some(link) = lock(&self.links).get_mut(&self.id) {
            link.ended = true;
        }
    }

    fn close(&self) {
        if let Some(link) = lock(&self.links).get(&self.id) {
            link.closer.close();
        }
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.close();
        lock(&self.links).remove(&self.id);
    }
}

/// One connection.
struct Line {
    /// Before the writer, without which nothing can be closed.
    place: Taken,
    desk: Arc<Desk>,
    peer: Peer,
    /// See [`Line::is_foreign`].
    foreign: OnceLock<bool>,
    writer: Mutex<Option<Writer>>,
    calls: Mutex<HashMap<u64, CancelToken>>,
}

impl Line {
    fn listen(self: &Arc<Self>, from: &mut impl io::BufRead) -> io::Result<()> {
        let Some(ToApp::Hello { version }) = wire::receive(from)? else {
            return Ok(());
        };
        self.send(&FromApp::Ready { version: VERSION })?;
        if version != VERSION {
            // Closing now could take the answer away. Who stays is closed as a silent one.
            return wire::receive::<Value>(from).map(drop);
        }
        if let Some(link) = lock(&self.place.links).get_mut(&self.place.id) {
            link.greeted = true;
        }
        while let Some(message) = wire::receive(from)? {
            match message {
                ToApp::Hello { .. } => return Ok(()),
                ToApp::Cancel { id } => {
                    if let Some(cancel) = lock(&self.calls).get(&id) {
                        cancel.cancel();
                    }
                }
                ToApp::Call {
                    id,
                    caller,
                    tool,
                    arguments,
                } => {
                    let cancel = CancelToken::new();
                    let full = {
                        let mut calls = lock(&self.calls);
                        if calls.contains_key(&id) {
                            return Ok(());
                        }
                        let full = calls.len() >= CALLS;
                        if !full {
                            calls.insert(id, cancel.clone());
                        }
                        full
                    };
                    if full {
                        let message = "Too many calls at the same time. Wait for the others first.";
                        self.send(&FromApp::Failed {
                            id,
                            message: message.into(),
                        })?;
                        continue;
                    }
                    let line = self.clone();
                    let call = thread::Builder::new().name("mcp-call".into());
                    call.spawn(move || line.serve(id, &caller, &tool, arguments, &cancel))?;
                }
            }
        }
        Ok(())
    }

    /// Whether this is a `goodfiles-mcp.exe` that does not belong to this application. It could
    /// say anything about who has started it.
    fn is_foreign(&self) -> bool {
        *self.foreign.get_or_init(|| {
            let program = self.peer.program.as_ref();
            program.is_some_and(|program| {
                is_connector(program) && !belong_together(&self.desk.setup.program, program)
            })
        })
    }

    fn send(&self, message: &FromApp) -> io::Result<()> {
        match &mut *lock(&self.writer) {
            Some(writer) => wire::send(writer, message),
            None => Err(ErrorKind::BrokenPipe.into()),
        }
    }

    fn serve(
        &self,
        id: u64,
        caller: &wire::Caller,
        tool: &str,
        arguments: Value,
        cancel: &CancelToken,
    ) {
        let waiting = |message: &str| {
            let message = message.to_owned();
            if self.send(&FromApp::Waiting { id, message }).is_err() {
                self.place.close();
            }
        };
        let turn = Caller {
            connection: self.place.id,
            call: number(),
            cancel,
            waiting: &waiting,
        };
        let answer = catch_unwind(AssertUnwindSafe(|| {
            if self.is_foreign() {
                return Err(FOREIGN.into());
            }
            let who = Who::new(caller, &self.peer)
                .ok_or("This application does not tell its name, so it gets no access.")?;
            answer(&self.desk, &who, &turn, tool, arguments)
        }))
        .unwrap_or_else(|_| {
            self.desk.forget(turn.call);
            Err("GoodFiles could not finish this call.".into())
        });
        lock(&self.calls).remove(&id);
        if cancel.is_cancelled() {
            return;
        }
        let message = match answer {
            Ok(result) => FromApp::Done { id, result },
            Err(message) => FromApp::Failed { id, message },
        };
        let sent = match self.send(&message) {
            Err(error) if error.kind() == ErrorKind::InvalidData => self.send(&FromApp::Failed {
                id,
                message: "The answer is too long. Ask for less at once.".into(),
            }),
            sent => sent,
        };
        if sent.is_err() {
            self.place.close();
        }
    }
}

pub fn answer(
    desk: &Desk,
    who: &Who,
    caller: &Caller,
    tool: &str,
    arguments: Value,
) -> Result<Value, String> {
    if arguments.to_string().len() > LONGEST_ARGUMENTS {
        return Err("The arguments are too long. Send several smaller requests.".into());
    }
    let call = Call::read(tool, arguments.clone())?;
    if let Call::Status(status) = &call {
        // Looking at a request is no reason to ask the user for access.
        let grant = desk.known(who, caller)?;
        return desk.follow(&grant, caller, &status.request_id);
    }
    let grant = desk.admit(who, caller)?;
    let ctx = desk.ctx().ok_or(BROKEN)?;
    let reach = Reach::new(&ctx, &grant.folders).map_err(|_| BROKEN)?;
    let answer = match &call {
        Call::Search(search) => reads::search(&desk.searches, &ctx, &reach, search, caller.cancel),
        Call::Preview(preview) => reads::preview(&ctx, &reach, preview, caller.cancel),
        Call::Rename(rename) => {
            organise(&grant)?;
            let proposal = || Proposal::rename(&ctx, &reach, rename);
            return desk.propose(who, &grant, caller, (tool, &arguments), proposal);
        }
        Call::Move(files) => {
            organise(&grant)?;
            let proposal = || Proposal::move_to(&reach, files);
            return desk.propose(who, &grant, caller, (tool, &arguments), proposal);
        }
        Call::Status(_) => return Err(BROKEN.into()),
    };
    // Reading may have taken long.
    if !desk.still_grants(&grant) {
        return Err("The access of this application has changed. Try again.".into());
    }
    answer
}

fn organise(grant: &Grant) -> Result<(), String> {
    if grant.access == McpAccess::ReadAndOrganise {
        return Ok(());
    }
    Err(
        "This application may only read. The user can let it rename and move files in GoodFiles \
         under Settings > MCP server."
            .into(),
    )
}
