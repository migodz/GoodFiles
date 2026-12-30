use super::*;
use std::io::{BufRead, PipeReader, PipeWriter, pipe};
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;

/// Notes what arrives and answers when a test says so.
#[derive(Default)]
struct Fake {
    open: Mutex<HashMap<u64, Sender<Step>>>,
    calls: Mutex<Vec<Call>>,
    cancelled: Mutex<Vec<u64>>,
}

impl Link for Fake {
    fn open(&self, id: u64, steps: Sender<Step>) {
        self.open.lock().unwrap().insert(id, steps);
    }

    fn call(&self, call: Call) {
        self.calls.lock().unwrap().push(call);
    }

    fn cancel(&self, id: u64) {
        self.cancelled.lock().unwrap().push(id);
        self.open.lock().unwrap().remove(&id);
    }
}

impl Fake {
    fn step(&self, id: u64, step: Step) {
        self.open.lock().unwrap()[&id].send(step).unwrap();
    }

    fn call_after(&self, count: usize) -> Caller {
        for _ in 0..500 {
            if let Some(call) = self.calls.lock().unwrap().get(count) {
                return call.caller.clone();
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("no call arrived");
    }
}

struct Client {
    link: Arc<Fake>,
    to: Option<PipeWriter>,
    from: BufReader<PipeReader>,
    server: Option<JoinHandle<io::Result<()>>>,
}

fn client(beat: Duration) -> Client {
    let (input, to) = pipe().unwrap();
    let (from, output) = pipe().unwrap();
    let link = Arc::new(Fake::default());
    let server = Server {
        shared: Arc::new(Shared {
            link: link.clone(),
            beat,
            output: Mutex::new(Output {
                to: Box::new(output),
                open: HashMap::new(),
                last: 0,
            }),
        }),
        session: None,
    };
    Client {
        link,
        to: Some(to),
        from: BufReader::new(from),
        server: Some(thread::spawn(move || server.serve(input))),
    }
}

impl Client {
    fn new() -> Self {
        client(Duration::from_secs(60))
    }

    fn legacy(version: &str) -> Self {
        let mut client = Self::new();
        client.initialize(version);
        client
    }

    fn initialize(&mut self, version: &str) -> Value {
        let answer = self.ask(json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": version,
                "capabilities": {},
                "clientInfo": { "name": "editor", "title": "Editor", "version": "1.2" }
            }
        }));
        self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        answer
    }

    fn write(&mut self, line: &[u8]) {
        let to = self.to.as_mut().unwrap();
        to.write_all(line).unwrap();
        to.write_all(b"\n").unwrap();
    }

    fn send(&mut self, message: Value) {
        self.write(message.to_string().as_bytes());
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn ask(&mut self, message: Value) -> Value {
        self.send(message);
        self.receive()
    }

    /// Everything that the server still writes until its end.
    fn end(mut self) -> String {
        drop(self.to.take());
        self.server.take().unwrap().join().unwrap().unwrap();
        self.link.open.lock().unwrap().clear();
        let mut rest = String::new();
        self.from.read_to_string(&mut rest).unwrap();
        rest
    }
}

fn meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientInfo": { "name": "agent", "version": "3" },
        "io.modelcontextprotocol/clientCapabilities": {}
    })
}

fn request(id: impl Into<Value>, method: &str, mut params: Value) -> Value {
    params["_meta"] = meta();
    json!({ "jsonrpc": "2.0", "id": id.into(), "method": method, "params": params })
}

fn search(id: impl Into<Value>) -> Value {
    let arguments = json!({ "query": "a" });
    request(
        id,
        "tools/call",
        json!({ "name": "search_files", "arguments": arguments }),
    )
}

fn error(id: impl Into<Value>, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id.into(), "error": { "code": code, "message": message } })
}

