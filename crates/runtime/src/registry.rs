use crate::pool::Lanes;
use crate::resource::{Resource, ResourceHandler, ResourceRequest};
use crate::{CancelToken, Pool, Result, perf};
use gf_contracts::{Command, ErrorCode, ErrorInfo, Event, ItemRef, ListingId, path_from_text};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

/// A part of the application with its own commands. See docs/architecture/modules.md.
pub trait Module: Send + Sync + 'static {
    /// Prefix of the module's command names.
    fn name(&self) -> &'static str;

    fn register(self: Arc<Self>, builder: &mut Builder);

    /// Called once, after every module is registered. Start background work here and return.
    fn start(&self, _context: &Context) {}

    /// A window closed; release what was opened for it. Requests of the window can still run:
    /// see [`Context::window_closed`].
    fn window_closed(&self, _window: WindowId) {}

    /// Called once before the process ends. Finish writes within one second. Ordered requests
    /// that arrived before have been answered, unless they took longer than a second.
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

type Run = Box<dyn Fn(&Context, Value) -> Result<Value> + Send + Sync>;
/// Name and number of the lane in which a request waits.
type Lane = (&'static str, u32);
/// Finds nothing when the parameters do not match the contract.
type FindLane = Box<dyn Fn(&Value) -> Option<Lane> + Send + Sync>;

struct Handler {
    run: Run,
    /// `None` for requests that run at once.
    lane: Option<FindLane>,
}

type Listener = Box<dyn Fn(&Context, &Value) + Send + Sync>;

#[derive(Default)]
pub struct Builder {
    modules: Vec<Arc<dyn Module>>,
    handlers: HashMap<&'static str, Handler>,
    listeners: HashMap<&'static str, Vec<Listener>>,
    listings: Option<Arc<dyn Listings>>,
    resources: HashMap<&'static str, ResourceHandler>,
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

    /// Handlers may block: they run on worker threads, never on the window's thread. Requests
    /// run side by side and may overtake each other, so that a slow one holds up nothing. Use
    /// [`Builder::ordered`] where a later request must not be overtaken by an earlier one.
    pub fn command<C: Command>(
        &mut self,
        handler: impl Fn(&Context, C::Params) -> Result<C::Result> + Send + Sync + 'static,
    ) {
        self.add::<C>(handler, None);
    }

    /// Like [`Builder::command`], but requests of one window that have the same lane run one
    /// after another, in the order in which the interface sent them. A lane is a name, which
    /// commands may share, and a number, such as the listing that is changed; keep it narrow,
    /// because everything in it waits for a slow request. Calls from other modules run at once.
    pub fn ordered<C: Command>(
        &mut self,
        name: &'static str,
        number: impl Fn(&C::Params) -> u32 + Send + Sync + 'static,
        handler: impl Fn(&Context, C::Params) -> Result<C::Result> + Send + Sync + 'static,
    ) {
        self.add::<C>(
            handler,
            Some(Box::new(move |params| {
                let params = serde_json::from_value(params.clone()).ok()?;
                Some((name, number(&params)))
            })),
        );
    }

    fn add<C: Command>(
        &mut self,
        handler: impl Fn(&Context, C::Params) -> Result<C::Result> + Send + Sync + 'static,
        lane: Option<FindLane>,
    ) {
        let run: Run = Box::new(move |context, params| {
            let params = serde_json::from_value(params)
                .map_err(|_| ErrorInfo::new(ErrorCode::InvalidRequest))?;
            let result = handler(context, params)?;
            serde_json::to_value(result).map_err(|_| ErrorInfo::new(ErrorCode::Internal))
        });
        let previous = self.handlers.insert(C::NAME, Handler { run, lane });
        debug_assert!(previous.is_none(), "{} is registered twice", C::NAME);
    }

    /// Answers every `https://<host>/…` address that a page loads, such as the source of a
    /// picture. `host` is one of the reserved names in the contracts.
    ///
    /// The media module registers its host like this:
    ///
    /// ```
    /// use gf_contracts::media::PICTURE_HOST;
    /// use gf_runtime::{Builder, Resource};
    ///
    /// # let mut builder = Builder::new();
    /// builder.resources(PICTURE_HOST, |_context, request| {
    ///     // `/<token>?w=<px>`; tokens are given out with `media.visuals`.
    ///     let Some(token) = request.path.strip_prefix('/') else {
    ///         return Resource::status(404);
    ///     };
    ///     // Between units of work: the window may be gone.
    ///     if request.cancel.is_cancelled() {
    ///         return Resource::status(404);
    ///     }
    ///     let _ = (token, &request.query, &request.range);
    ///     Resource::bytes("image/webp", vec![])
    /// });
    /// ```
    ///
    /// Handlers run on worker threads, as many at once as the computer has processors; the
    /// others wait in the order in which they arrived. WebView2 takes an answer only as a
    /// whole, so there are no streams: answer a `range` in parts of a few megabytes with
    /// status 206, and the player asks for the next one.
    pub fn resources(
        &mut self,
        host: &'static str,
        handler: impl Fn(&Context, &ResourceRequest) -> Resource + Send + Sync + 'static,
    ) {
        let previous = self.resources.insert(host, Box::new(handler));
        debug_assert!(previous.is_none(), "{host} is registered twice");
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
                resources: self.resources,
                windows: Mutex::default(),
                requests: Requests::default(),
                sink,
            }),
            window: WindowId::NONE,
            arrived_ms: perf::now_ms(),
        };
        for module in &self.modules {
            module.start(&context);
        }
        let pool = Pool::new();
        let processors = std::thread::available_parallelism().map_or(4, Into::into);
        Runtime {
            context,
            modules: self.modules,
            waiting: Arc::new(Lanes::new(pool.clone(), 1)),
            loading: Lanes::new(pool.clone(), processors),
            pool,
        }
    }
}

