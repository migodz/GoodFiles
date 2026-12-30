use crate::{Result, perf};
use gf_contracts::{Command, ErrorCode, ErrorInfo, Event, ItemRef, ListingId};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Weak, mpsc};

/// A part of the application with its own commands. See docs/architecture/modules.md.
pub trait Module: Send + Sync + 'static {
    /// Prefix of the module's command names.
    fn name(&self) -> &'static str;

    fn register(self: Arc<Self>, builder: &mut Builder);

    /// Called once, after every module is registered. Start background work here and return.
    fn start(&self, _context: &Context) {}

    /// A window closed; release what was opened for it.
    fn window_closed(&self, _window: WindowId) {}

    /// Called once before the process ends. Finish writes within one second.
    fn stop(&self) {}
}

/// Knows the open listings. Provided by the browse module.
pub trait Listings: Send + Sync + 'static {
    /// Full path of an entry, exact even when its name is not valid Unicode.
    fn path_of(&self, listing: ListingId, entry: u32) -> Option<PathBuf>;
}

/// One application window. [`WindowId::NONE`] stands for work that no window started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowId(pub u32);

impl WindowId {
    pub const NONE: Self = Self(0);
}

/// Native handle of a window (`HWND`), as a number so that this crate needs no Windows code.
pub type NativeWindow = isize;

pub type WindowTask = Box<dyn FnOnce(NativeWindow) + Send>;

/// The windows, as modules see them. Methods return at once and may be called on any thread.
pub trait Sink: Send + Sync + 'static {
    /// Sends an event to one window, or to all of them.
    fn event(&self, to: Option<WindowId>, name: &'static str, data: Value);
    /// Sends a binary frame, see `gf_contracts::listing`.
    fn frame(&self, to: WindowId, bytes: Vec<u8>);
    /// Runs a task on the thread that owns the window. A task for a window that is gone is
    /// dropped without running.
    fn run(&self, on: WindowId, task: WindowTask);
}

type Handler = Box<dyn Fn(&Context, Value) -> Result<Value> + Send + Sync>;
type Listener = Box<dyn Fn(&Context, &Value) + Send + Sync>;

#[derive(Default)]
pub struct Builder {
    modules: Vec<Arc<dyn Module>>,
    handlers: HashMap<&'static str, Handler>,
    listeners: HashMap<&'static str, Vec<Listener>>,
    listings: Option<Arc<dyn Listings>>,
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

    pub fn listings(&mut self, listings: Arc<dyn Listings>) {
        self.listings = Some(listings);
    }

    pub fn build(self, sink: Arc<dyn Sink>) -> Runtime {
        let context = Context {
            shared: Arc::new(Shared {
                handlers: self.handlers,
                listeners: self.listeners,
                listings: self.listings,
                sink,
            }),
            window: WindowId::NONE,
        };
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
    listings: Option<Arc<dyn Listings>>,
    sink: Arc<dyn Sink>,
}

/// Handle for calling other modules and sending events. Cheap to clone. It remembers the
/// window whose request is being handled, so frames and answers go back to that window.
#[derive(Clone)]
pub struct Context {
    shared: Arc<Shared>,
    window: WindowId,
}

/// Handle that does not keep the runtime alive, for long-lived threads.
#[derive(Clone)]
pub struct WeakContext {
    shared: Weak<Shared>,
    window: WindowId,
}

impl WeakContext {
    pub fn upgrade(&self) -> Option<Context> {
        self.shared.upgrade().map(|shared| Context {
            shared,
            window: self.window,
        })
    }
}

impl Context {
    pub fn downgrade(&self) -> WeakContext {
        WeakContext {
            shared: Arc::downgrade(&self.shared),
            window: self.window,
        }
    }

    pub fn window(&self) -> WindowId {
        self.window
    }

    pub fn for_window(&self, window: WindowId) -> Self {
        Self {
            shared: self.shared.clone(),
            window,
        }
    }

    /// Calls another module and waits for its answer.
    pub fn call<C: Command>(&self, params: C::Params) -> Result<C::Result> {
        let params =
            serde_json::to_value(params).map_err(|_| ErrorInfo::new(ErrorCode::InvalidRequest))?;
        let result = self.dispatch(C::NAME, params)?;
        serde_json::from_value(result).map_err(|_| ErrorInfo::new(ErrorCode::Internal))
    }