fn server_info() -> Value {
    json!({ "io.modelcontextprotocol/serverInfo": {
        "name": "goodfiles", "title": "GoodFiles", "version": env!("CARGO_PKG_VERSION")
    } })
}

#[test]
fn a_modern_application_discovers_lists_and_calls() {
    let mut client = Client::new();
    assert_eq!(
        client.ask(request("discover-1", "server/discover", json!({}))),
        json!({
            "jsonrpc": "2.0",
            "id": "discover-1",
            "result": {
                "resultType": "complete",
                "supportedVersions": ["2026-07-28"],
                "capabilities": { "tools": {} },
                "instructions": tools::INSTRUCTIONS,
                "ttlMs": 3_600_000,
                "cacheScope": "private",
                "_meta": server_info()
            }
        })
    );
    assert_eq!(
        client.ask(request(2, "tools/list", json!({}))),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "result": {
                "resultType": "complete",
                "tools": tools::list(),
                "ttlMs": 3_600_000,
                "cacheScope": "private",
                "_meta": server_info()
            }
        })
    );
    assert!(client.link.calls.lock().unwrap().is_empty());

    client.send(search(3));
    assert_eq!(
        client.link.call_after(0),
        Caller {
            name: "agent".into(),
            title: None,
            version: Some("3".into()),
        }
    );
    client
        .link
        .step(1, Step::Done(json!({ "items": ["发票\u{202E}fdp.exe"] })));
    assert_eq!(
        client.receive(),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "result": {
                "resultType": "complete",
                "content": [{ "type": "text", "text": r#"{"items":["发票\u202efdp.exe"]}"# }],
                "structuredContent": { "items": ["发票\u{202E}fdp.exe"] },
                "isError": false,
                "_meta": server_info()
            }
        })
    );
    assert_eq!(client.end(), "");
}

#[test]
fn every_modern_request_stands_for_itself() {
    let mut client = Client::new();
    let mut other = request(1, "tools/list", json!({}));
    let version = "io.modelcontextprotocol/protocolVersion";
    other["params"]["_meta"][version] = json!("2099-01-01");
    let mut expected = error(1, -32022, "Unsupported protocol version");
    expected["error"]["data"] = json!({ "supported": [MODERN], "requested": "2099-01-01" });
    assert_eq!(client.ask(other), expected);

    let mut without = request(2, "tools/list", json!({}));
    let meta = without["params"]["_meta"].as_object_mut().unwrap();
    meta.remove("io.modelcontextprotocol/clientCapabilities");
    assert_eq!(client.ask(without)["error"]["code"], -32602);

    // An earlier valid request does not count for this one.
    let bare = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" });
    assert_eq!(client.ask(bare)["error"]["code"], -32602);

    // Removed in this revision.
    for method in ["ping", "resources/list"] {
        let expected = error(4, -32601, &format!("Method not found: {method}"));
        assert_eq!(client.ask(request(4, method, json!({}))), expected);
    }

    // The application does not have to tell who it is.
    let mut nameless = search(5);
    let meta = nameless["params"]["_meta"].as_object_mut().unwrap();
    meta.remove("io.modelcontextprotocol/clientInfo");
    client.send(nameless);
    assert_eq!(client.link.call_after(0), Caller::default());
}