struct Shared {
    handlers: HashMap<&'static str, Handler>,
    listeners: HashMap<&'static str, Vec<Listener>>,
    listings: Option<Arc<dyn Listings>>,
    resources: HashMap<&'static str, ResourceHandler>,
    /// Cancelled when the window closes. Kept after that, because requests of the window can
    /// still run; numbers of windows are never used again.
    windows: Mutex<HashMap<WindowId, CancelToken>>,
    requests: Requests,
    sink: Arc<dyn Sink>,
}

impl Shared {
    fn closed(&self, window: WindowId) -> CancelToken {
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        windows.entry(window).or_default().clone()
    }
}

/// Requests of the windows, whatever they ask for.
#[derive(Default)]
struct Requests {
    /// Those that are waiting or being answered.
    open: AtomicU32,
    /// When the last one was answered, in milliseconds of [`perf::now_ms`].
    last_ms: AtomicU64,
}

/// One request that is counted until this is dropped, however it ends.
struct Counted(Arc<Shared>);

impl Counted {
    fn new(context: &Context) -> Self {
        context.shared.requests.open.fetch_add(1, Ordering::Relaxed);
        Self(context.shared.clone())
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        let requests = &self.0.requests;
        let now = perf::now_ms() as u64;
        requests.last_ms.fetch_max(now, Ordering::Relaxed);
        // Whoever sees that it has ended also sees when.
        requests.open.fetch_sub(1, Ordering::Release);
    }
}