    pub fn path_of(&self, item: &ItemRef) -> Result<PathBuf> {
        match item {
            ItemRef::Path { path } => Ok(PathBuf::from(path)),
            ItemRef::Entry { listing, entry } => self
                .shared
                .listings
                .as_ref()
                .and_then(|listings| listings.path_of(*listing, *entry))
                .ok_or_else(|| ErrorCode::NotFound.into()),
        }
    }

    /// Sends an event to every window and to subscribed modules.
    pub fn emit<E: Event>(&self, event: E) {
        self.send(None, event);
    }

    /// Sends an event to this context's window and to subscribed modules.
    pub fn emit_to_window<E: Event>(&self, event: E) {
        self.send(Some(self.window), event);
    }

    fn send<E: Event>(&self, to: Option<WindowId>, event: E) {
        let Ok(data) = serde_json::to_value(event) else {
            return;
        };
        for listener in self.shared.listeners.get(E::NAME).into_iter().flatten() {
            // A failing listener must not stop the others or the sender.
            let _ = catch_unwind(AssertUnwindSafe(|| listener(self, &data)));
        }
        self.shared.sink.event(to, E::NAME, data);
    }

    pub fn send_frame(&self, bytes: Vec<u8>) {
        self.shared.sink.frame(self.window, bytes);
    }

    /// Runs `task` on the window's thread and waits for its result. For Windows functions that
    /// need that thread, such as drag and drop; keep everything else on worker threads.
    /// Fails with `unavailable` when the window is gone.
    pub fn on_window_thread<T: Send + 'static>(
        &self,
        task: impl FnOnce(NativeWindow) -> T + Send + 'static,
    ) -> Result<T> {
        let (done, result) = mpsc::sync_channel(1);
        self.shared.sink.run(
            self.window,
            Box::new(move |window| {
                let _ = done.send(task(window));
            }),
        );
        result
            .recv()
            .map_err(|_| ErrorInfo::new(ErrorCode::Unavailable))
    }

    fn dispatch(&self, name: &str, params: Value) -> Result<Value> {
        let handler = self
            .shared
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

    /// Answers one message from a window: `{ id, method, params }` in, `{ id, result }`
    /// or `{ id, error }` out. Every request that has an id gets exactly one answer.
    pub fn handle(&self, window: WindowId, message: &str) -> Option<String> {
        let mut message: Value = serde_json::from_str(message).ok()?;
        let id = message.get("id")?.as_u64()?;
        let start = perf::now_ms();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let params = message.get_mut("params").map_or(json!({}), Value::take);
        let answer = match self.context.for_window(window).dispatch(&method, params) {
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

    pub fn window_closed(&self, window: WindowId) {
        for module in &self.modules {
            module.window_closed(window);
        }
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

    const WINDOW: WindowId = WindowId(7);

    #[derive(Default)]
    struct Recorder(Mutex<Vec<(Option<WindowId>, &'static str)>>);

    impl Sink for Recorder {
        fn event(&self, to: Option<WindowId>, name: &'static str, _data: Value) {
            self.0.lock().unwrap().push((to, name));
        }
        fn frame(&self, _to: WindowId, _bytes: Vec<u8>) {}
        fn run(&self, on: WindowId, task: WindowTask) {
            if on != WindowId::NONE {
                task(1234);
            }
        }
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
                context.emit_to_window(OpenRequested {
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
            .handle(
                WINDOW,
                r#"{"id":1,"method":"app.openWindow","params":{"path":"D:\\工作"}}"#,
            )
            .unwrap();
        assert_eq!(answer, r#"{"id":1,"result":{}}"#);
        assert_eq!(*seen.lock().unwrap(), ["D:\\工作"]);
        assert_eq!(
            *sink.0.lock().unwrap(),
            [(Some(WINDOW), "app.openRequested")]
        );
    }

    #[test]
    fn every_failure_is_answered_with_a_code() {
        let (runtime, ..) = runtime();
        let code = |message: &str| {
            let answer: Value =
                serde_json::from_str(&runtime.handle(WINDOW, message).unwrap()).unwrap();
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
        assert!(runtime.handle(WINDOW, "not json").is_none());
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

    #[test]
    fn work_for_a_closed_window_fails_instead_of_waiting() {
        let (runtime, ..) = runtime();
        let context = runtime.context();
        let open = context.for_window(WINDOW);
        assert_eq!(open.on_window_thread(|handle| handle).unwrap(), 1234);
        let gone = context.on_window_thread(|handle| handle).unwrap_err();
        assert_eq!(gone.code, ErrorCode::Unavailable);
    }
}