#[test]
fn an_earlier_application_initializes_lists_and_calls() {
    for (asked, answered) in LEGACY
        .map(|version| (version, version))
        .into_iter()
        .chain([(MODERN, "2025-11-25"), ("1999-01-01", "2025-11-25")])
    {
        let mut client = Client::new();
        assert_eq!(
            client.initialize(asked),
            json!({
                "jsonrpc": "2.0",
                "id": 0,
                "result": {
                    "protocolVersion": answered,
                    "capabilities": { "tools": {} },
                    "serverInfo": server_info()["io.modelcontextprotocol/serverInfo"],
                    "instructions": tools::INSTRUCTIONS
                }
            })
        );
        let ask = |id, method| json!({ "jsonrpc": "2.0", "id": id, "method": method });
        assert_eq!(
            client.ask(ask(1, "ping")),
            json!({ "jsonrpc": "2.0", "id": 1, "result": {} })
        );
        assert_eq!(
            client.ask(ask(2, "tools/list")),
            json!({ "jsonrpc": "2.0", "id": 2, "result": { "tools": tools::list() } })
        );
        assert_eq!(
            client.ask(ask(3, "server/discover"))["error"]["code"],
            -32601
        );

        client.send(json!({
            "jsonrpc": "2.0",
            "id": "four",
            "method": "tools/call",
            "params": { "name": "search_files", "arguments": { "query": "a" } }
        }));
        assert_eq!(client.link.call_after(0).title.as_deref(), Some("Editor"));
        client.link.step(1, Step::Failed("No access".into()));
        assert_eq!(
            client.receive(),
            json!({
                "jsonrpc": "2.0",
                "id": "four",
                "result": {
                    "content": [{ "type": "text", "text": "No access" }],
                    "isError": true
                }
            })
        );
    }
}

#[test]
fn both_kinds_work_side_by_side() {
    let mut client = Client::legacy("2025-06-18");
    client.send(search(1));
    assert_eq!(client.link.call_after(0).name, "agent");
    client.link.step(1, Step::Done(json!({})));
    assert_eq!(client.receive()["result"]["resultType"], "complete");
}

