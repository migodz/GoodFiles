//! Whole calls, from the pipe to stand-ins for the other modules. Files are only touched in a
//! temporary folder of the test.

use super::*;
use crate::clients::Who;
use gf_contracts::mcp::{
    McpAccess, McpAnswer, McpApproval, McpClientParams, McpClosing, McpDecision, McpStatus,
    UpdateMcpClient,
};
use gf_contracts::media::{
    CancelExtraction, ExtractText, ExtractedText, GetProperties, Paragraph, Properties,
};
use gf_contracts::ops::{
    CheckNames, Operation, OperationKind, OperationState, OperationStep, OperationSummary, Origin,
    PathChange, RenameProblems, Resolution, Start, StartOperation, TaskParams,
};
use gf_contracts::path::{path_from_text, path_text};
use gf_contracts::search::{CancelSearch, GetIndexStatus, MatchMethod, Search, SearchHit};
use gf_contracts::settings::{GetSettings, ResetSettings, SetSettings, SettingsKeys, SettingsMap};
use gf_contracts::{Command, ErrorCode, FileKind, ItemRef, TaskId};
use gf_mcp_server::pipe::{Closer, Peer, Writer, connect};
use gf_mcp_server::wire::{self, Caller, FromApp, ToApp, VERSION};
use gf_runtime::{CancelToken, EventData, Result, Runtime, Sink, WindowId, WindowTask};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::BufReader;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Instant;

const PATIENCE: Duration = Duration::from_secs(20);

fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let begun = Instant::now();
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(begun.elapsed() < PATIENCE, "{what} did not happen");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Settings, search, media and ops.
#[derive(Default)]
struct Others {
    settings: Mutex<BTreeMap<String, Value>>,
    excluded: Mutex<Vec<String>>,
    /// What the search finds, wherever it is asked to look.
    hits: Mutex<Vec<String>>,
    asked: Mutex<Vec<String>>,
    started: Mutex<Vec<StartOperation>>,
    tasks: AtomicU32,
    /// Operations begin and do not end.
    hold: AtomicBool,
    /// Text is read until somebody cancels.
    hang: AtomicBool,
    /// Texts that `hang` holds up right now.
    held: AtomicU32,
    /// So many requests to cancel come before the text is read, and have no effect.
    deaf: AtomicU32,
    /// Properties are read until this ends.
    slow: AtomicBool,
    /// The search module does not answer.
    broken: AtomicBool,
    /// It takes long to say what is excluded.
    gate: AtomicBool,
    /// Calls that wait for that.
    at_gate: AtomicU32,
}

struct Module_(Arc<Others>);

impl Module for Module_ {
    fn name(&self) -> &'static str {
        "others"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        let own = || self.0.clone();
        let o = own();
        builder.command::<GetSettings>(move |_, _| {
            let values = lock(&o.settings).clone();
            Ok(SettingsMap { values })
        });
        let o = own();
        builder.command::<SetSettings>(move |ctx, map| {
            lock(&o.settings).extend(map.values.clone());
            ctx.emit(SettingsChanged {
                values: map.values,
                reset: vec![],
            });
            Ok(Empty {})
        });
        let o = own();
        builder.command::<ResetSettings>(move |ctx, _| {
            let old = std::mem::take(&mut *lock(&o.settings));
            ctx.emit(SettingsChanged {
                values: BTreeMap::new(),
                reset: old.into_keys().collect(),
            });
            Ok(Empty {})
        });
        let o = own();
        builder.command::<GetIndexStatus>(move |_, _| {
            if o.broken.load(Ordering::SeqCst) {
                return Err(ErrorCode::Unavailable.into());
            }
            o.at_gate.fetch_add(1, Ordering::SeqCst);
            while o.gate.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(5));
            }
            o.at_gate.fetch_sub(1, Ordering::SeqCst);
            Ok(index(&lock(&o.excluded)))
        });
        let o = own();
        builder.command::<Search>(move |_, search| {
            lock(&o.asked).extend(search.filters.within);
            let hits = lock(&o.hits).clone();
            let hits: Vec<SearchHit> = hits.iter().map(|path| hit(path)).collect();
            Ok(SearchResults {
                ignored: vec![],
                id: search.id,
                total: hits.len() as u32,
                hits,
                elapsed_ms: 1.0,
                more: false,
                incomplete: false,
                reading: None,
                skipped: 0,
                error: None,
            })
        });
        builder.command::<CancelSearch>(|_, _| Ok(Empty {}));
        let o = own();
        builder.command::<ExtractText>(move |ctx, wish| {
            o.held.fetch_add(1, Ordering::SeqCst);
            while o.hang.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(5));
            }
            o.held.fetch_sub(1, Ordering::SeqCst);
            let text = fs::read_to_string(ctx.path_of(&wish.item)?).unwrap();
            let paragraph = |text: &str| Paragraph {
                text: text.into(),
                page: None,
            };
            Ok(ExtractedText {
                paragraphs: text.lines().map(paragraph).collect(),
                truncated: false,
            })
        });
        let o = own();
        builder.command::<CancelExtraction>(move |_, _| {
            let more = |deaf: u32| deaf.checked_sub(1);
            if o.deaf
                .try_update(Ordering::SeqCst, Ordering::SeqCst, more)
                .is_err()
            {
                o.hang.store(false, Ordering::SeqCst);
            }
            Ok(Empty {})
        });
        let o = own();
        builder.command::<GetProperties>(move |_, _| {
            while o.slow.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(5));
            }
            Ok(Properties { items: vec![] })
        });
        let o = own();
        builder.command::<CheckNames>(move |_, check| {
            while o.slow.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(5));
            }
            let problem = |name: &str| (name == "bad").then(|| ErrorCode::InvalidName.into());
            let changes = check.changes.iter();
            Ok(RenameProblems {
                problems: changes.map(|change| problem(&change.new_name)).collect(),
            })
        });
        let o = own();
        builder.command::<Start>(move |ctx, start| Ok(o.operate(ctx, start)));
    }
}

impl Others {
    fn operate(&self, ctx: &Context, start: StartOperation) -> TaskParams {
        lock(&self.started).push(start.clone());
        let task = TaskId(self.tasks.fetch_add(1, Ordering::SeqCst) + 1);
        let path = |item: &ItemRef| ctx.path_of(item).unwrap();
        let mut moves = vec![];
        match &start.operation {
            Operation::Rename { changes } => {
                for change in changes {
                    let from = path(&change.item);
                    let to = from.with_file_name(&change.new_name);
                    moves.push((from, to));
                }
            }
            Operation::Arrange {
                folders,
                moves: to_move,
                ..
            } => {
                for folder in folders {
                    fs::create_dir(folder).unwrap();
                }
                for item in to_move {
                    moves.push((path(&item.item), path_from_text(&item.path)));
                }
            }
            other => panic!("not for applications: {other:?}"),
        }
        let status = |state| OperationStatus {
            task,
            operation: OperationSummary {
                kind: OperationKind::Rename,
                origin: start.origin.clone(),
                source: None,
                target: None,
                sample: None,
            },
            step: OperationStep::Do,
            state,
            done_items: 0,
            total_items: moves.len() as u32,
            done_bytes: 0.0,
            total_bytes: 0.0,
            bytes_per_second: 0.0,
            remaining_ms: None,
            current: None,
            conflicts: vec![],
            failed_items: 0,
            failures: vec![],
            can_undo: true,
        };
        ctx.emit(status(OperationState::Running));
        if self.hold.load(Ordering::SeqCst) {
            return TaskParams { task };
        }
        let mut moved = vec![];
        for (from, to) in &moves {
            fs::rename(from, to).unwrap();
            moved.push(PathChange {
                from: path_text(from),
                to: path_text(to),
            });
        }
        ctx.emit(ItemsChanged {
            task,
            started_ms: 0,
            destination: None,
            created: vec![],
            moved,
            restored: vec![],
            removed: vec![],
        });
        ctx.emit(status(OperationState::Done));
        TaskParams { task }
    }
}

fn index(excluded: &[String]) -> IndexStatus {
    IndexStatus {
        locations: vec![],
        excluded: excluded.to_vec(),
        pending_contents: 0,
        paused: false,
        disk_bytes: 0.0,
    }
}

fn hit(path: &str) -> SearchHit {
    SearchHit {
        path: path.into(),
        name: path_text(path_from_text(path).file_name().unwrap()),
        kind: FileKind::Text,
        size: Some(3.0),
        modified_ms: Some(0),
        method: MatchMethod::Prefix,
        highlights: vec![],
        excerpt: None,
    }
}

