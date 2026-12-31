use super::*;
use std::io::{BufRead, PipeReader, PipeWriter, pipe};
use std::sync::Weak;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;

/// Notes what arrives and answers when a test says so.
#[derive(Default)]
struct Fake {
    open: Mutex<HashMap<u64, Sender<Step>>>,
    calls: Mutex<Vec<Call>>,
    cancelled: Mutex<Vec<u64>>,
    /// Calls do not return, as when the application takes its time to start.
    stuck: Mutex<()>,
}

impl Link for Fake {
    fn open(&self, id: u64, steps: Sender<Step>) {
        self.open.lock().unwrap().insert(id, steps);
    }

    fn call(&self, call: Call) {
        self.calls.lock().unwrap().push(call);
        drop(self.stuck.lock().unwrap());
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
    /// Would keep the output open otherwise.
    shared: Weak<Shared>,
    to: Option<PipeWriter>,
    from: BufReader<PipeReader>,
    server: Option<JoinHandle<io::Result<()>>>,
}

fn client(beat: Duration) -> Client {
    let (input, to) = pipe().unwrap();
    let (from, output) = pipe().unwrap();
    let link = Arc::new(Fake::default());
    let shared = Arc::new(Shared {
        link: link.clone(),
        beat,
        output: Mutex::new(Output::new(output)),
    });
    let weak = Arc::downgrade(&shared);
    let server = Server {
        shared,
        session: None,
    };
    Client {
        link,
        shared: weak,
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

fn cancel(id: &str) -> Value {
    let params = json!({ "requestId": id, "reason": "changed my mind" });
    json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": params })
}

#[test]
fn nothing_follows_a_cancellation() {
    let mut client = client(Duration::from_millis(5));
    let mut call = search("a");
    call["params"]["_meta"]["progressToken"] = json!("token");
    client.send(call);
    assert_eq!(client.receive()["method"], "notifications/progress");
    client.send(cancel("a"));
    // Progress may have been on its way until the server read the cancellation, which it has
    // when it answers a later request.
    client.send(request("b", "tools/list", json!({})));
    loop {
        let message = client.receive();
        assert_ne!(message["id"], "a");
        if message["id"] == "b" {
            break;
        }
    }
    assert_eq!(*client.link.cancelled.lock().unwrap(), [1]);
    // The output ends only after the thread of the call, so a late answer would be in it.
    assert_eq!(client.end(), "");
}

#[test]
fn the_id_of_a_cancelled_call_is_free_again() {
    let mut client = Client::new();
    client.send(search("a"));
    client.link.call_after(0);
    client.send(cancel("a"));
    client.send(search("a"));
    client.link.call_after(1);
    client.link.step(2, Step::Done(json!({ "second": true })));
    let answer = client.receive();
    assert_eq!(answer["result"]["structuredContent"]["second"], true);
    assert_eq!(client.end(), "");
}

#[test]
fn a_cancelled_call_keeps_its_place_until_its_thread_has_ended() {
    let mut client = Client::new();
    let link = client.link.clone();
    let stuck = link.stuck.lock().unwrap();
    let ids: Vec<_> = (0..MOST_CALLS).map(|id| id.to_string()).collect();
    for id in &ids {
        client.send(search(id.as_str()));
        client.send(cancel(id));
    }
    // Each further one is refused at once.
    for _ in 0..3 {
        client.send(search("more"));
        let answer = client.ask(request("list", "tools/list", json!({})));
        assert_eq!(answer["id"], "more");
        assert_eq!(answer["result"]["isError"], true);
        assert_eq!(client.receive()["id"], "list");
    }
    link.call_after(MOST_CALLS - 1);
    assert_eq!(link.calls.lock().unwrap().len(), MOST_CALLS);
    drop(stuck);
    // Nothing answers the cancelled ones, and their places are free again.
    for _ in 0..500 {
        client.send(search("again"));
        client.send(cancel("again"));
        if client.ask(request("list", "tools/list", json!({})))["id"] == "list" {
            return;
        }
        assert_eq!(client.receive()["id"], "list");
        thread::sleep(Duration::from_millis(10));
    }
    panic!("the places stay taken");
}

/// <https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/subscriptions>
#[test]
fn a_subscription_is_acknowledged_without_any_notification() {
    let mut client = Client::new();
    let listen = |id: &str, notifications: Value| {
        let params = json!({ "notifications": notifications });
        request(id, "subscriptions/listen", params)
    };
    let acknowledged = |id: &str| {
        json!({
            "jsonrpc": "2.0",
            "method": "notifications/subscriptions/acknowledged",
            "params": {
                "_meta": { "io.modelcontextprotocol/subscriptionId": id },
                "notifications": {}
            }
        })
    };
    let all = json!({ "toolsListChanged": true, "resourceSubscriptions": ["file:///a"] });
    assert_eq!(client.ask(listen("s", all)), acknowledged("s"));
    assert_eq!(client.ask(listen("t", json!({}))), acknowledged("t"));
    // It stays open: its id is taken until it is cancelled, which has no answer.
    for other in [listen("s", json!({})), search("s")] {
        assert_eq!(client.ask(other)["error"]["code"], INVALID_REQUEST);
    }
    client.send(cancel("s"));
    assert_eq!(client.ask(listen("s", json!({}))), acknowledged("s"));

    let answer = client.ask(listen("u", json!([])));
    assert_eq!(answer["error"]["code"], INVALID_PARAMS);
    for id in 2..MOST_SUBSCRIPTIONS {
        let id = id.to_string();
        assert_eq!(client.ask(listen(&id, json!({}))), acknowledged(&id));
    }
    let answer = client.ask(listen("more", json!({})));
    assert_eq!(answer["error"]["code"], INTERNAL_ERROR);
    // They take no place of a call.
    client.send(search("call"));
    client.link.call_after(0);
    client.link.step(1, Step::Done(json!({})));
    assert_eq!(client.receive()["id"], "call");
    assert_eq!(client.end(), "");

    // Earlier revisions do not have it.
    let mut client = Client::legacy("2025-11-25");
    let earlier = json!({ "jsonrpc": "2.0", "id": 1, "method": "subscriptions/listen" });
    assert_eq!(client.ask(earlier)["error"]["code"], METHOD_NOT_FOUND);
}

#[test]
fn a_batch_is_answered_as_a_whole() {
    let mut client = Client::legacy(WITH_BATCHES);
    let ask = |id: u32, method: &str| json!({ "jsonrpc": "2.0", "id": id, "method": method });
    let call = |id: &str| {
        let params = json!({ "name": "search_files", "arguments": { "query": "a" } });
        json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params })
    };
    let ids = |answer: &Value| -> Vec<Value> {
        let answers = answer.as_array().unwrap().iter();
        answers.map(|answer| answer["id"].clone()).collect()
    };

    let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    client.send(json!([
        call("a"),
        note,
        ask(1, "ping"),
        call("b"),
        7,
        ask(2, "none")
    ]));
    client.link.call_after(1);
    // A call outside of the batch does not wait for it.
    assert_eq!(client.ask(ask(3, "ping"))["id"], 3);
    let number = |id: u64| client.link.open.lock().unwrap().contains_key(&id);
    // The batch itself has the first number.
    assert!(number(2) && number(3));
    client.link.step(3, Step::Done(json!({ "b": true })));
    client.link.step(2, Step::Failed("No".into()));
    let answer = client.receive();
    let mut found = ids(&answer);
    found.sort_by_key(Value::to_string);
    assert_eq!(
        found,
        [json!("a"), json!("b"), json!(1), json!(2), Value::Null]
    );
    let answers = answer.as_array().unwrap();
    assert_eq!(answers[1]["error"]["code"], INVALID_REQUEST);
    assert_eq!(answers[2]["error"]["code"], METHOD_NOT_FOUND);

    // A cancelled call has no answer; the others do not wait for it.
    client.send(json!([call("a"), ask(4, "ping")]));
    client.link.call_after(2);
    client.send(cancel("a"));
    assert_eq!(ids(&client.receive()), [4]);
    // Nothing is left to answer.
    client.send(json!([call("a"), cancel("a")]));
    client.send(json!([note]));

    assert_eq!(client.ask(json!([]))["error"]["code"], INVALID_REQUEST);
    let many = vec![ask(5, "ping"); LARGEST_BATCH + 1];
    assert_eq!(client.ask(json!(many))["error"]["code"], INVALID_REQUEST);
    let mut first = ask(6, "initialize");
    first["params"] = json!({ "protocolVersion": "2025-11-25" });
    let answer = client.ask(json!([first]));
    assert_eq!(answer[0]["error"]["code"], INVALID_REQUEST);
    assert_eq!(client.ask(json!([ask(7, "ping")]))[0]["result"], json!({}));

    // The limit for calls counts all of them, also cancelled ones that have not ended yet.
    for _ in 0..500 {
        if client.shared.upgrade().unwrap().output().threads == 0 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let calls: Vec<_> = (0..=MOST_CALLS).map(|id| call(&id.to_string())).collect();
    client.send(json!(calls));
    client.send(json!(
        calls
            .iter()
            .map(|call| cancel(call["id"].as_str().unwrap()))
            .collect::<Vec<_>>()
    ));
    let answer = client.receive();
    assert_eq!(ids(&answer), [MOST_CALLS.to_string()]);
    assert_eq!(answer[0]["result"]["isError"], true);
    assert_eq!(client.end(), "");
}

#[test]
fn only_one_revision_has_batches() {
    let batch = json!([{ "jsonrpc": "2.0", "id": 1, "method": "ping" }]);
    assert_eq!(
        Client::new().ask(batch.clone())["error"]["code"],
        INVALID_REQUEST
    );
    for version in LEGACY
        .into_iter()
        .filter(|version| *version != WITH_BATCHES)
    {
        let answer = Client::legacy(version).ask(batch.clone());
        assert_eq!(answer["error"]["code"], INVALID_REQUEST);
    }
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