/// Handle for calling other modules and sending events. Cheap to clone. It remembers the
/// window whose request is being handled, so frames and answers go back to that window.
#[derive(Clone)]
pub struct Context {
    shared: Arc<Shared>,
    window: WindowId,
    arrived_ms: f64,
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
            arrived_ms: perf::now_ms(),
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
            window,
            ..self.clone()
        }
    }

    /// Whether this context's window has closed. That is so before [`Module::window_closed`]
    /// is called. A module that keeps something for a window enters it first and asks then:
    /// either the module finds it when the window closes, or the answer here is yes.
    pub fn window_closed(&self) -> bool {
        self.shared.closed(self.window).is_cancelled()
    }

    /// When the request that is being handled arrived, on the clock of [`perf::now_ms`]. It
    /// may have waited since then. Work that began later already has its effect.
    pub fn arrived_ms(&self) -> f64 {
        self.arrived_ms
    }

    fn arrived_now(&self) -> Self {
        Self {
            arrived_ms: perf::now_ms(),
            ..self.clone()
        }
    }

    /// For how long no window has asked for anything, and zero while a request is waiting or
    /// being answered. Calls between modules do not count. Work in the background makes way for
    /// the user with it:
    ///
    /// - Set a limit to how long it waits. A request can take minutes, and an interface that asks
    ///   again and again leaves no time between.
    /// - Run it at a low priority as well. Scrolling, moving the selection and selecting all send
    ///   no request, so this keeps growing meanwhile.
    /// - Do not call this while handling a request. That request counts too, so it is always zero.
    ///
    /// A request ends with its answer. Work that a module continues after that does not count.
    /// Reports of the interface about its own speed do.
    pub fn quiet_for(&self) -> Duration {
        let requests = &self.shared.requests;
        if requests.open.load(Ordering::Acquire) > 0 {
            return Duration::ZERO;
        }
        let last = requests.last_ms.load(Ordering::Relaxed);
        Duration::from_millis((perf::now_ms() as u64).saturating_sub(last))
    }

    /// Calls another module and waits for its answer.
    pub fn call<C: Command>(&self, params: C::Params) -> Result<C::Result> {
        let params =
            serde_json::to_value(params).map_err(|_| ErrorInfo::new(ErrorCode::InvalidRequest))?;
        let result = self.arrived_now().dispatch(C::NAME, params)?;
        serde_json::from_value(result).map_err(|_| ErrorInfo::new(ErrorCode::Internal))
    }

    pub fn path_of(&self, item: &ItemRef) -> Result<PathBuf> {
        match item {
            ItemRef::Path { path } => Ok(path_from_text(path)),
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
        catch_unwind(AssertUnwindSafe(|| (handler.run)(self, params)))
            .unwrap_or_else(|_| Err(ErrorInfo::new(ErrorCode::Internal)))
    }
}

/// What waits for its turn: messages to be read, then ordered requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Turn {
    Reading(WindowId),
    Ordered(WindowId, Lane),
}

pub struct Runtime {
    context: Context,
    modules: Vec<Arc<dyn Module>>,
    pool: Pool,
    waiting: Arc<Lanes<Turn>>,
    loading: Lanes<()>,
}

struct Request {
    id: u64,
    method: String,
    params: Value,
}

/// All that is needed to answer. Reading it skips the other parts, whatever they hold.
#[derive(serde::Deserialize)]
struct RequestId {
    id: u64,
}

impl Request {
    fn read(message: &str) -> Option<Self> {
        let mut message: Value = serde_json::from_str(message).ok()?;
        Some(Self {
            id: message.get("id")?.as_u64()?,
            method: message
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            params: message.get_mut("params").map_or(json!({}), Value::take),
        })
    }

    fn answer(self, context: &Context) -> String {
        let answer = match context.dispatch(&self.method, self.params) {
            Ok(result) => json!({ "id": self.id, "result": result }),
            Err(error) => json!({ "id": self.id, "error": error }),
        };
        if perf::kept() {
            perf::record(gf_contracts::app::PerfMark {
                name: format!("command:{}", self.method),
                at_ms: context.arrived_ms,
                duration_ms: Some(perf::now_ms() - context.arrived_ms),
            });
        }
        answer.to_string()
    }
}

impl Runtime {
    pub fn context(&self) -> &Context {
        &self.context
    }

    /// Takes one message from a window and returns at once: `{ id, method, params }` in,
    /// `{ id, result }` or `{ id, error }` out. Every request that has an id gets exactly one
    /// answer, on a worker thread. Which requests keep their order is said where they are
    /// registered, see [`Builder::command`] and [`Builder::ordered`].
    pub fn receive(
        &self,
        window: WindowId,
        message: String,
        answer: impl FnOnce(String) + Send + 'static,
    ) {
        let context = self.context.for_window(window).arrived_now();
        let counted = Counted::new(&context);
        let (pool, waiting) = (self.pool.clone(), self.waiting.clone());
        // Messages can be long, so they are read here; one at a time to keep their order.
        self.waiting.run(Turn::Reading(window), move || {
            let Some(request) = Request::read(&message) else {
                // Such as text that ends in half of a character. Without an answer, the
                // interface would wait for ever.
                if let Ok(RequestId { id }) = serde_json::from_str(&message) {
                    let error = ErrorInfo::new(ErrorCode::InvalidRequest);
                    answer(json!({ "id": id, "error": error }).to_string());
                }
                return;
            };
            let handler = context.shared.handlers.get(request.method.as_str());
            let lane = handler
                .and_then(|handler| handler.lane.as_ref())
                .and_then(|lane| lane(&request.params));
            let job = move || {
                let _counted = counted;
                answer(request.answer(&context));
            };
            match lane {
                Some(lane) => waiting.run(Turn::Ordered(window, lane), job),
                None => pool.run(job),
            }
        });
    }

