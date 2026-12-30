//! MCP over standard input and output: revision 2026-07-28, where every request stands for
//! itself, and the earlier ones, which begin with `initialize`.
//! <https://modelcontextprotocol.io/specification/2026-07-28>

use crate::app::{Call, Link, Step};
use crate::tools;
use crate::wire::{self, Caller, Line, read_line};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::io::{self, BufReader, Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

const MODERN: &str = "2026-07-28";
/// The first one is offered to applications that ask for an unknown revision.
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const INTERNAL_ERROR: i32 = -32603;
const UNSUPPORTED_VERSION: i32 = -32022;

/// Longest message in bytes. Leaves room for what `wire` adds.
const LONGEST: usize = wire::LONGEST - 64 * 1024;
const MOST_CALLS: usize = 32;
/// Some applications give up after a minute without progress.
const BEAT: Duration = Duration::from_secs(10);
const TOOLS_VALID_MS: u32 = 3_600_000;

/// Returns when the input ends. Calls that still run are left to the end of the process.
pub fn serve(
    input: impl Read,
    output: impl Write + Send + 'static,
    link: Arc<dyn Link>,
) -> io::Result<()> {
    Server {
        shared: Arc::new(Shared {
            link,
            beat: BEAT,
            output: Mutex::new(Output {
                to: Box::new(output),
                open: HashMap::new(),
                last: 0,
            }),
        }),
        session: None,
    }
    .serve(input)
}

struct Server {
    shared: Arc<Shared>,
    /// Set by `initialize`.
    session: Option<Session>,
}

#[derive(Clone)]
struct Session {
    version: &'static str,
    caller: Caller,
}

struct Shared {
    link: Arc<dyn Link>,
    beat: Duration,
    output: Mutex<Output>,
}

struct Output {
    to: Box<dyn Write + Send>,
    /// Calls that wait for their answer: id of the request, as JSON, and of the call. What a
    /// call writes is checked against this under the same lock, so nothing follows a
    /// cancellation.
    open: HashMap<String, u64>,
    last: u64,
}

struct Failure {
    code: i32,
    message: String,
    data: Option<Value>,
}

fn failure(code: i32, message: impl Into<String>) -> Failure {
    Failure {
        code,
        message: message.into(),
        data: None,
    }
}

/// How a request is answered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Era {
    Modern,
    Legacy(&'static str),
}

impl Server {
    fn serve(mut self, input: impl Read) -> io::Result<()> {
        let mut from = BufReader::new(input);
        let mut line = Vec::new();
        loop {
            match read_line(&mut from, &mut line, LONGEST)? {
                Line::Whole if line.trim_ascii().is_empty() => {}
                Line::Whole => self.receive(&line)?,
                Line::TooLong => {
                    let problem = failure(INVALID_REQUEST, "The message is too long");
                    self.shared.output().fail(None, problem)?;
                }
                Line::End => return Ok(()),
            }
        }
    }

    fn receive(&mut self, line: &[u8]) -> io::Result<()> {
        let refuse = |id: Option<&Value>, problem| self.shared.output().fail(id, problem);
        let Ok(message) = serde_json::from_slice::<Value>(line) else {
            return refuse(None, failure(PARSE_ERROR, "Parse error"));
        };
        let invalid = || failure(INVALID_REQUEST, "Invalid request");
        let Value::Object(mut message) = message else {
            return refuse(None, invalid());
        };
        let id = message.remove("id");
        let known = id.as_ref().filter(|id| is_id(id));
        let answers = message.contains_key("result") || message.contains_key("error");
        let method = match message.remove("method") {
            Some(Value::String(method)) if message.get("jsonrpc") == Some(&json!("2.0")) => method,
            // This program asks nothing, so an answer has no meaning.
            None if answers => return Ok(()),
            _ => return refuse(known, invalid()),
        };
        let params = match message.remove("params") {
            Some(Value::Object(params)) => params,
            None => Map::new(),
            Some(_) if id.is_none() => return Ok(()),
            Some(_) => return refuse(known, failure(INVALID_PARAMS, "`params` is not an object")),
        };
        match (&id, known) {
            (None, _) => {
                if method == "notifications/cancelled" {
                    self.shared.cancel(params.get("requestId"));
                }
                Ok(())
            }
            (Some(_), None) => refuse(None, invalid()),
            (Some(_), Some(id)) => match self.answer(id, &method, params) {
                Ok(None) => Ok(()),
                Ok(Some(result)) => self.shared.output().answer(id, result),
                Err(problem) => self.shared.output().fail(Some(id), problem),
            },
        }
    }

    /// `None` when the answer follows later.
    fn answer(
        &mut self,
        id: &Value,
        method: &str,
        params: Map<String, Value>,
    ) -> Result<Option<Value>, Failure> {
        if method == "initialize" {
            return self.initialize(&params).map(Some);
        }
        let meta = params.get("_meta").unwrap_or(&Value::Null);
        let (era, caller) = if let Some(version) = meta.get(key("protocolVersion")) {
            (Era::Modern, modern(version, meta)?)
        } else if let Some(session) = &self.session {
            (Era::Legacy(session.version), session.caller.clone())
        } else if method == "ping" {
            // Allowed before `initialize`.
            return Ok(Some(json!({})));
        } else {
            return Err(failure(
                INVALID_PARAMS,
                format!("`_meta` has no {}", key("protocolVersion")),
            ));
        };
        let result = match method {
            "server/discover" if era == Era::Modern => json!({
                "supportedVersions": [MODERN],
                "capabilities": { "tools": {} },
                "instructions": tools::INSTRUCTIONS,
                "ttlMs": TOOLS_VALID_MS,
                "cacheScope": "private",
            }),
            "tools/list" if era == Era::Modern => json!({
                "tools": tools::list(),
                "ttlMs": TOOLS_VALID_MS,
                "cacheScope": "private",
            }),
            "tools/list" => json!({ "tools": tools::list() }),
            "tools/call" => return self.call(id, era, caller, params),
            "ping" if era != Era::Modern => json!({}),
            _ => {
                return Err(failure(
                    METHOD_NOT_FOUND,
                    format!("Method not found: {method}"),
                ));
            }
        };
        Ok(Some(era.result(result)))
    }

    fn initialize(&mut self, params: &Map<String, Value>) -> Result<Value, Failure> {
        let Some(asked) = params.get("protocolVersion").and_then(Value::as_str) else {
            return Err(failure(INVALID_PARAMS, "`protocolVersion` is missing"));
        };
        let version = LEGACY
            .into_iter()
            .find(|version| *version == asked)
            .unwrap_or(LEGACY[0]);
        self.session = Some(Session {
            version,
            caller: caller(params.get("clientInfo")),
        });
        Ok(json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": server(),
            "instructions": tools::INSTRUCTIONS,
        }))
    }

    fn call(
        &self,
        id: &Value,
        era: Era,
        caller: Caller,
        mut params: Map<String, Value>,
    ) -> Result<Option<Value>, Failure> {
        let Some(Value::String(tool)) = params.remove("name") else {
            return Err(failure(INVALID_PARAMS, "`name` is missing"));
        };
        if !tools::NAMES.contains(&tool.as_str()) {
            return Err(failure(INVALID_PARAMS, format!("Unknown tool: {tool}")));
        }
        let arguments = match params.remove("arguments") {
            Some(arguments @ Value::Object(_)) => arguments,
            None | Some(Value::Null) => json!({}),
            Some(_) => return Err(failure(INVALID_PARAMS, "`arguments` is not an object")),
        };
        if let Err(message) = tools::Call::read(&tool, arguments.clone()) {
            return Ok(Some(era.result(failed(&message))));
        }

        let key = id.to_string();
        let number = {
            let mut output = self.shared.output();
            if output.open.contains_key(&key) {
                return Err(failure(INVALID_REQUEST, "The id is already in use"));
            }
            if output.open.len() >= MOST_CALLS {
                let message = "Too many calls at the same time. Wait until some have ended.";
                return Ok(Some(era.result(failed(message))));
            }
            output.last += 1;
            let number = output.last;
            output.open.insert(key.clone(), number);
            number
        };
        let (steps, arriving) = channel();
        self.shared.link.open(number, steps);
        let waiting = Waiting {
            shared: self.shared.clone(),
            id: id.clone(),
            key: key.clone(),
            number,
            era,
            token: params
                .get("_meta")
                .and_then(|meta| meta.get("progressToken"))
                .filter(|token| is_id(token))
                .cloned(),
        };
        let call = Call {
            id: number,
            caller,
            tool,
            arguments,
        };
        let started = thread::Builder::new().spawn(move || waiting.run(call, &arriving));
        if started.is_err() {
            self.shared.link.cancel(number);
            self.shared.output().open.remove(&key);
            return Err(failure(INTERNAL_ERROR, "No thread is available"));
        }
        Ok(None)
    }
}