/// Events, as windows get them.
#[derive(Default)]
struct Events(Mutex<Vec<(&'static str, Value)>>);

impl Sink for Events {
    fn event(&self, to: Option<WindowId>, name: &'static str, data: EventData) {
        if name.starts_with("mcp.") {
            assert_eq!(to, None, "every window is told");
        }
        lock(&self.0).push((name, data));
    }
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

struct World {
    root: PathBuf,
    address: Address,
    others: Arc<Others>,
    events: Arc<Events>,
    desk: Arc<Desk>,
    runtime: Runtime,
}

fn quick() -> Limits {
    Limits {
        remind: Duration::from_millis(200),
        hand_over: PATIENCE,
        ..Limits::default()
    }
}

impl World {
    fn new(name: &str, limits: Limits) -> Self {
        let root = std::env::temp_dir().join(format!("gf-mcp-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("open/sub")).unwrap();
        fs::create_dir_all(root.join("secret")).unwrap();
        let root = gf_access::real(&root).unwrap();
        for file in [
            "open/a.txt",
            "open/b.txt",
            "open/sub/c.txt",
            "secret/key.txt",
        ] {
            fs::write(root.join(file), file).unwrap();
        }
        let address = Address::of(Some(root.join("data").as_os_str())).unwrap();
        let world = Self::again(root, address, limits);
        world.enable(true);
        world
    }

    fn again(root: PathBuf, address: Address, limits: Limits) -> Self {
        let others = Arc::new(Others::default());
        let events = Arc::new(Events::default());
        let mcp = Mcp::new(Setup {
            address: Some(address.clone()),
            data: root.join("data"),
            connector: root.join("goodfiles-mcp.exe"),
            program: root.join("goodfiles.exe"),
            limits,
            peer: Mutex::default(),
        });
        let desk = mcp.desk.clone();
        let runtime = Builder::new()
            .module(Module_(others.clone()))
            .module(mcp)
            .build(events.clone());
        Self {
            root,
            address,
            others,
            events,
            desk,
            runtime,
        }
    }

    fn come_from(&self, program: &str) {
        *lock(&self.desk.setup.peer) = Some(Peer {
            process: 1,
            program: Some(program.into()),
            started_by: None,
        });
    }

    fn enable(&self, on: bool) {
        let values = BTreeMap::from([("mcp.enabled".to_owned(), json!(on))]);
        self.ask::<SetSettings>(SettingsMap { values }).unwrap();
        until("the switch", || {
            (self.status().enabled == on && self.is_open() == on).then_some(())
        });
    }

    fn is_open(&self) -> bool {
        connect(&self.address).is_ok()
    }

    fn ask<C: Command>(&self, params: C::Params) -> Result<C::Result> {
        self.runtime.context().call::<C>(params)
    }

    fn status(&self) -> McpStatus {
        self.ask::<GetMcpStatus>(Empty {}).unwrap()
    }

    fn approvals(&self) -> Vec<McpApproval> {
        self.ask::<GetMcpApprovals>(Empty {}).unwrap().approvals
    }

    /// The next request for the user.
    fn approval(&self) -> McpApproval {
        until("a request", || self.approvals().pop())
    }

    fn answer(&self, id: &str, decision: McpDecision) -> Result<()> {
        let id = id.to_owned();
        self.ask::<AnswerMcp>(McpAnswer { id, decision }).map(drop)
    }

    fn accept(&self, changes: &[u32]) -> Result<()> {
        let changes = changes.to_vec();
        self.answer(&self.approval().id, McpDecision::Apply { changes })
    }

    fn path(&self, below: &str) -> String {
        path_text(
            below
                .split('/')
                .fold(self.root.clone(), |path, part| path.join(part)),
        )
    }

    /// As an application writes it. On Windows every full path will do.
    fn text(&self, below: &str) -> String {
        let path = self.path(below);
        if cfg!(windows) {
            path
        } else {
            format!("/{path}")
        }
    }

    /// An application with this access to `open`.
    fn client(&self, access: McpAccess) -> Client {
        let mut client = self.connect("Tester");
        let first = client.start("search_files", json!({ "query": "x" }));
        let folders = vec![self.path("open")];
        let id = self.approval().id;
        self.answer(&id, McpDecision::Connect { access, folders })
            .unwrap();
        client.finish(first).unwrap();
        client
    }

    fn change(&self, access: McpAccess, folders: &[&str]) -> Result<McpStatus> {
        self.ask::<ChangeMcpClient>(UpdateMcpClient {
            id: self.status().clients[0].id.clone(),
            access,
            folders: folders.iter().map(|folder| self.path(folder)).collect(),
        })
    }

    fn started(&self) -> usize {
        lock(&self.others.started).len()
    }

    fn closed(&self, id: &str) -> Vec<McpClosing> {
        let events = lock(&self.events.0);
        let own = events
            .iter()
            .filter(|(name, data)| *name == "mcp.approvalClosed" && data["id"] == id);
        own.map(|(_, data)| serde_json::from_value(data["reason"].clone()).unwrap())
            .collect()
    }

    /// From a program of its own.
    fn connect(&self, name: &str) -> Client {
        self.connect_from(name, &format!("/apps/{name}.exe"))
    }

    fn connect_from(&self, name: &str, program: &str) -> Client {
        self.come_from(program);
        self.begin(name)
    }

    fn connect_through(&self, name: &str, connector: &std::path::Path, program: &str) -> Client {
        *lock(&self.desk.setup.peer) = Some(Peer {
            process: 1,
            program: Some(connector.into()),
            started_by: Some(program.into()),
        });
        self.begin(name)
    }

    fn begin(&self, name: &str) -> Client {
        let connection = connect(&self.address).unwrap();
        let (sender, messages) = channel();
        let mut reader = BufReader::new(connection.reader);
        thread::spawn(move || {
            while let Ok(Some(message)) = wire::receive::<FromApp>(&mut reader) {
                if sender.send(message).is_err() {
                    return;
                }
            }
        });
        let mut client = Client {
            name: name.into(),
            writer: connection.writer,
            closer: connection.closer,
            messages,
            next: 0,
            waited: 0,
            others: vec![],
        };
        wire::send(&mut client.writer, &ToApp::Hello { version: VERSION }).unwrap();
        let ready = client.messages.recv_timeout(PATIENCE).unwrap();
        assert_eq!(ready, FromApp::Ready { version: VERSION });
        client
    }
}

impl Drop for World {
    fn drop(&mut self) {
        for held in [&self.others.hang, &self.others.slow, &self.others.gate] {
            held.store(false, Ordering::SeqCst);
        }
        self.runtime.stop();
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct Client {
    name: String,
    writer: Writer,
    closer: Closer,
    messages: Receiver<FromApp>,
    next: u64,
    waited: usize,
    /// Answers to calls that were not looked at yet.
    others: Vec<(u64, Answer)>,
}

/// The end of the program. On Windows a connection lasts until both its halves are gone, and
/// closing it lets go of the reader.
impl Drop for Client {
    fn drop(&mut self) {
        self.closer.close();
    }
}

type Answer = std::result::Result<Value, String>;

impl Client {
    fn start(&mut self, tool: &str, arguments: Value) -> u64 {
        self.next += 1;
        let call = ToApp::Call {
            id: self.next,
            caller: Caller {
                name: self.name.clone(),
                ..Caller::default()
            },
            tool: tool.into(),
            arguments,
        };
        // An error shows in the missing answer.
        let _ = wire::send(&mut self.writer, &call);
        self.next
    }

    fn finish(&mut self, call: u64) -> Answer {
        loop {
            if let Some(found) = self.others.iter().position(|(id, _)| *id == call) {
                return self.others.remove(found).1;
            }
            match self.messages.recv_timeout(PATIENCE) {
                Ok(FromApp::Waiting { .. }) => self.waited += 1,
                Ok(FromApp::Done { id, result }) => self.others.push((id, Ok(result))),
                Ok(FromApp::Failed { id, message }) => self.others.push((id, Err(message))),
                Ok(FromApp::Ready { .. }) => {}
                Err(_) => return Err("closed".into()),
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Answer {
        let call = self.start(tool, arguments);
        self.finish(call)
    }

    fn read(&mut self, path: &str) -> Answer {
        self.call("read_preview", json!({ "path": path }))
    }

    fn rename(&mut self, path: &str, new_name: &str) -> u64 {
        let changes = json!([{ "path": path, "new_name": new_name }]);
        self.start("rename_files", json!({ "changes": changes }))
    }
}

const CHANGE: McpAccess = McpAccess::ReadAndOrganise;
const READ: McpAccess = McpAccess::ReadOnly;

// Life

#[test]
fn there_is_no_pipe_until_the_user_turns_it_on() {
    let world = World::new("switch", quick());
    let mut client = world.client(CHANGE);
    let call = client.rename(&world.text("open/a.txt"), "z.txt");
    let id = world.approval().id;
    world.enable(false);
    assert_eq!(client.finish(call), Err("closed".into()));
    assert!(world.approvals().is_empty());
    assert_eq!(world.closed(&id), [McpClosing::Withdrawn]);
    assert_eq!(world.accept_late(&id), Err(ErrorCode::NotFound));
    assert_eq!(world.started(), 0);
    world.enable(true);
    // The user does not have to let it in again.
    assert!(
        world
            .connect("Tester")
            .read(&world.text("open/a.txt"))
            .is_ok()
    );
    let all = SettingsKeys { keys: vec![] };
    world.ask::<ResetSettings>(all).unwrap();
    until("the end", || (!world.is_open()).then_some(()));
    assert!(!world.status().enabled);
}

impl World {
    fn accept_late(&self, id: &str) -> std::result::Result<(), ErrorCode> {
        let decision = McpDecision::Apply { changes: vec![1] };
        self.answer(id, decision).map_err(|error| error.code)
    }
}

#[test]
fn a_taken_address_is_reported_and_can_be_tried_again() {
    let world = World::new("address", quick());
    let second = World::again(world.root.join("second"), world.address.clone(), quick());
    let values = BTreeMap::from([("mcp.enabled".to_owned(), json!(true))]);
    second.ask::<SetSettings>(SettingsMap { values }).unwrap();
    until("the error", || second.status().error);
    assert!(second.status().enabled);
    world.enable(false);
    let status = second.ask::<RestartMcp>(Empty {}).unwrap();
    assert!(status.error.is_none() && second.is_open());
    // It is open already: closed and opened again.
    let mut client = second.connect("Tester");
    assert!(second.ask::<RestartMcp>(Empty {}).unwrap().error.is_none());
    assert_eq!(client.read("//tmp/x"), Err("closed".into()));
    assert!(second.is_open());
    let expected = format!("\"{}\"", second.root.join("goodfiles-mcp.exe").display());
    assert_eq!(status.connect_command, expected);
}

#[test]
fn applications_are_known_after_a_restart_unless_the_list_is_damaged() {
    let mut world = World::new("restart", quick());
    drop(world.client(READ));
    let restart = |world: &mut World| {
        world.runtime.stop();
        let next = World::again(world.root.clone(), world.address.clone(), quick());
        // Without removing the files.
        let old = std::mem::replace(world, next);
        std::mem::forget(old);
        world.enable(true);
    };
    restart(&mut world);
    let status = world.status();
    assert!(status.clients[0].last_used_ms.is_some());
    assert!(
        world
            .connect("Tester")
            .read(&world.text("open/a.txt"))
            .is_ok()
    );

    world.runtime.stop();
    fs::write(world.root.join("data/mcp.json"), "{\"clients\": [{").unwrap();
    restart(&mut world);
    assert!(world.status().clients.is_empty());
    assert!(world.root.join("data/mcp.damaged.json").exists());
    let mut client = world.connect("Tester");
    client.start("read_preview", json!({ "path": world.text("open/a.txt") }));
    assert!(world.approval().plan.is_none());
}

// Connecting

#[test]
fn the_user_is_asked_once_for_a_new_application() {
    let world = World::new("connect", quick());
    let mut client = world.connect("Evil\u{202E}\n\"GoodFiles\"\u{200B}  app");
    let path = world.text("open/a.txt");
    let calls = [0; 3].map(|_| client.start("read_preview", json!({ "path": path })));
    let approval = world.approval();
    assert_eq!(approval.client.name, "Evil \"GoodFiles\" app");
    assert!(approval.client.folders.is_empty() && approval.client.access == READ);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(world.approvals().len(), 1);
    // Nobody learns whether a file exists before that.
    assert_eq!(world.others.asked.lock().unwrap().len(), 0);

    let connect = |access, folder: &str| {
        let folders = vec![world.path(folder)];
        let answer = world.answer(&approval.id, McpDecision::Connect { access, folders });
        answer.map_err(|error| error.code)
    };
    lock(&world.others.excluded).push(world.path("secret"));
    assert_eq!(connect(READ, "secret"), Err(ErrorCode::Excluded));
    assert_eq!(connect(READ, "missing"), Err(ErrorCode::NotFound));
    assert_eq!(connect(READ, "open/a.txt"), Err(ErrorCode::NotAFolder));
    let nothing = McpDecision::Connect {
        access: READ,
        folders: vec![],
    };
    assert_eq!(
        world.answer(&approval.id, nothing).unwrap_err().code,
        ErrorCode::InvalidRequest
    );
    assert_eq!(
        world.accept_late(&approval.id),
        Err(ErrorCode::InvalidRequest)
    );
    assert_eq!(connect(READ, "open"), Ok(()));
    assert_eq!(connect(CHANGE, "open"), Err(ErrorCode::NotFound));
    for call in calls {
        assert!(client.finish(call).is_ok());
    }
    assert!(client.waited >= 3);
    assert_eq!(world.closed(&approval.id), [McpClosing::Answered]);
    assert_eq!(world.status().clients[0].access, READ);
}

#[test]
fn a_program_asks_to_connect_once_at_a_time() {
    let world = World::new("places", quick());
    let arguments = json!({ "query": "x" });
    let mut evil = world.connect("evil");
    let first = evil.start("search_files", arguments.clone());
    world.approval();
    // Another name does not help a connection.
    for name in ["e1", "e2"] {
        evil.name = name.into();
        let message = evil.call("search_files", arguments.clone()).unwrap_err();
        assert!(message.contains("Too many"), "{message}");
    }
    assert_eq!(world.approvals().len(), 1);
    // Applications in the same program can ask at the same time, but only a few.
    let others = ["e1", "e2"].map(|name| {
        let mut client = world.connect_from(name, "/apps/evil.exe");
        client.start("search_files", arguments.clone());
        client
    });
    until("three", || (world.approvals().len() == 3).then_some(()));
    let mut fourth = world.connect_from("e3", "/apps/evil.exe");
    let message = fourth.call("search_files", arguments.clone()).unwrap_err();
    assert!(message.contains("same program"), "{message}");
    let mut good = world.connect("Good");
    good.start("search_files", arguments);
    until("all", || (world.approvals().len() == 4).then_some(()));
    drop(others);
    wire::send(&mut evil.writer, &ToApp::Cancel { id: first }).unwrap();
    until("one", || (world.approvals().len() == 1).then_some(()));
    assert_eq!(world.approval().client.name, "Good");
}

#[test]
fn a_program_that_is_never_answered_stops_asking() {
    let limits = Limits {
        connect: Duration::from_millis(50),
        ..quick()
    };
    let world = World::new("tired", limits);
    let arguments = json!({ "query": "x" });
    let asked = |world: &World| {
        let events = lock(&world.events.0);
        events
            .iter()
            .filter(|(name, _)| *name == "mcp.approvalRequested")
            .count()
    };
    for _ in 0..5 {
        let mut client = world.connect("evil");
        assert!(client.call("search_files", arguments.clone()).is_err());
    }
    assert_eq!(asked(&world), 3);
    // Another name does not help for long.
    for n in 0..6 {
        let mut client = world.connect_from(&format!("n{n}"), "/apps/evil.exe");
        assert!(client.call("search_files", arguments.clone()).is_err());
    }
    assert_eq!(asked(&world), 6);
    // Who gives up at once has more tries, but not without end.
    for (renames, most) in [(false, 9), (true, 18)] {
        let world = World::new("restless", quick());
        let mut client = world.connect("evil");
        for n in 0..most + 3 {
            if renames {
                client.name = format!("n{n}");
            }
            let call = client.start("search_files", arguments.clone());
            until("an answer", || {
                let refused = client.messages.try_recv();
                let refused = matches!(refused, Ok(FromApp::Failed { .. }));
                (refused || !world.approvals().is_empty()).then_some(())
            });
            wire::send(&mut client.writer, &ToApp::Cancel { id: call }).unwrap();
            until("the end", || world.approvals().is_empty().then_some(()));
        }
        assert_eq!(asked(&world), most);
    }
}

#[test]
fn an_application_from_another_folder_is_a_new_one() {
    let world = World::new("folder", quick());
    drop(world.client(CHANGE));
    let program = "/other/Tester.exe";
    let mut client = world.connect_from("Tester", program);
    let read = json!({ "path": world.text("open/a.txt") });
    let call = client.start("read_preview", read);
    let approval = world.approval();
    assert!(approval.plan.is_none());
    assert_eq!(approval.client.program.as_deref(), Some(program));
    let folders = vec![world.path("secret")];
    let access = READ;
    let decision = McpDecision::Connect { access, folders };
    world.answer(&approval.id, decision).unwrap();
    assert!(client.finish(call).is_err());
    // Neither takes anything from the other.
    assert!(client.read(&world.text("secret/key.txt")).is_ok());
    let mut first = world.connect("Tester");
    assert!(first.read(&world.text("open/a.txt")).is_ok());
    assert!(first.read(&world.text("secret/key.txt")).is_err());
    assert_eq!(world.status().clients.len(), 2);
}

#[test]
fn an_updated_application_keeps_its_access() {
    let world = World::new("update", quick());
    let read = json!({ "path": world.text("open/a.txt") });
    let mut old = world.connect_from("Tester", "/apps/app-1.9.3/Tester.exe");
    let call = old.start("read_preview", read.clone());
    let (access, folders) = (READ, vec![world.path("open")]);
    let decision = McpDecision::Connect { access, folders };
    world.answer(&world.approval().id, decision).unwrap();
    assert!(old.finish(call).is_ok());
    let mut new = world.connect_from("Tester", "/apps/app-1.10.0/Tester.exe");
    assert!(new.call("read_preview", read.clone()).is_ok());
    assert_eq!(world.status().clients.len(), 1);
    let mut other = world.connect_from("Tester", "/apps/copy-1.10.0/Tester.exe");
    other.start("read_preview", read);
    assert!(world.approval().plan.is_none());
}

/// Windows does not always tell the path in the same way.
#[test]
fn a_program_in_other_letters_joins_the_open_request() {
    let world = World::new("letters", quick());
    let arguments = json!({ "path": world.text("open/a.txt") });
    let mut calls = ["/apps/Tester.exe", "/Apps/TESTER.exe"].map(|program| {
        let mut client = world.connect_from("Tester", program);
        let call = client.start("read_preview", arguments.clone());
        let waits = client.messages.recv_timeout(PATIENCE);
        assert!(matches!(waits, Ok(FromApp::Waiting { .. })), "{waits:?}");
        (client, call)
    });
    let approvals = world.approvals();
    assert_eq!(approvals.len(), 1);
    let (access, folders) = (READ, vec![world.path("open")]);
    let decision = McpDecision::Connect { access, folders };
    world.answer(&approvals[0].id, decision).unwrap();
    for (client, call) in &mut calls {
        assert!(client.finish(*call).is_ok());
    }
}

#[test]
fn nobody_is_asked_for_a_call_that_has_ended() {
    let world = World::new("ended", quick());
    let cancel = CancelToken::new();
    cancel.cancel();
    let call = |name: &str, tool, arguments| {
        let caller = Caller {
            name: name.into(),
            ..Caller::default()
        };
        let peer = lock(&world.desk.setup.peer).clone().unwrap();
        let who = Who::new(&caller, &peer).unwrap();
        let turn = crate::desk::Caller {
            connection: 0,
            call: 0,
            cancel: &cancel,
            waiting: &|_| {},
        };
        crate::service::answer(&world.desk, &who, &turn, tool, arguments)
    };
    let asked = || {
        let events = lock(&world.events.0);
        let asked = |(name, _): &&(_, _)| *name == "mcp.approvalRequested";
        events.iter().filter(asked).count()
    };
    drop(world.client(CHANGE));
    let before = asked();
    let new = call("New", "search_files", json!({ "query": "x" }));
    assert_eq!(new, Err("Cancelled.".into()));
    let changes = json!([{ "path": world.text("open/a.txt"), "new_name": "z.txt" }]);
    let known = call("Tester", "rename_files", json!({ "changes": changes }));
    assert_eq!(known, Err("Cancelled.".into()));
    assert_eq!(asked(), before);
}

#[test]
fn a_connection_of_a_removed_application_ends_whatever_names_it_used() {
    let world = World::new("names", quick());
    let mut client = world.client(READ);
    for n in 0..40 {
        client.name = format!("n{n}");
        let call = client.start("search_files", json!({ "query": "x" }));
        wire::send(&mut client.writer, &ToApp::Cancel { id: call }).unwrap();
        thread::sleep(Duration::from_millis(10));
    }
    client.name = "Tester".into();
    until("a place", || client.read(&world.text("open/a.txt")).ok());
    let id = world.status().clients[0].id.clone();
    world
        .ask::<RemoveMcpClient>(McpClientParams { id })
        .unwrap();
    let status = json!({ "request_id": "1" });
    assert_eq!(
        client.call("get_change_status", status),
        Err("closed".into())
    );
}

/// Answers while the search module takes its time, and lets the application leave meanwhile.
fn answer_and_leave(world: &World, client: &mut Client, call: u64, decision: McpDecision) {
    let id = world.approval().id;
    world.others.gate.store(true, Ordering::SeqCst);
    thread::scope(|scope| {
        let answer = scope.spawn(|| world.answer(&id, decision));
        until("the check", || {
            (world.others.at_gate.load(Ordering::SeqCst) == 1).then_some(())
        });
        wire::send(&mut client.writer, &ToApp::Cancel { id: call }).unwrap();
        thread::sleep(Duration::from_millis(400));
        world.others.gate.store(false, Ordering::SeqCst);
        let error = answer.join().unwrap().unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
    });
    assert_eq!(world.closed(&id), [McpClosing::Withdrawn]);
    assert!(world.approvals().is_empty());
}

#[test]
fn an_answer_for_nobody_has_no_effect() {
    let world = World::new("nobody", quick());
    let mut client = world.connect("Tester");
    let call = client.start("search_files", json!({ "query": "x" }));
    let folders = vec![world.path("open")];
    let access = CHANGE;
    answer_and_leave(
        &world,
        &mut client,
        call,
        McpDecision::Connect { access, folders },
    );
    assert!(world.status().clients.is_empty());

    let mut client = world.client(CHANGE);
    let call = client.rename(&world.text("open/a.txt"), "z.txt");
    let changes = vec![1];
    answer_and_leave(&world, &mut client, call, McpDecision::Apply { changes });
    assert_eq!(world.started(), 0);
}

/// A call that waits looks only now and then whether it was cancelled.
#[test]
fn a_call_cancelled_in_the_last_moment_has_no_effect() {
    let world = World::new("moment", quick());
    drop(world.client(CHANGE));
    let caller = Caller {
        name: "Tester".into(),
        ..Caller::default()
    };
    let who = Who::new(
        &caller,
        &world.desk.setup.peer.lock().unwrap().clone().unwrap(),
    )
    .unwrap();
    let cancel = CancelToken::new();
    let changes = json!([{ "path": world.text("open/a.txt"), "new_name": "z.txt" }]);
    let arguments = json!({ "changes": changes });
    thread::scope(|scope| {
        let call = scope.spawn(|| {
            let turn = crate::desk::Caller {
                connection: 0,
                call: 0,
                cancel: &cancel,
                waiting: &|_| {},
            };
            crate::service::answer(&world.desk, &who, &turn, "rename_files", arguments)
        });
        let id = world.approval().id;
        world.others.gate.store(true, Ordering::SeqCst);
        let changes = vec![1];
        let (world, asked) = (&world, id.clone());
        let answer = scope.spawn(move || world.answer(&asked, McpDecision::Apply { changes }));
        until("the check", || {
            (world.others.at_gate.load(Ordering::SeqCst) == 1).then_some(())
        });
        cancel.cancel();
        world.others.gate.store(false, Ordering::SeqCst);
        let error = answer.join().unwrap().unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert!(call.join().unwrap().is_err());
        assert_eq!(world.closed(&id), [McpClosing::Withdrawn]);
    });
    assert_eq!(world.started(), 0);
}

#[test]
fn a_declined_application_does_not_ask_again() {
    let world = World::new("decline", quick());
    let mut client = world.connect("Tester");
    let arguments = json!({ "path": world.text("open/a.txt") });
    let call = client.start("read_preview", arguments.clone());
    world
        .answer(&world.approval().id, McpDecision::Decline)
        .unwrap();
    assert!(client.finish(call).unwrap_err().contains("not given"));
    let refusal = client.call("read_preview", arguments.clone()).unwrap_err();
    assert!(refusal.contains("declined"), "{refusal}");
    // Neither under another name nor with a new connection.
    client.name = "Other".into();
    assert!(client.call("read_preview", arguments.clone()).is_err());
    assert!(
        world
            .connect("Tester")
            .call("read_preview", arguments.clone())
            .is_err()
    );
    // Others in the same program can, but it could make up names.
    for name in ["Two", "Three", "Four", "Five", "Six"] {
        let mut client = world.connect_from(name, "/apps/Tester.exe");
        let call = client.start("read_preview", arguments.clone());
        world
            .answer(&world.approval().id, McpDecision::Decline)
            .unwrap();
        assert!(client.finish(call).is_err());
    }
    for program in ["/apps/Tester.exe", "/Apps/TESTER.exe"] {
        let mut client = world.connect_from("Seven", program);
        let refusal = client.call("read_preview", arguments.clone()).unwrap_err();
        assert!(refusal.contains("same program"), "{refusal}");
    }
    assert!(world.approvals().is_empty() && world.status().clients.is_empty());
    // Whoever turns it off and on again wants to start afresh.
    world.enable(false);
    world.enable(true);
    let mut client = world.connect("Tester");
    client.start("read_preview", arguments);
    world.approval();
}

#[test]
fn copies_of_a_program_leave_places_for_others() {
    let world = World::new("copies", quick());
    let arguments = json!({ "query": "x" });
    let ask = |copy: usize, name: usize| {
        let program = format!("/copy{copy}/evil.exe");
        let mut client = world.connect_from(&format!("n{name}"), &program);
        let before = world.approvals().len();
        client.start("search_files", arguments.clone());
        let mut refused = false;
        until("an answer", || {
            refused = matches!(client.messages.try_recv(), Ok(FromApp::Failed { .. }));
            (refused || world.approvals().len() > before).then_some(())
        });
        (client, !refused)
    };
    let mut clients = vec![];
    for (copy, places) in [(0, 3), (1, 3), (2, 1), (3, 1)] {
        let asked: Vec<_> = (0..4).map(|name| ask(copy, name)).collect();
        assert_eq!(asked.iter().filter(|(_, asked)| *asked).count(), places);
        clients.extend(asked);
    }
    let mut good = world.connect("Good");
    good.start("search_files", arguments.clone());
    until("the good one", || {
        let approvals = world.approvals();
        approvals
            .iter()
            .any(|a| a.client.name == "Good")
            .then_some(())
    });
}

#[test]
fn a_declined_program_does_not_silence_one_with_the_same_name() {
    let world = World::new("impostor", quick());
    let arguments = json!({ "query": "x" });
    let mut evil = world.connect_from("Tester", "/evil/Tester.exe");
    let call = evil.start("search_files", arguments.clone());
    world
        .answer(&world.approval().id, McpDecision::Decline)
        .unwrap();
    assert!(evil.finish(call).is_err());
    let mut again = world.connect_from("Tester", "/evil/Tester.exe");
    assert!(again.call("search_files", arguments.clone()).is_err());
    let mut real = world.connect("Tester");
    let call = real.start("search_files", arguments.clone());
    let approval = world.approval();
    let program = approval.client.program;
    assert_eq!(program.as_deref(), Some("/apps/Tester.exe"));
    // Nor does it get what the user gives to that one.
    let (access, folders) = (McpAccess::ReadOnly, vec![world.path("open")]);
    world
        .answer(&approval.id, McpDecision::Connect { access, folders })
        .unwrap();
    assert!(real.finish(call).is_ok());
    let refusal = again.call("search_files", arguments).unwrap_err();
    assert!(refusal.contains("declined"), "{refusal}");
}

#[test]
fn a_declined_program_never_gets_the_access_of_a_namesake() {
    let limits = Limits {
        silence: Duration::from_millis(300),
        ..quick()
    };
    let world = World::new("namesake", limits);
    let arguments = json!({ "path": world.text("open/a.txt") });
    let mut evil = world.connect_from("Tester", "/evil/Tester.exe");
    let call = evil.start("read_preview", arguments.clone());
    world
        .answer(&world.approval().id, McpDecision::Decline)
        .unwrap();
    assert!(evil.finish(call).is_err());
    drop(world.client(READ));
    thread::sleep(Duration::from_millis(400));
    let mut again = world.connect_from("Tester", "/evil/Tester.exe");
    again.start("read_preview", arguments);
    let approval = world.approval();
    assert_eq!(approval.client.program.as_deref(), Some("/evil/Tester.exe"));
}

fn without_path(world: &World, process: u32) -> Client {
    *lock(&world.desk.setup.peer) = Some(Peer {
        process,
        program: None,
        started_by: None,
    });
    world.begin("Tester")
}

#[test]
fn a_declined_program_without_a_path_cannot_ask_from_another_process() {
    let world = World::new("nameless", quick());
    let arguments = json!({ "query": "x" });
    let mut first = without_path(&world, 7);
    let call = first.start("search_files", arguments.clone());
    world
        .answer(&world.approval().id, McpDecision::Decline)
        .unwrap();
    assert!(first.finish(call).is_err());
    let mut second = without_path(&world, 8);
    let refusal = second.call("search_files", arguments.clone()).unwrap_err();
    assert!(refusal.contains("declined"), "{refusal}");
    // One with a path is another.
    let mut other = world.connect("Tester");
    other.start("search_files", arguments);
    assert!(world.approval().client.program.is_some());
}

#[test]
fn what_a_program_without_a_path_may_do_ends_with_it() {
    let world = World::new("nameless-end", quick());
    let arguments = json!({ "query": "x" });
    let (access, folders) = (READ, vec![world.path("open")]);
    let decision = McpDecision::Connect { access, folders };
    let mut first = without_path(&world, 7);
    let call = first.start("search_files", arguments.clone());
    world
        .answer(&world.approval().id, decision.clone())
        .unwrap();
    assert!(first.finish(call).is_ok());
    // Another connection of the same process keeps it.
    let mut second = without_path(&world, 7);
    assert!(second.call("search_files", arguments.clone()).is_ok());
    drop(first);
    assert!(second.call("search_files", arguments.clone()).is_ok());
    assert_eq!(world.status().clients.len(), 1);
    drop(second);
    until("the end", || {
        world.status().clients.is_empty().then_some(())
    });
    // A later process with the same number has to ask.
    let mut later = without_path(&world, 7);
    let call = later.start("search_files", arguments);
    world.answer(&world.approval().id, decision).unwrap();
    assert!(later.finish(call).is_ok());
}

#[test]
fn a_refusal_does_not_reach_a_namesake_without_a_path_that_was_let_in() {
    let world = World::new("nameless-two", quick());
    let arguments = json!({ "query": "x" });
    let ask = |process: u32| {
        let mut client = without_path(&world, process);
        let call = client.start("search_files", arguments.clone());
        (client, call)
    };
    let (mut first, call) = ask(7);
    let (access, folders) = (READ, vec![world.path("open")]);
    let connect = McpDecision::Connect { access, folders };
    world.answer(&world.approval().id, connect.clone()).unwrap();
    assert!(first.finish(call).is_ok());
    let (mut second, call) = ask(8);
    world
        .answer(&world.approval().id, McpDecision::Decline)
        .unwrap();
    assert!(second.finish(call).is_err());
    assert!(first.call("search_files", arguments.clone()).is_ok());
}

/// The question stays open after the application was told to come back later.
#[test]
fn nothing_is_given_to_a_program_without_a_path_that_has_ended() {
    let limits = Limits {
        hand_over: Duration::from_millis(300),
        ..quick()
    };
    let world = World::new("nameless-gone", limits);
    let mut client = without_path(&world, 7);
    assert!(
        client
            .call("search_files", json!({ "query": "x" }))
            .is_err()
    );
    drop(client);
    // For the end of the connection to be noticed.
    thread::sleep(Duration::from_millis(200));
    let (access, folders) = (READ, vec![world.path("open")]);
    world
        .answer(
            &world.approval().id,
            McpDecision::Connect { access, folders },
        )
        .unwrap();
    assert!(world.status().clients.is_empty());
}

/// Whoever starts anew for each request would otherwise ask without end.
#[test]
fn programs_without_a_path_are_silenced_together() {
    let world = World::new("nameless-leaves", quick());
    let arguments = json!({ "query": "x" });
    for process in 0..9 {
        let mut client = without_path(&world, process);
        client.start("search_files", arguments.clone());
        world.approval();
        drop(client);
        until("the end", || world.approvals().is_empty().then_some(()));
    }
    let answer = without_path(&world, 9).call("search_files", arguments);
    assert!(answer.unwrap_err().contains("several times"));
}

/// The program that a connection comes through tells who has started it, so it must be ours.
#[test]
fn a_connection_program_of_another_copy_gets_nothing() {
    let world = World::new("foreign", quick());
    fs::write(&world.desk.setup.program, "").unwrap();
    let launcher = format!("goodfiles{}", std::env::consts::EXE_SUFFIX);
    fs::write(world.root.join(launcher), "").unwrap();
    // What the settings show as the command need not exist, so nothing may depend on it.
    let own = world.root.join("versions/1.0.0/goodfiles-mcp.exe");
    let other = world.root.join("other/goodfiles-mcp.exe");
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    for program in [&own, &other] {
        fs::write(program, "").unwrap();
    }
    let started = "/apps/Tester.exe";
    let connect = |through: &PathBuf| {
        let mut client = world.connect_through("Tester", through, started);
        let call = client.start("search_files", json!({ "query": "x" }));
        (client, call)
    };
    let (mut client, call) = connect(&own);
    let approval = world.approval();
    assert_eq!(approval.client.program.as_deref(), Some(started));
    let (access, folders) = (READ, vec![world.path("open")]);
    let decision = McpDecision::Connect { access, folders };
    world.answer(&approval.id, decision).unwrap();
    assert!(client.finish(call).is_ok());

    let (mut client, call) = connect(&other);
    let refusal = client.finish(call).unwrap_err();
    assert!(refusal.contains("another copy"), "{refusal}");
    assert!(world.approvals().is_empty());
}

#[test]
fn a_declined_connection_learns_no_outcome() {
    let world = World::new("outcome", quick());
    let program = "/apps/node.exe";
    let query = json!({ "query": "x" });
    let mut good = world.connect_from("Good", program);
    let call = good.start("search_files", query.clone());
    let (access, folders) = (CHANGE, vec![world.path("open")]);
    let decision = McpDecision::Connect { access, folders };
    world.answer(&world.approval().id, decision).unwrap();
    good.finish(call).unwrap();
    let mut bad = world.connect_from("Bad", program);
    let call = bad.start("search_files", query);
    world
        .answer(&world.approval().id, McpDecision::Decline)
        .unwrap();
    assert!(bad.finish(call).is_err());

    let call = good.rename(&world.text("open/a.txt"), "z.txt");
    let id = world.approval().id;
    world.accept(&[1]).unwrap();
    good.finish(call).unwrap();
    let status = json!({ "request_id": id });
    assert!(good.call("get_change_status", status.clone()).is_ok());
    bad.name = "Good".into();
    let refusal = bad.call("get_change_status", status).unwrap_err();
    assert!(refusal.contains("declined"), "{refusal}");
}

#[test]
fn a_disabled_application_stays_in_the_list_and_gets_nothing() {
    let world = World::new("disabled", quick());
    let mut client = world.client(READ);
    world.change(McpAccess::Disabled, &[]).unwrap();
    assert!(client.read(&world.text("open/a.txt")).is_err());
    assert!(world.approvals().is_empty());
    let error = world.change(READ, &[]).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    let error = world.change(READ, &["open/a.txt"]).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotAFolder);
    world.change(READ, &["open"]).unwrap();
    assert!(client.read(&world.text("open/a.txt")).is_ok());

    let id = world.status().clients[0].id.clone();
    let id = McpClientParams { id };
    assert!(
        world
            .ask::<RemoveMcpClient>(id.clone())
            .unwrap()
            .clients
            .is_empty()
    );
    assert_eq!(client.finish(99), Err("closed".into()));
    let error = world.ask::<RemoveMcpClient>(id).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[test]
fn too_many_new_applications_cannot_flood_the_user() {
    let world = World::new("flood", quick());
    let mut clients: Vec<_> = (0..11)
        .map(|n| world.connect(&format!("App {n}")))
        .collect();
    let arguments = json!({ "query": "x" });
    for client in &mut clients[..10] {
        client.start("search_files", arguments.clone());
    }
    until("ten requests", || {
        (world.approvals().len() == 10).then_some(())
    });
    assert!(clients[10].call("search_files", arguments.clone()).is_err());
    assert_eq!(world.approvals().len(), 10);
    // Those that are gone no longer count.
    clients.drain(..10);
    until("the end", || world.approvals().is_empty().then_some(()));
}

#[test]
fn an_unanswered_request_to_connect_expires() {
    let limits = Limits {
        connect: Duration::from_millis(300),
        ..quick()
    };
    let world = World::new("expiry", limits);
    let mut client = world.connect("Tester");
    let call = client.start("search_files", json!({ "query": "x" }));
    let id = world.approval().id;
    assert!(client.finish(call).unwrap_err().contains("not decided"));
    assert_eq!(world.closed(&id), [McpClosing::Expired]);
    assert_eq!(
        world.answer(&id, McpDecision::Decline).unwrap_err().code,
        ErrorCode::NotFound
    );
    // It may ask again, because nobody said no.
    client.start("search_files", json!({ "query": "x" }));
    assert_ne!(world.approval().id, id);
}

// Reading

#[test]
fn a_search_finds_only_what_is_allowed() {
    let world = World::new("search", quick());
    let mut client = world.client(READ);
    lock(&world.others.excluded).push(world.path("open/sub"));
    *lock(&world.others.hits) = [
        "open/a.txt",
        "secret/key.txt",
        "open/sub/c.txt",
        "open/gone",
    ]
    .map(|path| world.path(path))
    .to_vec();
    lock(&world.others.asked).clear();
    let found = client
        .call("search_files", json!({ "query": "a" }))
        .unwrap();
    assert_eq!(
        found["results"],
        json!([{
            "name": "a.txt", "path": world.path("open/a.txt"), "kind": found["results"][0]["kind"],
            "size": 3, "modified": found["results"][0]["modified"],
        }])
    );
    let asked = lock(&world.others.asked).clone();
    assert!(
        asked.iter().all(|folder| *folder == world.path("open")),
        "{asked:?}"
    );
    for folder in ["secret", "open/sub", "open/../secret"] {
        let arguments = json!({ "query": "a", "folder": world.text(folder) });
        assert!(client.call("search_files", arguments).is_err(), "{folder}");
    }
    world.others.broken.store(true, Ordering::SeqCst);
    assert!(
        client
            .call("search_files", json!({ "query": "a" }))
            .is_err()
    );
}

#[test]
fn a_text_is_read_in_pages() {
    let world = World::new("pages", quick());
    let mut client = world.client(READ);
    let text = "长".repeat(30_000);
    fs::write(world.root.join("open/long.txt"), &text).unwrap();
    let path = world.text("open/long.txt");
    let first = client.read(&path).unwrap();
    let offset = first["next_offset"].as_u64().unwrap();
    let rest = json!({ "path": path, "offset": offset });
    let second = client.call("read_preview", rest).unwrap();
    assert!(second["next_offset"].is_null());
    let whole = [&first, &second].map(|page| page["text"].as_str().unwrap().to_owned());
    assert_eq!(whole.concat().trim_end(), text);
    let late = json!({ "path": path, "offset": u64::MAX });
    assert_eq!(client.call("read_preview", late).unwrap()["text"], "");
    fs::write(world.root.join("open/p.jpg"), "x").unwrap();
    assert!(client.read(&world.text("open/p.jpg")).unwrap()["text"].is_null());
    assert!(
        client
            .read(&world.text("open"))
            .unwrap_err()
            .contains("folder")
    );
}

#[test]
fn nothing_outside_the_allowed_folders_can_be_reached() {
    let world = World::new("bypass", quick());
    let mut client = world.client(CHANGE);
    lock(&world.others.excluded).push(world.path("open/sub"));
    let mut paths = vec![
        world.text("secret/key.txt"),
        world.text("open/sub/c.txt"),
        world.text("open/missing.txt"),
        format!("{}/../secret/key.txt", world.text("open")),
        format!("{}/sub/../sub/c.txt", world.text("open")),
        // Another stream of the file, and a relative path.
        format!("{}:stream", world.text("open/a.txt")),
        format!("{}::$DATA", world.text("open/a.txt")),
        "open/a.txt".into(),
        r"C:open\a.txt".into(),
    ];
    // As devices.
    paths.push(format!(r"\\?\{}", world.path("open/a.txt")));
    paths.push(format!(r"\\.\{}", world.path("open/a.txt")));
    link(&world.path("secret"), &world.path("open/link"));
    link(&world.path("open/sub"), &world.path("open/inside"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(world.path("secret/key.txt"), world.path("open/key.txt")).unwrap();
    #[cfg(windows)]
    {
        paths.push(
            world
                .text("open/a.txt")
                .replacen(':', "$", 1)
                .replace("C$", r"\\localhost\C$"),
        );
        paths.push(r"\\localhost\pipe\x".into());
        paths.push(r"C:\Windows\win.ini".into());
        paths.push(world.text("open/SUB/C.TXT"));
    }
    paths.push(world.text("open/link/key.txt"));
    paths.push(world.text("open/key.txt"));
    paths.push(world.text("open/inside/c.txt"));
    for path in &paths {
        client.read(path).expect_err(path);
        let rename = client.rename(path, "z.txt");
        assert!(client.finish(rename).is_err(), "{path}");
        let to_move = json!({ "paths": [path], "destination": world.text("open/new") });
        assert!(client.call("move_files", to_move).is_err(), "{path}");
    }
    let outside = [
        world.text("secret"),
        world.text("secret/new"),
        world.text("open/sub"),
        world.text("open/sub/new"),
        world.text("open/link"),
        world.text("open/link/new"),
        format!("{}/new/../../secret", world.text("open")),
        world.text("open/b.txt"),
        world.text("open/b.txt/new"),
        world.text("elsewhere"),
    ];
    for destination in outside {
        let arguments = json!({ "paths": [world.text("open/a.txt")], "destination": destination });
        assert!(
            client.call("move_files", arguments).is_err(),
            "{destination}"
        );
    }
    // What the user gave, and what contains something closed, stays where it is.
    for path in ["open", "open/sub"] {
        let rename = client.rename(&world.text(path), "z");
        assert!(client.finish(rename).is_err(), "{path}");
    }
    assert!(world.approvals().is_empty());
    assert_eq!(world.started(), 0);
    assert!(client.read(&world.text("open/a.txt")).is_ok());
}

/// To a folder. A junction needs no rights, unlike a symbolic link.
#[cfg(windows)]
fn link(target: &str, at: &str) {
    let mut command = std::process::Command::new("cmd");
    let made = command.args(["/c", "mklink", "/J", at, target]).output();
    assert!(made.unwrap().status.success());
}

#[cfg(unix)]
fn link(target: &str, at: &str) {
    std::os::unix::fs::symlink(target, at).unwrap();
}

#[test]
fn an_allowed_folder_that_was_replaced_by_a_link_opens_nothing() {
    let world = World::new("replaced", quick());
    let mut client = world.client(READ);
    fs::rename(world.root.join("open"), world.root.join("old")).unwrap();
    link(&world.path("secret"), &world.path("open"));
    assert!(client.read(&world.text("open/key.txt")).is_err());
}

/// A drive without a letter, from a file in the temporary folder. This needs an administrator
/// and changes the drives of the computer for a moment, so it only happens on a machine that is
/// thrown away afterwards.
#[cfg(windows)]
#[test]
fn an_allowed_folder_on_a_drive_mounted_in_a_folder_is_open() {
    if std::env::var_os("GITHUB_ACTIONS").is_none() {
        return;
    }
    let diskpart = |world: &World, steps: &str| {
        let script = world.root.join("steps.txt");
        fs::write(&script, steps).unwrap();
        let mut command = std::process::Command::new("diskpart");
        let output = command.arg("/s").arg(script).output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(output.status.success(), "{text}");
    };
    let world = World::new("mounted", quick());
    let (disk, mount) = (world.path("drive.vhdx"), world.path("open/mnt"));
    fs::create_dir(&mount).unwrap();
    diskpart(
        &world,
        &format!(
            "create vdisk file=\"{disk}\" maximum=64 type=expandable\r\nattach vdisk\r\n\
             create partition primary\r\nformat fs=ntfs quick\r\nremove all noerr\r\n\
             assign mount=\"{mount}\"\r\n"
        ),
    );
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        fs::create_dir(world.root.join("open/mnt/work")).unwrap();
        fs::write(world.root.join("open/mnt/work/a.txt"), "mounted").unwrap();
        let mut client = world.client(READ);
        world.change(READ, &["open/mnt/work"]).unwrap();
        let stored = world.status().clients[0].folders.clone();
        assert_eq!(stored, [world.path("open/mnt/work")]);
        let read = client.read(&world.text("open/mnt/work/a.txt"));
        assert_eq!(read.unwrap()["text"], "mounted\n");
        assert!(client.read(&world.text("open/a.txt")).is_err());
    }));
    diskpart(
        &world,
        &format!("select vdisk file=\"{disk}\"\r\ndetach vdisk\r\n"),
    );
    result.unwrap();
}

#[test]
fn links_inside_an_allowed_folder_work_and_are_not_changed_themselves() {
    let world = World::new("inside", quick());
    let mut client = world.client(CHANGE);
    link(&world.path("open/sub"), &world.path("open/way"));
    let read = client.read(&world.text("open/way/c.txt")).unwrap();
    assert_eq!(read["path"], world.path("open/sub/c.txt"));
    let call = client.rename(&world.text("open/way"), "z");
    assert!(client.finish(call).unwrap_err().contains("is a link"));
    // Nothing is created at the other end of a link.
    link(&world.path("open/gone"), &world.path("open/dangling"));
    for destination in ["open/dangling", "open/dangling/x"] {
        let paths = [world.text("open/a.txt")];
        let arguments = json!({ "paths": paths, "destination": world.text(destination) });
        assert!(
            client.call("move_files", arguments).is_err(),
            "{destination}"
        );
    }
    // Two that lead to each other.
    link(&world.path("open/two"), &world.path("open/one"));
    link(&world.path("open/one"), &world.path("open/two"));
    assert!(client.read(&world.text("open/one/a")).is_err());
}

/// All ways in which a path can come from an application.
fn ways(world: &World, path: &str) -> Vec<(&'static str, Value)> {
    let a = world.text("open/a.txt");
    vec![
        ("read_preview", json!({ "path": path })),
        ("search_files", json!({ "query": "x", "folder": path })),
        (
            "rename_files",
            json!({ "changes": [{ "path": path, "new_name": "z" }] }),
        ),
        (
            "move_files",
            json!({ "paths": [path], "destination": world.text("open/sub") }),
        ),
        ("move_files", json!({ "paths": [a], "destination": path })),
    ]
}

/// Windows would sign the user in at a server that the application chose.
#[test]
fn other_computers_are_never_asked() {
    let world = World::new("servers", quick());
    let mut client = world.client(CHANGE);
    let mut paths = vec![
        "//evil-host/share/x".to_owned(),
        r"\\evil-host\share\x".into(),
        r"\/evil-host/share".into(),
        r"\\evil-host@SSL\DavWWWRoot\x".into(),
        r"\\?\UNC\evil-host\share\x".into(),
        r"\\.\UNC\evil-host\share\x".into(),
        r"\??\UNC\evil-host\share\x".into(),
        format!(r"{}\..\..\..\evil-host\x", world.text("open")),
    ];
    // Without the right to make such links there is nothing to test.
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_dir(r"\\evil-host\share", world.path("open/way"));
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink("/evil-host/share", world.path("open/way"));
    if made.is_ok() {
        paths.push(world.text("open/way"));
        paths.push(world.text("open/way/x"));
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../../evil-host/x", world.path("open/up")).unwrap();
        paths.push(world.text("open/up/x"));
    }
    for path in &paths {
        for (tool, arguments) in ways(&world, path) {
            assert!(client.call(tool, arguments).is_err(), "{tool} {path}");
        }
    }
    lock(&world.others.hits).push("//evil-host/share/x".into());
    let found = client
        .call("search_files", json!({ "query": "x" }))
        .unwrap();
    assert_eq!(found["results"], json!([]));
    #[cfg(unix)]
    {
        fs::rename(world.root.join("open"), world.root.join("old")).unwrap();
        std::os::unix::fs::symlink("/evil-host/open", world.path("open")).unwrap();
        assert!(client.read(&world.text("open/a.txt")).is_err());
    }
    assert!(!crate::reach::touched("evil-host"));
}

#[test]
fn nobody_learns_what_exists_elsewhere() {
    let world = World::new("oracle", quick());
    let mut client = world.client(CHANGE);
    for folder in ["secret", "open/private"] {
        fs::create_dir_all(world.path(folder)).unwrap();
        fs::write(world.path(&format!("{folder}/known")), "x").unwrap();
        fs::create_dir(world.path(&format!("{folder}/known folder"))).unwrap();
    }
    link(&world.path("secret"), &world.path("open/way"));
    lock(&world.others.excluded).push(world.path("open/private"));
    for folder in ["secret", "open/private", "open/way", "."] {
        for end in ["", ".", " ", "/", "/x", "/x.", "/NUL", ":x"] {
            for known in ["known", "known folder"] {
                let path = |name: &str| world.text(&format!("{folder}/{name}{end}"));
                let pairs = ways(&world, &path(known))
                    .into_iter()
                    .zip(ways(&world, &path("other")));
                for ((tool, there), (_, gone)) in pairs {
                    let there = client.call(tool, there).unwrap_err().replace(known, "N");
                    let gone = client.call(tool, gone).unwrap_err().replace("other", "N");
                    assert_eq!(there, gone);
                    assert!(there.contains("does not exist or is not in"), "{there}");
                }
            }
        }
    }
    for folder in ["secret", "open/private"] {
        assert!(!crate::reach::touched(
            &world.path(&format!("{folder}/known"))
        ));
    }
    assert!(world.approvals().is_empty());
}

#[test]
fn a_folder_that_is_excluded_later_is_taken_away_for_good() {
    let world = World::new("excluded", quick());
    let mut client = world.client(CHANGE);
    world.change(CHANGE, &["open", "open/sub"]).unwrap();
    let call = client.rename(&world.text("open/a.txt"), "z.txt");
    let id = world.approval().id;
    let excluded = vec![world.path("open")];
    lock(&world.others.excluded).clone_from(&excluded);
    world.runtime.context().emit(index(&excluded));
    until("the change", || {
        world.status().clients[0].folders.is_empty().then_some(())
    });
    assert!(client.finish(call).unwrap_err().contains("withdrawn"));
    assert_eq!(world.closed(&id), [McpClosing::Withdrawn]);
    lock(&world.others.excluded).clear();
    world.runtime.context().emit(index(&[]));
    assert!(client.read(&world.text("open/a.txt")).is_err());
}

#[test]
fn a_call_that_reads_can_be_cancelled_and_holds_up_nobody() {
    let world = World::new("cancel", quick());
    let mut client = world.client(READ);
    world.others.hang.store(true, Ordering::SeqCst);
    let path = world.text("open/a.txt");
    let arguments = json!({ "path": path });
    let calls = [0; 8].map(|_| client.start("read_preview", arguments.clone()));
    assert!(
        client
            .call("search_files", json!({ "query": "x" }))
            .unwrap_err()
            .contains("many")
    );
    let mut other = world.connect("Tester");
    assert!(other.call("search_files", json!({ "query": "x" })).is_ok());
    // `media` is told, which ends the others here as well. It only hears of what it reads.
    let held = || world.others.held.load(Ordering::SeqCst) == 8;
    until("the texts", || held().then_some(()));
    wire::send(&mut client.writer, &ToApp::Cancel { id: calls[0] }).unwrap();
    for call in &calls[1..] {
        assert!(client.finish(*call).is_ok());
    }
    assert!(client.read(&path).is_ok());
}

#[test]
fn a_change_of_the_access_reaches_calls_on_their_way() {
    let world = World::new("midway", quick());
    let mut client = world.client(READ);
    world.others.hang.store(true, Ordering::SeqCst);
    let call = client.start("read_preview", json!({ "path": world.text("open/a.txt") }));
    thread::sleep(Duration::from_millis(100));
    world.change(READ, &["open/sub"]).unwrap();
    world.others.hang.store(false, Ordering::SeqCst);
    assert!(client.finish(call).is_err());
}

#[test]
fn what_is_closed_while_it_is_read_is_not_told() {
    let world = World::new("late", quick());
    let mut client = world.client(READ);
    let read = |client: &mut Client, edit: &dyn Fn()| {
        world.others.hang.store(true, Ordering::SeqCst);
        let call = client.start(
            "read_preview",
            json!({ "path": world.text("open/sub/c.txt") }),
        );
        thread::sleep(Duration::from_millis(150));
        edit();
        world.others.hang.store(false, Ordering::SeqCst);
        client.finish(call)
    };
    assert!(read(&mut client, &|| {}).is_ok());
    let exclude = || lock(&world.others.excluded).push(world.path("open/sub"));
    assert!(read(&mut client, &exclude).is_err());
    lock(&world.others.excluded).clear();
    let replace = || {
        fs::copy(world.path("open/sub/c.txt"), world.path("secret/c.txt")).unwrap();
        fs::rename(world.path("open/sub"), world.path("open/old")).unwrap();
        link(&world.path("secret"), &world.path("open/sub"));
    };
    assert!(read(&mut client, &replace).is_err());
}

#[test]
fn cancelled_work_keeps_its_place_until_it_has_ended() {
    let world = World::new("pile", quick());
    let mut client = world.client(READ);
    let arguments = json!({ "path": world.text("open/a.txt") });
    let start = |client: &mut Client| {
        for _ in 0..8 {
            let id = client.start("read_preview", arguments.clone());
            wire::send(&mut client.writer, &ToApp::Cancel { id }).unwrap();
        }
        thread::sleep(Duration::from_millis(200));
    };
    let is_full = |client: &mut Client| {
        let answer = client.call("search_files", json!({ "query": "x" }));
        answer.is_err_and(|message| message.contains("many"))
    };
    world.others.slow.store(true, Ordering::SeqCst);
    start(&mut client);
    assert!(is_full(&mut client));
    // Connecting again is no way out.
    let begin = || {
        let mut client = world.connect("Tester");
        client.start("read_preview", arguments.clone());
        thread::sleep(Duration::from_millis(20));
    };
    (1..crate::service::CONNECTIONS_PER_PROGRAM).for_each(|_| begin());
    assert!(!world.is_welcome("/apps/Tester.exe"));
    world.others.slow.store(false, Ordering::SeqCst);
    until("the end", || (!is_full(&mut client)).then_some(()));
    until("places", || {
        world.is_welcome("/apps/Tester.exe").then_some(())
    });

    // The text is not read yet when the first requests to stop arrive.
    world.others.deaf.store(20, Ordering::SeqCst);
    world.others.hang.store(true, Ordering::SeqCst);
    start(&mut client);
    until("the end", || (!is_full(&mut client)).then_some(()));
}

impl World {
    /// Whether a connection of this program is answered.
    fn is_welcome(&self, program: &str) -> bool {
        self.come_from(program);
        let mut connection = connect(&self.address).unwrap();
        let _ = wire::send(&mut connection.writer, &ToApp::Hello { version: VERSION });
        let answer = wire::receive::<FromApp>(&mut BufReader::new(connection.reader));
        matches!(answer, Ok(Some(_)))
    }
}

#[test]
fn one_program_cannot_take_all_connections() {
    let world = World::new("many", quick());
    until("the first ones", || {
        world.is_welcome("/apps/other.exe").then_some(())
    });
    let connect = |_| world.connect("Evil");
    let all: Vec<_> = (0..crate::service::CONNECTIONS_PER_PROGRAM)
        .map(connect)
        .collect();
    assert!(!world.is_welcome("/apps/Evil.exe"));
    assert!(world.is_welcome("/apps/Good.exe"));
    drop(all);
    until("a place", || {
        world.is_welcome("/apps/Evil.exe").then_some(())
    });
}

// Changing

#[test]
fn files_are_renamed_as_the_user_accepts() {
    let world = World::new("rename", quick());
    let mut client = world.client(CHANGE);
    let changes = json!([
        { "path": world.text("open/a.txt"), "new_name": "one.txt" },
        { "path": world.text("open/b.txt"), "new_name": "two.txt" },
    ]);
    let call = client.start("rename_files", json!({ "changes": changes }));
    let approval = world.approval();
    let plan = approval.plan.clone().unwrap();
    assert_eq!(plan.changes.len(), 2);
    assert_eq!(plan.changes[0].path, world.path("open/a.txt"));
    assert_eq!(world.started(), 0);
    for wrong in [vec![], vec![3], vec![1, 1], vec![1, 3]] {
        assert_eq!(
            world.accept(&wrong).unwrap_err().code,
            ErrorCode::InvalidRequest
        );
    }
    world.accept(&[2]).unwrap();
    assert_eq!(world.accept_late(&approval.id), Err(ErrorCode::NotFound));
    let done = client.finish(call).unwrap();
    assert_eq!(done["status"], "done");
    assert_eq!(
        (&done["approved"], &done["requested"]),
        (&json!(1), &json!(2))
    );
    let changed =
        json!([{ "path": world.path("open/b.txt"), "new_path": world.path("open/two.txt") }]);
    assert_eq!(done["changed"], changed);
    assert!(world.root.join("open/a.txt").exists() && world.root.join("open/two.txt").exists());
    let started = lock(&world.others.started);
    let [start] = &started[..] else {
        panic!("{started:?}")
    };
    let Origin::Mcp { client: name, plan } = &start.origin else {
        panic!("{:?}", start.origin)
    };
    assert_eq!((&**name, plan), ("Tester", &approval.id));
}

#[test]
fn files_are_moved_into_new_folders() {
    let world = World::new("move", quick());
    let mut client = world.client(CHANGE);
    let paths = [world.text("open/a.txt"), world.text("open/b.txt")];
    let arguments = json!({ "paths": paths, "destination": world.text("open/new/deep") });
    let call = client.start("move_files", arguments);
    assert_eq!(world.approval().plan.unwrap().changes.len(), 4);
    // Without the folders they have no place to go.
    for wrong in [vec![3], vec![1, 3], vec![2, 3], vec![2]] {
        assert_eq!(
            world.accept(&wrong).unwrap_err().code,
            ErrorCode::InvalidRequest
        );
    }
    world.accept(&[1, 2, 3]).unwrap();
    assert_eq!(client.finish(call).unwrap()["status"], "done");
    let Operation::Arrange { options, .. } = &lock(&world.others.started)[0].operation else {
        panic!("not moved as one step");
    };
    assert_eq!(options.on_conflict, Some(Resolution::Skip));
    assert!(world.root.join("open/new/deep/a.txt").exists());
    assert!(world.root.join("open/b.txt").exists());
}

#[test]
fn changes_that_cannot_be_made_do_not_reach_the_user() {
    let world = World::new("refused", quick());
    let mut client = world.client(CHANGE);
    let a = world.text("open/a.txt");
    for name in [
        "b.txt",
        "a.txt",
        "bad",
        "end.",
        "nul.txt",
        "x\u{202E}txt.exe",
        "b\u{2800}.txt",
        "b\u{FE0F}.txt",
        "b\u{34F}.txt",
        "b.pdf\u{3000}\u{3000}\u{3000}.exe",
        "b.pdf    .exe",
        "b.txt\u{A0}",
        " b.txt",
    ] {
        let call = client.rename(&a, name);
        assert!(client.finish(call).is_err(), "{name:?}");
        let destination = world.text(&format!("open/{name}/x"));
        let to_move = json!({ "paths": [world.text("open/sub")], "destination": destination });
        if !["b.txt", "a.txt", "bad", " b.txt"].contains(&name) {
            assert!(client.call("move_files", to_move).is_err(), "{name:?}");
        }
    }
    let twice = json!([{ "path": a, "new_name": "x" }, { "path": world.text("open/b.txt"), "new_name": "X" }]);
    assert!(
        client
            .call("rename_files", json!({ "changes": twice }))
            .is_err()
    );
    let nested = json!([{ "path": world.text("open/sub"), "new_name": "x" }, { "path": world.text("open/sub/c.txt"), "new_name": "y" }]);
    assert!(
        client
            .call("rename_files", json!({ "changes": nested }))
            .is_err()
    );
    let itself =
        json!({ "paths": [world.text("open/sub")], "destination": world.text("open/sub/x") });
    assert!(client.call("move_files", itself).is_err());
    assert!(
        client
            .call("delete_files", json!({ "paths": [a] }))
            .is_err()
    );
    world.change(READ, &["open"]).unwrap();
    let call = client.rename(&a, "z.txt");
    assert!(client.finish(call).unwrap_err().contains("only read"));
    assert!(world.approvals().is_empty());
    assert_eq!(world.started(), 0);
}

#[test]
fn files_that_changed_since_are_left_alone() {
    let world = World::new("changed", quick());
    let mut client = world.client(CHANGE);
    let changed = |client: &mut Client, edit: &dyn Fn()| {
        let call = client.rename(&world.text("open/a.txt"), "z.txt");
        let id = world.approval().id;
        edit();
        assert_eq!(world.accept(&[1]).unwrap_err().code, ErrorCode::Changed);
        assert!(client.finish(call).unwrap_err().contains("withdrawn"));
        assert_eq!(world.closed(&id), [McpClosing::Withdrawn]);
    };
    let file = |name: &str| world.root.join("open").join(name);
    // The new name was taken.
    changed(&mut client, &|| fs::write(file("z.txt"), "z").unwrap());
    fs::remove_file(file("z.txt")).unwrap();
    // The folder was excluded, and the event has not arrived yet.
    changed(&mut client, &|| {
        lock(&world.others.excluded).push(world.path("open"))
    });
    lock(&world.others.excluded).clear();
    #[cfg(unix)]
    {
        changed(&mut client, &|| {
            fs::remove_file(file("a.txt")).unwrap();
            std::os::unix::fs::symlink(world.path("secret/key.txt"), file("a.txt")).unwrap();
        });
        fs::remove_file(file("a.txt")).unwrap();
        fs::write(file("a.txt"), "a").unwrap();
    }
    changed(&mut client, &|| fs::remove_file(file("a.txt")).unwrap());
    assert_eq!(world.started(), 0);
}

#[test]
fn a_file_with_other_contents_is_not_the_one_that_was_shown() {
    let world = World::new("contents", quick());
    let mut client = world.client(CHANGE);
    let a = world.root.join("open/a.txt");
    let time = fs::metadata(&a).unwrap().modified().unwrap();
    let write = |path: &PathBuf, text: &str| {
        fs::write(path, text).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    };
    // Another file with the same name, size and time.
    let replace = || {
        let new = world.root.join("open/new");
        write(&new, "open/a.txt");
        fs::rename(&new, &a).unwrap();
    };
    let edits: [&dyn Fn(); 3] = [&replace, &|| write(&a, "longer than before"), &|| {
        fs::write(&a, "longer than before").unwrap()
    }];
    for edit in edits {
        let call = client.rename(&world.text("open/a.txt"), "z.txt");
        world.approval();
        edit();
        assert_eq!(world.accept(&[1]).unwrap_err().code, ErrorCode::Changed);
        assert!(client.finish(call).is_err());
    }
    // What happens inside a folder does not make it another one.
    let call = client.rename(&world.text("open/sub"), "z");
    world.approval();
    fs::write(world.root.join("open/sub/new.txt"), "x").unwrap();
    world.accept(&[1]).unwrap();
    assert!(client.finish(call).is_ok());
}

#[test]
fn a_target_that_leads_elsewhere_now_is_noticed() {
    let world = World::new("target", quick());
    let mut client = world.client(CHANGE);
    let mut ask = |destination: &str, changes: &[u32], edit: &dyn Fn()| {
        let paths = [world.text("open/a.txt")];
        let arguments = json!({ "paths": paths, "destination": world.text(destination) });
        let call = client.start("move_files", arguments);
        world.approval();
        edit();
        assert_eq!(world.accept(changes).unwrap_err().code, ErrorCode::Changed);
        assert!(client.finish(call).is_err());
    };
    ask("open/sub", &[1], &|| {
        fs::rename(world.path("open/sub"), world.path("open/old")).unwrap();
        link(&world.path("secret"), &world.path("open/sub"));
    });
    // Another folder that is allowed is not what the user saw either.
    ask("open/new", &[1, 2], &|| {
        link(&world.path("open/old"), &world.path("open/new"))
    });
    ask("open/later/x", &[1, 2, 3], &|| {
        lock(&world.others.excluded).push(world.path("open/later"));
    });
    assert_eq!(world.started(), 0);
}

#[test]
fn a_file_that_was_carried_away_is_noticed() {
    let world = World::new("carried", quick());
    let mut client = world.client(CHANGE);
    let paths = [world.text("open/sub/c.txt")];
    let arguments = json!({ "paths": paths, "destination": world.text("open/new") });
    client.start("move_files", arguments);
    world.approval();
    // The same file, now in a folder that is not allowed.
    fs::rename(world.path("open/sub"), world.path("secret/sub")).unwrap();
    link(&world.path("secret/sub"), &world.path("open/sub"));
    assert_eq!(world.accept(&[1, 2]).unwrap_err().code, ErrorCode::Changed);
    assert_eq!(world.started(), 0);
}

/// Windows gives long names a second, short one, on most drives.
#[cfg(windows)]
#[test]
fn a_short_name_does_not_lead_into_an_excluded_folder() {
    let world = World::new("short", quick());
    let mut client = world.client(CHANGE);
    fs::create_dir(world.path("open/excluded folder")).unwrap();
    fs::write(world.path("open/excluded folder/x.txt"), "x").unwrap();
    lock(&world.others.excluded).push(world.path("open/excluded folder"));
    for short in ["open/EXCLUD~1", "open/EXCLUD~1/x.txt", "open/EXCLUD~1/new"] {
        assert!(client.read(&world.text(short)).is_err(), "{short}");
    }
    if fs::exists(world.path("open/EXCLUD~1")).unwrap() {
        let paths = [world.text("open/a.txt")];
        for destination in ["open/EXCLUD~1", "open/EXCLUD~1/new"] {
            let arguments = json!({ "paths": paths, "destination": world.text(destination) });
            assert!(
                client.call("move_files", arguments).is_err(),
                "{destination}"
            );
        }
    }
}

#[test]
fn an_excluded_name_is_refused_before_the_user_is_asked() {
    let world = World::new("future", quick());
    let mut client = world.client(CHANGE);
    lock(&world.others.excluded).push(world.path("open/private"));
    let paths = [world.text("open/a.txt")];
    for destination in ["open/private", "open/private/new", "open/PRIVATE"] {
        let arguments = json!({ "paths": paths, "destination": world.text(destination) });
        let message = client.call("move_files", arguments).unwrap_err();
        assert!(message.contains("does not exist or"), "{message}");
    }
    let call = client.rename(&world.text("open/sub"), "private");
    let gone = client.finish(call).unwrap_err();
    fs::create_dir(world.path("open/private")).unwrap();
    let call = client.rename(&world.text("open/sub"), "private");
    assert_eq!(client.finish(call).unwrap_err(), gone);
    assert!(gone.contains("does not exist or"), "{gone}");
}

#[test]
fn a_folder_with_something_excluded_inside_stays() {
    let world = World::new("parent", quick());
    let mut client = world.client(CHANGE);
    fs::create_dir_all(world.path("open/p/q/private")).unwrap();
    let excluded = world.path("open/p/q/private");
    lock(&world.others.excluded).push(excluded.clone());
    for path in ["open/p", "open/p/q"] {
        let call = client.rename(&world.text(path), "z");
        assert!(client.finish(call).is_err(), "{path}");
    }
    lock(&world.others.excluded).clear();
    client.rename(&world.text("open/p"), "z");
    world.approval();
    lock(&world.others.excluded).push(excluded);
    assert_eq!(world.accept(&[1]).unwrap_err().code, ErrorCode::Changed);
    assert_eq!(world.started(), 0);
}

#[test]
fn an_allowed_folder_inside_another_one_stays() {
    let world = World::new("roots", quick());
    let mut client = world.client(CHANGE);
    world.change(CHANGE, &["open", "open/sub"]).unwrap();
    let call = client.rename(&world.text("open/sub"), "z");
    assert!(client.finish(call).unwrap_err().contains("itself"));
}

#[test]
fn only_the_same_entry_can_change_its_case() {
    let world = World::new("case", quick());
    let mut client = world.client(CHANGE);
    let call = client.rename(&world.text("open/a.txt"), "A.txt");
    world.accept(&[1]).unwrap();
    assert_eq!(client.finish(call).unwrap()["status"], "done");
    // A link to the file itself is another entry.
    #[cfg(unix)]
    {
        link("A.txt", &world.path("open/a.txt"));
        let call = client.rename(&world.text("open/A.txt"), "a.txt");
        assert!(client.finish(call).unwrap_err().contains("another item"));
    }
}

#[test]
fn access_that_ends_while_changes_are_prepared_counts() {
    let world = World::new("planning", quick());
    let mut client = world.client(CHANGE);
    world.others.slow.store(true, Ordering::SeqCst);
    let call = client.rename(&world.text("open/a.txt"), "z.txt");
    thread::sleep(Duration::from_millis(150));
    world.change(READ, &["open"]).unwrap();
    world.others.slow.store(false, Ordering::SeqCst);
    assert!(client.finish(call).unwrap_err().contains("withdrawn"));
    assert!(world.approvals().is_empty());
}

#[test]
fn the_outcome_is_only_for_the_application_that_asked() {
    let world = World::new("owner", quick());
    let mut client = world.client(CHANGE);
    let mut other = world.connect("Other");
    let call = other.start("search_files", json!({ "query": "x" }));
    let folders = vec![world.path("open")];
    let access = CHANGE;
    let id = world.approval().id;
    world
        .answer(&id, McpDecision::Connect { access, folders })
        .unwrap();
    other.finish(call).unwrap();
    client.rename(&world.text("open/a.txt"), "z.txt");
    let id = world.approval().id;
    let mut ask = |id: &str| {
        let answer = other.call("get_change_status", json!({ "request_id": id }));
        answer.unwrap_err().replace(id, "N")
    };
    let begun = Instant::now();
    assert_eq!(ask(&id), ask("1"));
    // Waiting for the decision would tell as well.
    assert!(begun.elapsed() < PATIENCE / 4);
}

#[test]
fn less_access_withdraws_what_is_waiting() {
    let world = World::new("less", quick());
    let mut client = world.client(CHANGE);
    let call = client.rename(&world.text("open/a.txt"), "z.txt");
    let id = world.approval().id;
    world.change(READ, &["open"]).unwrap();
    assert!(client.finish(call).unwrap_err().contains("withdrawn"));
    assert_eq!(world.closed(&id), [McpClosing::Withdrawn]);
    assert_eq!(world.accept_late(&id), Err(ErrorCode::NotFound));
    assert_eq!(world.started(), 0);
}

#[test]
fn declined_changes_are_not_made() {
    let world = World::new("no", quick());
    let mut client = world.client(CHANGE);
    let call = client.rename(&world.text("open/a.txt"), "z.txt");
    let id = world.approval().id;
    let folders = vec![world.path("secret")];
    let other = McpDecision::Connect {
        access: CHANGE,
        folders,
    };
    assert_eq!(
        world.answer(&id, other).unwrap_err().code,
        ErrorCode::InvalidRequest
    );
    world.answer(&id, McpDecision::Decline).unwrap();
    assert!(client.finish(call).unwrap_err().contains("declined"));
    let status = client
        .call("get_change_status", json!({ "request_id": id }))
        .unwrap();
    assert_eq!(status["status"], "declined");
    assert_eq!(world.accept_late(&id), Err(ErrorCode::NotFound));
    assert_eq!(world.started(), 0);
}

#[test]
fn a_call_ends_before_the_user_decides_and_the_outcome_can_be_asked_for() {
    let limits = Limits {
        hand_over: Duration::from_millis(300),
        ..quick()
    };
    let world = World::new("later", limits);
    let mut client = world.client(CHANGE);
    let arguments =
        json!({ "changes": [{ "path": world.text("open/a.txt"), "new_name": "z.txt" }] });
    let first = client.call("rename_files", arguments.clone()).unwrap();
    assert_eq!(first["status"], "awaiting_approval");
    let id = first["request_id"].clone();
    // The same again is the same request, also from a new connection.
    drop(client);
    let mut client = world.connect("Tester");
    assert_eq!(
        client.call("rename_files", arguments).unwrap()["request_id"],
        id
    );
    assert_eq!(world.approvals().len(), 1);
    // The outcome is only for the application that asked.
    let status = json!({ "request_id": id });
    assert!(
        world
            .connect("Other")
            .call("get_change_status", status.clone())
            .is_err()
    );
    assert_eq!(world.approvals().len(), 1);
    let waiting = client.call("get_change_status", status.clone()).unwrap();
    assert_eq!(waiting["status"], "awaiting_approval");

    world.others.hold.store(true, Ordering::SeqCst);
    world.accept(&[1]).unwrap();
    let running = client.call("get_change_status", status.clone()).unwrap();
    assert_eq!(running["status"], "running");
    let start = lock(&world.others.started)[0].clone();
    world.others.hold.store(false, Ordering::SeqCst);
    world.others.operate(world.runtime.context(), start);
    let done = client.call("get_change_status", status).unwrap();
    assert_eq!(done["status"], "done");
    let other = json!({ "request_id": "1" });
    assert!(client.call("get_change_status", other).is_err());
}

#[test]
fn changes_nobody_waits_for_are_withdrawn_and_old_ones_expire() {
    let limits = Limits {
        change: Duration::from_millis(1_500),
        hand_over: Duration::from_millis(300),
        ..quick()
    };
    let world = World::new("alone", limits);
    let mut client = world.client(CHANGE);
    let a = world.text("open/a.txt");
    let call = client.rename(&a, "x.txt");
    let id = world.approval().id;
    wire::send(&mut client.writer, &ToApp::Cancel { id: call }).unwrap();
    until("the end", || {
        (world.closed(&id) == [McpClosing::Withdrawn]).then_some(())
    });
    let call = client.rename(&a, "y.txt");
    let id = world.approval().id;
    client.finish(call).unwrap();
    // It was handed over, so the end of the connection does not matter.
    drop(client);
    until("the expiry", || {
        (world.closed(&id) == [McpClosing::Expired]).then_some(())
    });
    assert_eq!(world.accept_late(&id), Err(ErrorCode::NotFound));
    let status = json!({ "request_id": id });
    let status = world
        .connect("Tester")
        .call("get_change_status", status)
        .unwrap();
    assert_eq!(status["status"], "expired");
    assert_eq!(world.started(), 0);
}

#[test]
fn an_application_can_only_have_a_few_requests() {
    let world = World::new("few", quick());
    let mut client = world.client(CHANGE);
    let a = world.text("open/a.txt");
    for name in ["1", "2", "3"] {
        client.rename(&a, name);
    }
    until("three requests", || {
        (world.approvals().len() == 3).then_some(())
    });
    let call = client.rename(&a, "4");
    assert!(client.finish(call).unwrap_err().contains("Too many"));
    drop(client);
    until("the end", || world.approvals().is_empty().then_some(()));
}

#[test]
fn only_one_of_many_answers_counts() {
    let world = World::new("double", quick());
    let mut client = world.client(CHANGE);
    for round in 0..10 {
        let call = client.rename(&world.text("open/a.txt"), "z.txt");
        let id = world.approval().id;
        let answers: Vec<_> = thread::scope(|scope| {
            let threads: Vec<_> = (0..4)
                .map(|_| scope.spawn(|| world.accept_late(&id)))
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect()
        });
        assert_eq!(
            answers.iter().filter(|answer| answer.is_ok()).count(),
            1,
            "{answers:?}"
        );
        assert_eq!(world.started(), round + 1);
        client.finish(call).unwrap();
        fs::rename(world.root.join("open/z.txt"), world.root.join("open/a.txt")).unwrap();
    }
}

// The pipe

#[test]
fn a_connection_that_does_not_keep_to_the_rules_ends() {
    let limits = Limits {
        greeting: Duration::from_millis(200),
        ..quick()
    };
    let world = World::new("rules", limits);
    let ends = |send: &dyn Fn(&mut Writer)| {
        let mut connection = connect(&world.address).unwrap();
        send(&mut connection.writer);
        let mut reader = BufReader::new(connection.reader);
        let (ended, end) = channel();
        thread::spawn(move || {
            while let Ok(Some(_)) = wire::receive::<FromApp>(&mut reader) {}
            let _ = ended.send(());
        });
        assert!(end.recv_timeout(PATIENCE).is_ok());
    };
    let hello = ToApp::Hello { version: VERSION };
    ends(&|_| {});
    ends(&|to| wire::send(to, &json!({ "kind": "bye" })).unwrap());
    ends(&|to| wire::send(to, &ToApp::Cancel { id: 1 }).unwrap());
    ends(&|to| wire::send(to, &ToApp::Hello { version: 99 }).unwrap());
    ends(&|to| {
        wire::send(to, &hello).unwrap();
        wire::send(to, &hello).unwrap();
    });
    ends(&|to| {
        use std::io::Write;
        wire::send(to, &hello).unwrap();
        // The other side may stop to read before the end.
        let _ = to.write_all(&vec![b'x'; wire::LONGEST + 10]);
        let _ = to.write_all(b"\n");
    });
    let mut client = world.connect_from("", "");
    let nameless = client.call("search_files", json!({ "query": "x" }));
    assert!(nameless.unwrap_err().contains("name"));
    let long = json!({ "query": "x".repeat(600 << 10) });
    client.name = "Tester".into();
    assert!(
        client
            .call("search_files", long)
            .unwrap_err()
            .contains("too long")
    );
    assert!(world.approvals().is_empty());
}
