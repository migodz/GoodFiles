//! The open pipe and its connections. Whatever arrives here comes from a program that nobody
//! has checked, so everything is limited, and no connection waits for another one.

use crate::changes::Proposal;
use crate::clients::Who;
use crate::desk::{BROKEN, Caller, Desk, Grant};
use crate::reach::Reach;
use crate::{lock, reads};
use gf_contracts::ErrorInfo;
use gf_contracts::mcp::McpAccess;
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
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const CONNECTIONS: usize = 64;
/// One program must not take the places of all others.
const CONNECTIONS_PER_PROGRAM: usize = 24;
/// Calls of one connection at the same time.
const CALLS: usize = 8;
/// Arguments of one call in bytes.
const LONGEST_ARGUMENTS: usize = 512 << 10;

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
    program: Option<PathBuf>,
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

    pub fn belongs_to(&self, connection: u64, client: &str) {
        if let Some(link) = lock(&self.links).get_mut(&connection) {
            // Each call can give another name.
            if link.clients.len() < 32 {
                link.clients.insert(client.into());
            }
        }
    }

    pub fn close_client(&self, client: &str) {
        for link in lock(&self.links).values() {
            if link.clients.contains(client) {
                link.closer.close();
            }
        }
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
            .is_none_or(|link| link.declined)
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
    {
        let mut links = lock(links);
        let program = peer.started_by.clone().or_else(|| peer.program.clone());
        let same = links.values().filter(|link| link.program == program);
        if links.len() >= CONNECTIONS || same.count() >= CONNECTIONS_PER_PROGRAM {
            return Err(ErrorKind::QuotaExceeded.into());
        }
        let link = Link {
            closer,
            program,
            since: Instant::now(),
            greeted: false,
            declined: false,
            clients: HashSet::new(),
        };
        links.insert(id, link);
    }
    desk.connected();
    let line = Line {
        id,
        desk: desk.clone(),
        links: links.clone(),
        peer,
        writer: Mutex::new(writer),
        calls: Mutex::default(),
    };
    let ended = Ended {
        id,
        links: links.clone(),
    };
    let listening = thread::Builder::new().name("mcp-link".into());
    listening.spawn(move || {
        let _ended = ended;
        let line = Arc::new(line);
        // Errors mean the same as the end.
        let _ = line.listen(&mut BufReader::new(reader));
        for cancel in lock(&line.calls).values() {
            cancel.cancel();
        }
        line.close();
    })?;
    Ok(())
}

/// Gives the place of a connection back, also when its thread fails or cannot start.
struct Ended {
    id: u64,
    links: Links,
}

impl Drop for Ended {
    fn drop(&mut self) {
        lock(&self.links).remove(&self.id);
    }
}

/// One connection.
struct Line {
    id: u64,
    desk: Arc<Desk>,
    links: Links,
    peer: Peer,
    writer: Mutex<Writer>,
    calls: Mutex<HashMap<u64, CancelToken>>,
}

impl Line {
    fn listen(self: &Arc<Self>, from: &mut impl io::BufRead) -> io::Result<()> {
        let Some(ToApp::Hello { version }) = wire::receive(from)? else {
            return Ok(());
        };
        self.send(&FromApp::Ready { version: VERSION })?;
        if version != VERSION {
            return Ok(());
        }
        if let Some(link) = lock(&self.links).get_mut(&self.id) {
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

    fn send(&self, message: &FromApp) -> io::Result<()> {
        wire::send(&mut *lock(&self.writer), message)
    }

    fn close(&self) {
        if let Some(link) = lock(&self.links).get(&self.id) {
            link.closer.close();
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
                self.close();
            }
        };
        let turn = Caller {
            connection: self.id,
            call: number(),
            cancel,
            waiting: &waiting,
        };
        let answer = catch_unwind(AssertUnwindSafe(|| {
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
            self.close();
        }
    }
}

fn answer(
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
        let grant = desk.grant(&who.id)?;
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
            return desk.propose(&grant, caller, (tool, &arguments), proposal);
        }
        Call::Move(files) => {
            organise(&grant)?;
            let proposal = || Proposal::move_to(&reach, files);
            return desk.propose(&grant, caller, (tool, &arguments), proposal);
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