/// The caller of a request that stands for itself.
fn modern(version: &Value, meta: &Value) -> Result<Caller, Failure> {
    if !meta[key("clientCapabilities")].is_object() {
        let missing = key("clientCapabilities");
        return Err(failure(INVALID_PARAMS, format!("`_meta` has no {missing}")));
    }
    match version.as_str() {
        None => Err(failure(INVALID_PARAMS, "The protocol version is not text")),
        Some(MODERN) => Ok(caller(meta.get(key("clientInfo")))),
        Some(_) => Err(Failure {
            data: Some(json!({ "supported": [MODERN], "requested": version })),
            ..failure(UNSUPPORTED_VERSION, "Unsupported protocol version")
        }),
    }
}

fn caller(info: Option<&Value>) -> Caller {
    let text = |name: &str| {
        let text = info?.get(name)?.as_str()?;
        Some(text.chars().take(200).collect())
    };
    Caller {
        name: text("name").unwrap_or_default(),
        title: text("title"),
        version: text("version"),
    }
}

fn key(name: &str) -> String {
    format!("io.modelcontextprotocol/{name}")
}

fn server() -> Value {
    json!({
        "name": "goodfiles",
        "title": "GoodFiles",
        "version": env!("CARGO_PKG_VERSION"),
    })
}

