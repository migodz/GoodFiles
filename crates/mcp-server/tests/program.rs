//! The real program between a pretended MCP application and a pretended GoodFiles.

#![allow(clippy::unwrap_used)]

use gf_mcp_server::pipe::{Address, Listener};
use gf_mcp_server::wire::{self, FromApp, ToApp, VERSION};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// A data folder of its own, and with it an address of its own.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("gf-mcp-program-{name}-{}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }
}

struct Program {
    child: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
}

impl Program {
    fn start(data: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_goodfiles-mcp"))
            .env("GOODFILES_DATA", data)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            to: child.stdin.take(),
            from: BufReader::new(child.stdout.take().unwrap()),
            child,
        }
    }

    fn send(&mut self, id: u32, method: &str, mut params: Value) {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": { "name": "agent", "version": "1" },
            "io.modelcontextprotocol/clientCapabilities": {}
        });
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        writeln!(self.to.as_mut().unwrap(), "{message}").unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn search(&mut self, id: u32) {
        let arguments = json!({ "query": "发票" });
        self.send(
            id,
            "tools/call",
            json!({ "name": "search_files", "arguments": arguments }),
        );
    }

    fn end(mut self) {
        drop(self.to.take());
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn listing_tools_touches_nothing_and_a_call_explains_what_is_turned_off() {
    let data = Folder::new("off");
    let mut program = Program::start(&data.0);
    program.send(1, "server/discover", json!({}));
    assert_eq!(
        program.receive()["result"]["supportedVersions"],
        json!(["2026-07-28"])
    );
    program.send(2, "tools/list", json!({}));
    assert_eq!(
        program.receive()["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        5
    );

    program.search(3);
    let answer = program.receive();
    assert_eq!(answer["result"]["isError"], true);
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("turned off"), "{text}");
    program.end();
    assert!(!data.0.exists());
}

#[test]
fn a_call_reaches_the_application_and_the_end_withdraws_it() {
    let data = Folder::new("on");
    let listener = Listener::new(&Address::of(Some(data.0.as_os_str())).unwrap()).unwrap();
    let mut program = Program::start(&data.0);
    program.search(1);

    let connection = listener.accept().unwrap().unwrap();
    if cfg!(windows) {
        assert_eq!(connection.peer.process, program.child.id());
        let own = std::env::current_exe().unwrap();
        let parent = connection.peer.started_by.unwrap();
        assert_eq!(parent.file_name(), own.file_name());
    }
    let mut from = BufReader::new(connection.reader);
    let mut to = connection.writer;
    let mut receive = || wire::receive::<ToApp>(&mut from).unwrap();
    assert_eq!(receive(), Some(ToApp::Hello { version: VERSION }));
    wire::send(&mut to, &FromApp::Ready { version: VERSION }).unwrap();
    let Some(ToApp::Call {
        id,
        caller,
        arguments,
        ..
    }) = receive()
    else {
        panic!("no call");
    };
    assert_eq!(caller.name, "agent");
    assert_eq!(arguments, json!({ "query": "发票" }));
    let result = json!({ "items": [r"D:\发票.pdf"] });
    wire::send(
        &mut to,
        &FromApp::Done {
            id,
            result: result.clone(),
        },
    )
    .unwrap();
    assert_eq!(program.receive()["result"]["structuredContent"], result);

    program.search(2);
    assert!(matches!(receive(), Some(ToApp::Call { .. })));
    program.end();
    assert_eq!(receive(), None);
}
