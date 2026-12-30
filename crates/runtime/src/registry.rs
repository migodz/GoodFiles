use crate::{Result, perf};
use gf_contracts::{Command, ErrorCode, ErrorInfo, Event};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Weak};

/// A part of the application with its own commands. See docs/architecture/modules.md.
pub trait Module: Send + Sync + 'static {
    /// Prefix of the module's command names.
    fn name(&self) -> &'static str;

    fn register(self: Arc<Self>, builder: &mut Builder);

    /// Called once, after every module is registered. Start background work here and return.
    fn start(&self, _context: &Context) {}

    /// Called once before the process ends. Finish writes within one second.
    fn stop(&self) {}
}

/// Receives what the host sends to the interface.
pub trait Sink: Send + Sync + 'static {
    fn event(&self, name: &'static str, data: Value);
    /// A binary frame, see `gf_contracts::listing`.
    fn frame(&self, bytes: Vec<u8>);
}

type Handler = Box<dyn Fn(&Context, Value) -> Result<Value> + Send + Sync>;
type Listener = Box<dyn Fn(&Context, &Value) + Send + Sync>;

#[derive(Default)]
pub struct Builder {
    modules: Vec<Arc<dyn Module>>,
    handlers: HashMap<&'static str, Handler>,
    listeners: HashMap<&'static str, Vec<Listener>>,
}

impl Builder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn module(mut self, module: impl Module) -> Self {
        let module = Arc::new(module);
        module.clone().register(&mut self);
        self.modules.push(module);
        self
    }

    /// Handlers may block: they run on worker threads, never on the window's thread.
    pub fn command<C: Command>(
        &mut self,
        handler: impl Fn(&Context, C::Params) -> Result<C::Result> + Send + Sync + 'static,
    ) {
        let previous = self.handlers.insert(
            C::NAME,
            Box::new(move |context, params| {
                let params = serde_json::from_value(params)
                    .map_err(|_| ErrorInfo::new(ErrorCode::InvalidRequest))?;
                let result = handler(context, params)?;
                serde_json::to_value(result).map_err(|_| ErrorInfo::new(ErrorCode::Internal))
            }),
        );
        debug_assert!(previous.is_none(), "{} is registered twice", C::NAME);
    }

    /// Listeners run on the thread that emits the event; hand long work to another thread.
    pub fn on<E: Event>(&mut self, listener: impl Fn(&Context, E) + Send + Sync + 'static) {
        self.listeners
            .entry(E::NAME)
            .or_default()
            .push(Box::new(move |context, data| {
                if let Ok(event) = serde_json::from_value(data.clone()) {
                    listener(context, event);
                }
            }));
    }

    pub fn build(self, sink: Arc<dyn Sink>) -> Runtime {
        let context = Context(Arc::new(Shared {
            handlers: self.handlers,
            listeners: self.listeners,
            sink,
        }));
        for module in &self.modules {
            module.start(&context);
        }
        Runtime {
            context,
            modules: self.modules,
        }
    }
}

struct Shared {
    handlers: HashMap<&'static str, Handler>,
    listeners: HashMap<&'static str, Vec<Listener>>,
    sink: Arc<dyn Sink>,
}

/// Handle for calling other modules and sending events. Cheap to clone.
#[derive(Clone)]
pub struct Context(Arc<Shared>);

/// Handle that does not keep the runtime alive, for long-lived threads.
#[derive(Clone)]
pub struct WeakContext(Weak<Shared>);

impl WeakContext {
    pub fn upgrade(&self) -> Option<Context> {
        self.0.upgrade().map(Context)
    }
}

impl Context {
    pub fn downgrade(&self) -> WeakContext {
        WeakContext(Arc::downgrade(&self.0))
    }

    /// Calls another module and waits for its answer.
    pub fn call<C: Command>(&self, params: C::Params) -> Result<C::Result> {
        let params =
            serde_json::to_value(params).map_err(|_| ErrorInfo::new(ErrorCode::InvalidRequest))?;
        let result = self.dispatch(C::NAME, params)?;
        serde_json::from_value(result).map_err(|_| ErrorInfo::new(ErrorCode::Internal))
    }

    /// Sends an event to the interface and to subscribed modules.
    pub fn emit<E: Event>(&self, event: E) {
        let Ok(data) = serde_json::to_value(event) else {
            return;
        };
        for listener in self.0.listeners.get(E::NAME).into_iter().flatten() {
            // A failing listener must not stop the others or the sender.
            let _ = catch_unwind(AssertUnwindSafe(|| listener(self, &data)));
        }
        self.0.sink.event(E::NAME, data);
    }

    pub fn send_frame(&self, bytes: Vec<u8>) {
        self.0.sink.frame(bytes);
    }