fn is_id(value: &Value) -> bool {
    value.is_string() || value.is_i64() || value.is_u64()
}

impl Era {
    fn result(self, mut result: Value) -> Value {
        if self == Self::Modern {
            result["resultType"] = json!("complete");
            result["_meta"] = json!({ key("serverInfo"): server() });
        }
        result
    }
}

fn failed(message: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": visible(message) }], "isError": true })
}

fn done(result: Value) -> Value {
    json!({
        "content": [{ "type": "text", "text": visible(&result.to_string()) }],
        "structuredContent": result,
        "isError": false,
    })
}

/// A name can contain characters that change the order of the text around them or that nobody
/// sees. Written as in JSON, a model and a person see that they are there.
fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{61C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}' => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}

impl Shared {
    fn output(&self) -> MutexGuard<'_, Output> {
        self.output.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn cancel(&self, id: Option<&Value>) {
        let number = id.and_then(|id| self.output().open.remove(&id.to_string()));
        if let Some(number) = number {
            self.link.cancel(number);
        }
    }
}

impl Output {
    fn answer(&mut self, id: &Value, result: Value) -> io::Result<()> {
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    fn fail(&mut self, id: Option<&Value>, problem: Failure) -> io::Result<()> {
        let mut error = json!({ "code": problem.code, "message": problem.message });
        if let Some(data) = problem.data {
            error["data"] = data;
        }
        let mut message = json!({ "jsonrpc": "2.0", "error": error });
        if let Some(id) = id {
            message["id"] = id.clone();
        }
        self.write(&message)
    }

    fn write(&mut self, message: &Value) -> io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.to.write_all(&line)?;
        self.to.flush()
    }
}

/// A call on its way.
struct Waiting {
    shared: Arc<Shared>,
    id: Value,
    key: String,
    number: u64,
    era: Era,
    token: Option<Value>,
}

impl Waiting {
    fn run(self, call: Call, arriving: &Receiver<Step>) {
        self.shared.link.call(call);
        let mut message = "Waiting for GoodFiles".to_owned();
        let mut progress = 0_u32;
        let result = loop {
            match arriving.recv_timeout(self.shared.beat) {
                Ok(Step::Done(result)) => break done(result),
                Ok(Step::Failed(message)) => break failed(&message),
                // Also after a cancellation; then the answer is not written.
                Err(RecvTimeoutError::Disconnected) => break failed("GoodFiles did not answer."),
                Ok(Step::Waiting(now)) => message = visible(&now),
                Err(RecvTimeoutError::Timeout) => {}
            }
            progress += 1;
            self.report(progress, &message);
        };
        let mut output = self.shared.output();
        if output.open.get(&self.key) == Some(&self.number) {
            output.open.remove(&self.key);
            // When the application is gone, the input ends too.
            let _ = output.answer(&self.id, self.era.result(result));
        }
    }

    fn report(&self, progress: u32, message: &str) {
        let Some(token) = &self.token else { return };
        let mut params = json!({ "progressToken": token, "progress": progress });
        // The first revision has no text.
        if self.era != Era::Legacy("2024-11-05") {
            params["message"] = json!(message);
        }
        let mut output = self.shared.output();
        if output.open.get(&self.key) == Some(&self.number) {
            let _ = output.write(&json!({
                "jsonrpc": "2.0",
                "method": "notifications/progress",
                "params": params,
            }));
        }
    }
}

#[cfg(test)]
mod tests;