    /// Host names that modules answer for.
    pub fn resource_hosts(&self) -> impl Iterator<Item = &'static str> {
        self.context.shared.resources.keys().copied()
    }

    /// Answers a request for an address below one of [`Runtime::resource_hosts`] on a worker
    /// thread. `answer` always runs.
    pub fn load(
        &self,
        window: WindowId,
        address: &str,
        range: Option<String>,
        answer: impl FnOnce(Resource) + Send + 'static,
    ) {
        let context = self.context.for_window(window).arrived_now();
        let counted = Counted::new(&context);
        let cancel = context.shared.closed(window);
        let request = ResourceRequest::read(address, range, cancel);
        self.loading.run((), move || {
            let _counted = counted;
            let found = request.as_ref().and_then(|(host, request)| {
                let handler = context.shared.resources.get(host.as_str())?;
                (!request.cancel.is_cancelled()).then_some((handler, request))
            });
            answer(match found {
                Some((handler, request)) => {
                    catch_unwind(AssertUnwindSafe(|| handler(&context, request)))
                        .unwrap_or_else(|_| Resource::status(500))
                }
                None => Resource::status(404),
            });
        });
    }

    pub fn window_closed(&self, window: WindowId) {
        // Before the modules are told, see `Context::window_closed`.
        self.context.shared.closed(window).cancel();
        for module in &self.modules {
            module.window_closed(window);
        }
    }

    /// Ends the modules. Ordered requests that already arrived, such as a setting changed just
    /// before the window closed, are finished first.
    pub fn stop(&self) {
        self.waiting.wait(Duration::from_secs(1));
        for module in self.modules.iter().rev() {
            module.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::app::{GetInfo, OpenRequested, OpenWindow, OpenWindowParams};
    use gf_contracts::browse::{ListingParams, OpenListing, RefreshListing};
    use gf_contracts::{Empty, ListingId, library::GetTags};
    use std::time::Instant;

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
                    new_tab: true,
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

    fn ask(runtime: &Runtime, message: &str) -> Option<String> {
        let (send, answer) = mpsc::channel();
        runtime.receive(WINDOW, message.to_owned(), move |text| {
            let _ = send.send(text);
        });
        answer.recv_timeout(Duration::from_secs(5)).ok()
    }

    #[test]
    fn a_command_answers_and_its_event_reaches_modules_and_the_interface() {
        let (runtime, seen, sink) = runtime();
        let answer = ask(
            &runtime,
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
            let answer: Value = serde_json::from_str(&ask(&runtime, message).unwrap()).unwrap();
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
        assert!(ask(&runtime, "not json").is_none());
    }

    /// Ends when the last request is no longer counted; the answer arrives a little earlier.
    fn wait_until_answered(context: &Context) {
        let began = Instant::now();
        while context.shared.requests.open.load(Ordering::Acquire) > 0 {
            assert!(began.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
    }

    #[test]
    fn work_in_the_background_can_see_when_the_windows_are_quiet() {
        let (release, wait) = mpsc::channel();
        let runtime = Builder::new()
            .module(Slow {
                ran: Arc::default(),
                release: Mutex::new(wait),
            })
            .build(Arc::new(Recorder::default()));
        let context = runtime.context();
        let pause = Duration::from_millis(30);
        std::thread::sleep(pause);
        assert!(context.quiet_for() >= pause);
        // Calls between modules do not count.
        let params = ListingParams {
            listing: ListingId(1),
        };
        context.call::<RefreshListing>(params).unwrap();
        assert!(context.quiet_for() >= pause);
        // A slow request counts until it is answered.
        let (send, answer) = mpsc::channel();
        let message = json!({ "id": 1, "method": "browse.open", "params": folder() });
        runtime.receive(WINDOW, message.to_string(), move |_| send.send(()).unwrap());
        std::thread::sleep(pause);
        assert_eq!(context.quiet_for(), Duration::ZERO);
        // Also after a quick one has ended meanwhile.
        ask(&runtime, r#"{"id":2,"method":"app.nothing"}"#).unwrap();
        assert_eq!(context.quiet_for(), Duration::ZERO);
        let released = Instant::now();
        release.send(()).unwrap();
        answer.recv_timeout(Duration::from_secs(5)).unwrap();
        wait_until_answered(context);
        // It starts again with the end of the request; both times are cut to milliseconds.
        let quiet = context.quiet_for();
        assert!(quiet <= released.elapsed() + Duration::from_millis(1));
        std::thread::sleep(pause);
        assert!(context.quiet_for() >= pause);
    }

    #[test]
    fn requests_count_while_they_wait_and_while_a_resource_is_read() {
        /// Tells when it begins and ends when it is told to.
        struct Held(mpsc::Sender<()>, Arc<Mutex<mpsc::Receiver<()>>>);
        impl Module for Held {
            fn name(&self) -> &'static str {
                "browse"
            }
            fn register(self: Arc<Self>, builder: &mut Builder) {
                let this = self.clone();
                builder.ordered::<RefreshListing>(
                    "browse.refresh",
                    |_| 0,
                    move |_, _| {
                        this.0.send(()).unwrap();
                        this.1.lock().unwrap().recv().unwrap();
                        Ok(Empty {})
                    },
                );
                builder.resources("picture.example", move |_, _| {
                    self.0.send(()).unwrap();
                    self.1.lock().unwrap().recv().unwrap();
                    Resource::status(200)
                });
            }
        }
        let long = Duration::from_secs(5);
        let (begin, begun) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let runtime = Builder::new()
            .module(Held(begin, Arc::new(Mutex::new(wait))))
            .build(Arc::new(Recorder::default()));
        let context = runtime.context();
        // Others end a little after their answer.
        let wait_until_open = |count| {
            let began = Instant::now();
            while context.shared.requests.open.load(Ordering::Acquire) != count {
                assert!(began.elapsed() < long);
                std::thread::yield_now();
            }
        };

        runtime.load(WINDOW, "https://picture.example/a", None, |_| {});
        begun.recv_timeout(long).unwrap();
        wait_until_open(1);
        assert_eq!(context.quiet_for(), Duration::ZERO);
        release.send(()).unwrap();
        wait_until_answered(context);

        for _ in 0..2 {
            let message =
                json!({ "id": 1, "method": "browse.refresh", "params": { "listing": 1 } });
            runtime.receive(WINDOW, message.to_string(), |_| {});
        }
        begun.recv_timeout(long).unwrap();
        // Messages are read in order, so the second one waits for its turn once a later one is
        // answered.
        let (send, count) = mpsc::channel();
        let counted = context.clone();
        runtime.receive(
            WINDOW,
            r#"{"id":2,"method":"app.nothing"}"#.to_owned(),
            move |_| {
                let open = counted.shared.requests.open.load(Ordering::Acquire);
                send.send(open).unwrap();
            },
        );
        // It counts itself as well.
        assert_eq!(count.recv_timeout(long), Ok(3));
        assert_eq!(context.quiet_for(), Duration::ZERO);
        for _ in 0..2 {
            release.send(()).unwrap();
        }
        wait_until_answered(context);
    }

    #[test]
    fn requests_that_fail_do_not_count_for_ever() {
        let (runtime, ..) = runtime();
        for message in [
            "not json",
            r#"{"id":1,"method":"app.nothing"}"#,
            r#"{"id":1,"method":"app.getInfo","params":{}}"#,
            r#"{"id":1,"method":"app.openWindow","params":{"path":3}}"#,
        ] {
            runtime.receive(WINDOW, message.to_owned(), |_| {});
        }
        runtime.receive(
            WINDOW,
            r#"{"id":1,"method":"app.nothing"}"#.to_owned(),
            |_| panic!("broken window"),
        );
        let (send, answer) = mpsc::channel();
        runtime.load(WINDOW, "https://nobody.localhost/a", None, move |_| {
            send.send(()).unwrap();
        });
        answer.recv_timeout(Duration::from_secs(5)).unwrap();
        wait_until_answered(runtime.context());
    }

    #[test]
    fn a_request_that_cannot_be_read_is_answered_too() {
        let (runtime, seen, _) = runtime();
        // Half of a character outside the basic plane, as cut text can contain it. JSON writes
        // it down, but no text of Rust can hold it.
        let cut = r#"{"id":7,"method":"app.openWindow","params":{"path":"D:\\\ud83d"}}"#;
        let deep = format!(
            r#"{{"params":{}{},"method":"app.openWindow","id":7}}"#,
            "[".repeat(500),
            "]".repeat(500)
        );
        for message in [cut, &deep] {
            let answer: Value = serde_json::from_str(&ask(&runtime, message).unwrap()).unwrap();
            assert_eq!(answer["id"], 7);
            assert_eq!(answer["error"]["code"], "invalidRequest");
        }
        assert!(seen.lock().unwrap().is_empty());
        assert!(ask(&runtime, r#"{"id":7,"method":"app.openWindow""#).is_none());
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

    /// Records refreshes in the order in which they run; opening waits for `release`.
    struct Slow {
        ran: Arc<Mutex<Vec<u32>>>,
        release: Mutex<mpsc::Receiver<()>>,
    }

    impl Module for Slow {
        fn name(&self) -> &'static str {
            "browse"
        }

        fn register(self: Arc<Self>, builder: &mut Builder) {
            let this = self.clone();
            builder.ordered::<RefreshListing>(
                "browse.refresh",
                |params| params.listing.0 % 2,
                move |context, params| {
                    assert!(context.arrived_ms() <= perf::now_ms());
                    this.ran.lock().unwrap().push(params.listing.0);
                    Ok(Empty {})
                },
            );
            builder.command::<OpenListing>(move |_, _| {
                let _ = self.release.lock().unwrap().recv();
                Err(ErrorCode::NotFound.into())
            });
        }
    }

    /// The parameters of `browse.open`.
    fn folder() -> Value {
        let view = json!({
            "sort": "name", "descending": false, "foldersFirst": true, "group": null,
            "showHidden": false, "showProtected": false, "collation": "pinyin",
            "filter": "", "kinds": [], "tags": [],
            "modifiedAfterMs": null, "modifiedBeforeMs": null,
        });
        json!({ "path": "a", "view": view })
    }

    #[test]
    fn ordered_requests_keep_their_order_and_wait_for_no_others() {
        let ran = Arc::new(Mutex::new(vec![]));
        let (release, blocked) = mpsc::channel();
        let runtime = Builder::new()
            .module(Slow {
                ran: ran.clone(),
                release: Mutex::new(blocked),
            })
            .build(Arc::new(Recorder::default()));
        let (send, answers) = mpsc::channel();
        let ask = |method: &str, params: Value| {
            let send = send.clone();
            let message = json!({ "id": 1, "method": method, "params": params });
            runtime.receive(WINDOW, message.to_string(), move |text| {
                let _ = send.send(text);
            });
        };
        ask("browse.open", folder());
        for listing in 0..400 {
            ask("browse.refresh", json!({ "listing": listing }));
        }
        for _ in 0..400 {
            answers.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        let ran = ran.lock().unwrap().clone();
        for lane in 0..2 {
            assert!(ran.iter().copied().filter(|i| i % 2 == lane).is_sorted());
        }
        assert_eq!(ran.len(), 400);
        // Only now the first request ends.
        drop(release);
        let text = answers.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(text.contains("notFound"), "{text}");
    }

    #[test]
    fn requests_that_arrived_are_finished_before_the_modules_stop() {
        struct Stopping(Mutex<Vec<u32>>, Arc<Mutex<Vec<u32>>>);
        impl Module for Stopping {
            fn name(&self) -> &'static str {
                "browse"
            }
            fn register(self: Arc<Self>, builder: &mut Builder) {
                builder.ordered::<RefreshListing>(
                    "browse.refresh",
                    |_| 0,
                    move |_,
                          ListingParams {
                              listing: ListingId(id),
                          }| {
                        std::thread::sleep(Duration::from_millis(5));
                        self.0.lock().unwrap().push(id);
                        Ok(Empty {})
                    },
                );
            }
            fn stop(&self) {
                self.1.lock().unwrap().clone_from(&self.0.lock().unwrap());
            }
        }
        let at_stop = Arc::new(Mutex::new(vec![]));
        let runtime = Builder::new()
            .module(Stopping(Mutex::default(), at_stop.clone()))
            .build(Arc::new(Recorder::default()));
        for listing in 0..5 {
            let message =
                json!({ "id": 1, "method": "browse.refresh", "params": { "listing": listing } });
            runtime.receive(WINDOW, message.to_string(), |_| {});
        }
        runtime.stop();
        assert_eq!(*at_stop.lock().unwrap(), [0, 1, 2, 3, 4]);
    }

    struct Pictures;

    impl Module for Pictures {
        fn name(&self) -> &'static str {
            "media"
        }
        fn register(self: Arc<Self>, builder: &mut Builder) {
            builder.resources("picture.example", |context, request| {
                assert_eq!(context.window(), WINDOW);
                match request.path.as_str() {
                    "/broken" => panic!("broken decoder"),
                    "/long" => {
                        while !request.cancel.is_cancelled() {
                            std::thread::yield_now();
                        }
                        Resource::status(410)
                    }
                    path => Resource::bytes(
                        "text/plain",
                        format!("{path} {} {:?}", request.query, request.range).into_bytes(),
                    ),
                }
            });
        }
    }

    #[test]
    fn an_address_is_answered_by_its_module_and_a_closed_window_cancels() {
        let runtime = Builder::new()
            .module(Pictures)
            .build(Arc::new(Recorder::default()));
        assert!(runtime.resource_hosts().eq(["picture.example"]));
        let (send, answers) = mpsc::channel();
        let load = |address: &str, range: Option<&str>| {
            let send = send.clone();
            runtime.load(WINDOW, address, range.map(Into::into), move |resource| {
                let _ = send.send((resource.status, resource.body));
            });
        };
        let answer = || answers.recv_timeout(Duration::from_secs(5)).unwrap();
        load("https://picture.example/a/b?w=96", Some("bytes=0-"));
        assert_eq!(answer(), (200, b"/a/b w=96 Some(\"bytes=0-\")".to_vec()));
        load("https://picture.example/broken", None);
        assert_eq!(answer().0, 500);
        for address in ["https://other.example/a", "nonsense"] {
            load(address, None);
            assert_eq!(answer().0, 404);
        }
        load("https://picture.example/long", None);
        // The handler may not have begun; then the request ends without it.
        runtime.window_closed(WINDOW);
        assert!([410, 404].contains(&answer().0));
        // Also a request that comes after the window closed.
        load("https://picture.example/a", None);
        assert_eq!(answer().0, 404);
    }

    #[test]
    fn a_window_counts_as_closed_before_the_modules_are_told() {
        struct Told(Mutex<Option<Context>>, Arc<Mutex<Vec<bool>>>);
        impl Module for Told {
            fn name(&self) -> &'static str {
                "browse"
            }
            fn register(self: Arc<Self>, _: &mut Builder) {}
            fn start(&self, context: &Context) {
                *self.0.lock().unwrap() = Some(context.clone());
            }
            fn window_closed(&self, window: WindowId) {
                let context = self.0.lock().unwrap().take().unwrap();
                let closed = context.for_window(window).window_closed();
                self.1.lock().unwrap().push(closed);
            }
        }
        let told = Arc::new(Mutex::new(vec![]));
        let runtime = Builder::new()
            .module(Told(Mutex::default(), told.clone()))
            .build(Arc::new(Recorder::default()));
        let window = runtime.context().for_window(WINDOW);
        assert!(!window.window_closed());
        runtime.window_closed(WINDOW);
        assert_eq!(*told.lock().unwrap(), [true]);
        assert!(window.window_closed());
        assert!(!window.for_window(WindowId(8)).window_closed());
    }
}