    fn dispatch(&self, name: &str, params: Value) -> Result<Value> {
        let handler = self
            .0
            .handlers
            .get(name)
            .ok_or_else(|| ErrorInfo::new(ErrorCode::UnknownCommand))?;
        catch_unwind(AssertUnwindSafe(|| handler(self, params)))
            .unwrap_or_else(|_| Err(ErrorInfo::new(ErrorCode::Internal)))
    }
}

pub struct Runtime {
    context: Context,
    modules: Vec<Arc<dyn Module>>,
}

impl Runtime {
    pub fn context(&self) -> &Context {
        &self.context
    }

    /// Answers one message from the interface: `{ id, method, params }` in, `{ id, result }`
    /// or `{ id, error }` out. Every request that has an id gets exactly one answer.
    pub fn handle(&self, message: &str) -> Option<String> {
        let mut message: Value = serde_json::from_str(message).ok()?;
        let id = message.get("id")?.as_u64()?;
        let start = perf::now_ms();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let params = message.get_mut("params").map_or(json!({}), Value::take);
        let answer = match self.context.dispatch(&method, params) {
            Ok(result) => json!({ "id": id, "result": result }),
            Err(error) => json!({ "id": id, "error": error }),
        };
        perf::record(gf_contracts::app::PerfMark {
            name: format!("command:{method}"),
            at_ms: start,
            duration_ms: Some(perf::now_ms() - start),
        });
        Some(answer.to_string())
    }

    pub fn stop(&self) {
        for module in self.modules.iter().rev() {
            module.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::app::{GetInfo, OpenRequested, OpenWindow, OpenWindowParams};
    use gf_contracts::{Empty, library::GetTags};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<&'static str>>);

    impl Sink for Recorder {
        fn event(&self, name: &'static str, _data: Value) {
            self.0.lock().unwrap().push(name);
        }
        fn frame(&self, _bytes: Vec<u8>) {}
    }

    struct Sample {
        seen: Arc<Mutex<Vec<String>>>,
    }

    impl Module for Sample {
        fn name(&self) -> &'static str {
            "app"
        }

        fn register(self: Arc<Self>, builder: &mut Builder) {
            builder.command::<OpenWindow>(|context, params| {
                let path = params.path.ok_or(ErrorCode::NotFound)?;
                context.emit(OpenRequested {
                    path,
                    select: vec![],
                });
                Ok(Empty {})
            });
            builder.command::<GetInfo>(|_, _| panic!("broken module"));
            let seen = self.seen.clone();
            builder.on::<OpenRequested>(move |_, event| seen.lock().unwrap().push(event.path));
        }
    }

    fn runtime() -> (Runtime, Arc<Mutex<Vec<String>>>, Arc<Recorder>) {
        let seen = Arc::new(Mutex::new(vec![]));
        let sink = Arc::new(Recorder::default());
        let runtime = Builder::new()
            .module(Sample { seen: seen.clone() })
            .build(sink.clone());
        (runtime, seen, sink)
    }

    #[test]
    fn a_command_answers_and_its_event_reaches_modules_and_the_interface() {
        let (runtime, seen, sink) = runtime();
        let answer = runtime
            .handle(r#"{"id":1,"method":"app.openWindow","params":{"path":"D:\\工作"}}"#)
            .unwrap();
        assert_eq!(answer, r#"{"id":1,"result":{}}"#);
        assert_eq!(*seen.lock().unwrap(), ["D:\\工作"]);
        assert_eq!(*sink.0.lock().unwrap(), ["app.openRequested"]);
    }

    #[test]
    fn every_failure_is_answered_with_a_code() {
        let (runtime, ..) = runtime();
        let code = |message: &str| {
            let answer: Value = serde_json::from_str(&runtime.handle(message).unwrap()).unwrap();
            answer["error"]["code"].as_str().unwrap().to_owned()
        };
        assert_eq!(code(r#"{"id":1,"method":"app.nothing"}"#), "unknownCommand");
        assert_eq!(
            code(r#"{"id":1,"method":"app.openWindow","params":{"path":3}}"#),
            "invalidRequest"
        );
        assert_eq!(
            code(r#"{"id":1,"method":"app.openWindow","params":{}}"#),
            "notFound"
        );
        assert_eq!(
            code(r#"{"id":1,"method":"app.getInfo","params":{}}"#),
            "internal"
        );
        assert!(runtime.handle("not json").is_none());
    }

    #[test]
    fn modules_call_each_other_through_the_context() {
        let (runtime, seen, _) = runtime();
        let context = runtime.context();
        context
            .call::<OpenWindow>(OpenWindowParams {
                path: Some("C:\\".into()),
            })
            .unwrap();
        assert_eq!(seen.lock().unwrap().len(), 1);
        let missing = context.call::<GetTags>(Empty {}).unwrap_err();
        assert_eq!(missing.code, ErrorCode::UnknownCommand);
    }
}