#[test]
fn what_is_no_message_is_refused() {
    let mut client = Client::new();
    let code = |client: &mut Client, line: &str| {
        client.write(line.as_bytes());
        let answer = client.receive();
        (answer["error"]["code"].clone(), answer.get("id").cloned())
    };
    for (line, expected, id) in [
        ("{", PARSE_ERROR, None),
        ("\u{FEFF}{}", PARSE_ERROR, None),
        ("[]", INVALID_REQUEST, None),
        ("1", INVALID_REQUEST, None),
        ("{}", INVALID_REQUEST, None),
        (
            r#"{"id":1,"method":"ping"}"#,
            INVALID_REQUEST,
            Some(json!(1)),
        ),
        (
            r#"{"jsonrpc":"2.0","id":2}"#,
            INVALID_REQUEST,
            Some(json!(2)),
        ),
        (
            r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
            INVALID_REQUEST,
            None,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#,
            INVALID_REQUEST,
            None,
        ),
        (
            r#"{"jsonrpc":"2.0","id":3,"method":"ping","params":[]}"#,
            INVALID_PARAMS,
            Some(json!(3)),
        ),
        (
            r#"{"jsonrpc":"2.0","id":4,"method":"initialize"}"#,
            INVALID_PARAMS,
            Some(json!(4)),
        ),
    ] {
        assert_eq!(code(&mut client, line), (json!(expected), id), "{line}");
    }
    client.write(&[0xFF, b'{']);
    assert_eq!(client.receive()["error"]["code"], PARSE_ERROR);
    client.write(&vec![b' '; LONGEST + 10]);
    assert_eq!(client.receive()["error"]["code"], INVALID_REQUEST);

    // None of these gets an answer.
    client.write(b"");
    client.write(br#"{"jsonrpc":"2.0","id":9,"result":{}}"#);
    client.write(br#"{"jsonrpc":"2.0","method":"notifications/unknown"}"#);
    client.write(br#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":[]}"#);
    client.write(br#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#);
    client
        .write(br#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":8}}"#);
    client.write(br#"{"jsonrpc":"2.0","id":10,"method":"ping"}"#);
    assert_eq!(client.receive()["id"], 10);
}

#[test]
fn mistakes_in_a_call_do_not_reach_the_application() {
    let mut client = Client::new();
    let mut call = |params| client.ask(request(1, "tools/call", params));
    for params in [
        json!({}),
        json!({ "name": 1 }),
        json!({ "name": "delete_files" }),
        json!({ "name": "search_files", "arguments": [] }),
    ] {
        assert_eq!(call(params)["error"]["code"], INVALID_PARAMS);
    }
    let answer = call(json!({ "name": "search_files" }));
    assert_eq!(answer["result"]["isError"], true);
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("missing field `query`"), "{text}");
    assert!(client.link.calls.lock().unwrap().is_empty());
}

#[test]
fn calls_run_side_by_side() {
    let mut client = Client::new();
    client.send(search(1));
    client.link.call_after(0);
    client.send(search("1"));
    client.link.call_after(1);
    assert_eq!(client.ask(search(1))["error"]["code"], INVALID_REQUEST);

    client.link.step(2, Step::Done(json!({})));
    assert_eq!(client.receive()["id"], "1");
    client.link.step(1, Step::Done(json!({})));
    assert_eq!(client.receive()["id"], 1);

    for id in 0..MOST_CALLS {
        client.send(search(id));
    }
    let answer = client.ask(search("more"));
    assert_eq!(answer["id"], "more");
    assert_eq!(answer["result"]["isError"], true);
}

#[test]
fn nothing_follows_a_cancellation() {
    let mut client = client(Duration::from_millis(5));
    let mut call = search("a");
    call["params"]["_meta"]["progressToken"] = json!("token");
    client.send(call.clone());
    assert_eq!(client.receive()["method"], "notifications/progress");
    client.send(json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": "a", "reason": "changed my mind" }
    }));
    // Progress may have been on its way until the server read the cancellation. The answer to a
    // later request shows that it has.
    client.send(request("b", "tools/list", json!({})));
    while client.receive()["id"] != "b" {}
    assert_eq!(*client.link.cancelled.lock().unwrap(), [1]);

    // The id is free again, and the end of the first call does not answer the second one.
    client.send(call);
    client.link.call_after(1);
    client.link.step(2, Step::Done(json!({ "second": true })));
    let answer = loop {
        let message = client.receive();
        if message.get("id").is_some() {
            break message;
        }
    };
    assert_eq!(answer["result"]["structuredContent"]["second"], true);
    assert_eq!(client.end(), "");
}

#[test]
fn progress_is_reported_when_the_application_wants_it() {
    let mut client = Client::legacy("2025-11-25");
    let call = |id: u32, meta: Value| {
        let arguments = json!({ "query": "a" });
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": "search_files", "arguments": arguments, "_meta": meta }
        })
    };
    client.send(call(1, json!({ "progressToken": 7 })));
    client.link.call_after(0);
    for progress in 1..=2 {
        client
            .link
            .step(1, Step::Waiting("Waiting for approval".into()));
        assert_eq!(
            client.receive(),
            json!({
                "jsonrpc": "2.0",
                "method": "notifications/progress",
                "params": {
                    "progressToken": 7,
                    "progress": progress,
                    "message": "Waiting for approval"
                }
            })
        );
    }
    client.link.step(1, Step::Done(json!({})));
    assert_eq!(client.receive()["id"], 1);

    client.send(call(2, json!({})));
    client.link.call_after(1);
    client
        .link
        .step(2, Step::Waiting("Waiting for approval".into()));
    client.link.step(2, Step::Done(json!({})));
    assert_eq!(client.receive()["id"], 2);

    // The first revision knows no text.
    let mut client = Client::legacy("2024-11-05");
    client.send(call(1, json!({ "progressToken": 7 })));
    client.link.call_after(0);
    client
        .link
        .step(1, Step::Waiting("Waiting for approval".into()));
    assert_eq!(
        client.receive()["params"],
        json!({ "progressToken": 7, "progress": 1 })
    );
}

#[test]
fn the_end_of_the_input_ends_the_server_at_once() {
    let mut client = Client::new();
    client.send(search(1));
    client.link.call_after(0);
    drop(client.to.take());
    client.server.take().unwrap().join().unwrap().unwrap();
}
