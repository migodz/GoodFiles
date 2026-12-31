//! One WebView2 per window, all from one environment.

use crate::colors;
use gf_runtime::{Resource, data_folder, perf};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoTaskMemPWSTR, CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, ProcessFailedEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{E_FAIL, E_POINTER, HWND, RECT};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{BOOL, Error, HSTRING, Interface, PCWSTR, PWSTR, Result, w};

/// Reserved name (RFC 6761): it never resolves, so nothing outside can answer for it.
const HOST: &str = "app.goodfiles.example";

/// Where the interface is loaded from.
pub enum Pages {
    /// Built files in a folder.
    Folder(PathBuf),
    /// Development server.
    Address(String),
}

impl Pages {
    pub fn find(address: Option<String>) -> Self {
        if let Some(address) = address {
            return Self::Address(address);
        }
        let installed = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.join("ui")))
            .unwrap_or_else(|| "ui".into());
        #[cfg(debug_assertions)]
        if !installed.is_dir() {
            // Development builds run from the repository. WebView2 opens no file whose path
            // contains `..`, so the parent folders are resolved here.
            let mut folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            folder.pop();
            folder.pop();
            return Self::Folder(folder.join("ui").join("app").join("dist"));
        }
        Self::Folder(installed)
    }

    fn address(&self) -> String {
        match self {
            Self::Folder(_) => format!("https://{HOST}/index.html"),
            Self::Address(address) => address.clone(),
        }
    }

    /// Whether the window may show this address. Everything else is refused, so page content
    /// can never replace the interface.
    fn allows(&self, uri: &str) -> bool {
        let origin = match self {
            Self::Folder(_) => format!("https://{HOST}"),
            Self::Address(address) => {
                let end = address
                    .match_indices('/')
                    .nth(2)
                    .map_or(address.len(), |(at, _)| at);
                address[..end].to_owned()
            }
        };
        uri.strip_prefix(&origin)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
    }
}

pub type Environment = ICoreWebView2Environment;

/// Starts the browser process. `done` runs on this thread, from the message loop.
pub fn start_environment(done: impl FnOnce(Result<Environment>) + 'static) -> Result<()> {
    let options = CoreWebView2EnvironmentOptions::default();
    // For tests and measurements. WebView2 has a variable of its own for this, but ignores it
    // in processes that run as administrator, as on build servers.
    if let Ok(arguments) = std::env::var("GOODFILES_BROWSER_ARGUMENTS") {
        // SAFETY: nothing else refers to the options yet.
        unsafe { options.set_additional_browser_arguments(arguments) };
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let folder = HSTRING::from(data_folder().join("WebView2").as_os_str());
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |code, environment| {
            perf::mark("webview:environment");
            done(code.and_then(|()| environment.ok_or_else(|| E_POINTER.into())));
            Ok(())
        },
    ));
    // SAFETY: all arguments live until the call returns; COM keeps what it needs.
    unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, &options, &handler) }
}

pub struct WebView {
    environment: Environment,
    controller: ICoreWebView2Controller,
    core: ICoreWebView2,
    page_start_ms: Cell<f64>,
    /// The interface has loaded since the view began, or began again.
    loaded: Rc<Cell<bool>>,
    /// Requests that wait for a module's answer.
    loading: Rc<RefCell<HashMap<u32, Loading>>>,
}

type Loading = (
    ICoreWebView2WebResourceRequestedEventArgs,
    ICoreWebView2Deferral,
);

/// A request for an address that a module answers.
pub struct ResourceQuestion {
    pub number: u32,
    pub address: String,
    pub range: Option<String>,
}

/// What can happen to the processes of WebView2 and does not repair itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crash {
    /// The process of the page has ended; the view shows nothing.
    Page,
    /// It does not react. Reported every few seconds for as long as that is so.
    Stuck,
    /// The browser process has ended, and all views with it.
    Browser,
}

impl Crash {
    /// `None` when WebView2 starts what has ended again by itself.
    fn of(kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> Option<Self> {
        match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => Some(Self::Browser),
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => Some(Self::Page),
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => Some(Self::Stuck),
            _ => None,
        }
    }
}

/// `None` for a process that still runs, and with a WebView2 that does not say.
fn exit_code(event: &ICoreWebView2ProcessFailedEventArgs) -> Option<u32> {
    let mut code = 0;
    let event = event.cast::<ICoreWebView2ProcessFailedEventArgs2>().ok()?;
    // SAFETY: the event is live during its handler; `code` outlives the call.
    unsafe { event.ExitCode(&mut code) }.ok()?;
    // `STILL_ACTIVE`
    (code != 259).then_some(code as u32)
}

/// What a page tells its window.
pub trait Listener: 'static {
    fn message(&self, json: String);
    /// A page begins to load, the first one or the same one again.
    fn loading(&self);
    /// The contents are in place; the scripts run next.
    fn loaded(&self);
    /// The interface cannot be shown.
    fn failed(&self, error: Error);
    /// A process behind the page has ended, with this code, or does not react.
    fn crashed(&self, crash: Crash, code: Option<u32>);
    /// To be answered with [`WebView::answer`], also when there is no such resource.
    fn resource(&self, question: ResourceQuestion);
}

impl WebView {
    /// Creates the view inside `window`. `done` runs on this thread, from the message loop.
    pub fn create(
        environment: &Environment,
        window: HWND,
        done: impl FnOnce(Result<Self>) + 'static,
    ) -> Result<()> {
        let kept = environment.clone();
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |code, controller| {
                perf::mark("webview:controller");
                done(code.and_then(|()| {
                    let controller = controller.ok_or(E_POINTER)?;
                    // SAFETY: plain COM call on a live controller.
                    let core = unsafe { controller.CoreWebView2() }?;
                    Ok(Self {
                        environment: kept,
                        controller,
                        core,
                        page_start_ms: Cell::new(0.0),
                        loaded: Rc::default(),
                        loading: Rc::default(),
                    })
                }));
                Ok(())
            },
        ));
        // SAFETY: called on the thread that owns `window`.
        unsafe { environment.CreateCoreWebView2Controller(window, &handler) }
    }

    /// Applies settings, connects the listener and loads the interface. The listener is asked
    /// for everything below the names in `hosts`.
    pub fn load(
        &self,
        pages: &Rc<Pages>,
        folder: Option<&str>,
        dark: bool,
        hosts: impl Iterator<Item = &'static str>,
        listener: impl Listener,
    ) -> Result<()> {
        self.configure(dark)?;
        let listener = Rc::new(listener);
        self.connect_resources(hosts, listener.clone())?;
        let mut token = 0;

        let allowed = pages.clone();
        let begins = listener.clone();
        // The one that loads the interface. After a crash there may be others for error pages.
        let current = Rc::new(Cell::new(0));
        let started = current.clone();
        let navigation = NavigationStartingEventHandler::create(Box::new(move |_, event| {
            if let Some(event) = event {
                let mut uri = PWSTR::null();
                // SAFETY: the event is live during its handler, and `uri` is ours to free.
                unsafe { event.Uri(&mut uri) }?;
                if !allowed.allows(&take_pwstr(uri)) {
                    // SAFETY: as above.
                    unsafe { event.SetCancel(true) }?;
                } else {
                    let mut number = 0;
                    // SAFETY: as above; the number outlives the call.
                    unsafe { event.NavigationId(&mut number) }?;
                    started.set(number);
                    begins.loading();
                }
            }
            Ok(())
        }));
        let loaded = self.loaded.clone();
        let outcome = listener.clone();
        let completed = NavigationCompletedEventHandler::create(Box::new(move |_, event| {
            let Some(event) = event else { return Ok(()) };
            let mut success = BOOL::default();
            let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
            let mut number = 0;
            // SAFETY: the event is live during its handler, and the values outlive the calls.
            unsafe {
                event.IsSuccess(&mut success)?;
                event.WebErrorStatus(&mut status)?;
                event.NavigationId(&mut number)?;
            }
            if number != current.get() {
                return Ok(());
            }
            // Later failures leave the interface as it is.
            if success.as_bool() {
                loaded.set(true);
                outcome.loaded();
            } else if !loaded.get() {
                let text = format!("The interface cannot be loaded (status {}).", status.0);
                outcome.failed(Error::new(E_FAIL, text));
            }
            Ok(())
        }));
        let popup = NewWindowRequestedEventHandler::create(Box::new(|_, event| {
            // Handled without a window: the interface never opens browser windows.
            // SAFETY: the event is live during its handler.
            event.map_or(Ok(()), |event| unsafe { event.SetHandled(true) })
        }));
        let watcher = listener.clone();
        let crashed = ProcessFailedEventHandler::create(Box::new(move |_, event| {
            let Some(event) = event else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            // SAFETY: the event is live during its handler; `kind` outlives the call.
            unsafe { event.ProcessFailedKind(&mut kind) }?;
            if let Some(crash) = Crash::of(kind) {
                watcher.crashed(crash, exit_code(&event));
            }
            Ok(())
        }));
        let message = WebMessageReceivedEventHandler::create(Box::new(move |_, event| {
            if let Some(event) = event {
                let mut text = PWSTR::null();
                // SAFETY: the event is live during its handler, and `text` is ours to free.
                unsafe { event.WebMessageAsJson(&mut text) }?;
                listener.message(take_pwstr(text));
            }
            Ok(())
        }));
        // SAFETY: COM calls on live objects, on their thread.
        unsafe {
            self.core.add_NavigationStarting(&navigation, &mut token)?;
            self.core.add_NavigationCompleted(&completed, &mut token)?;
            self.core.add_NewWindowRequested(&popup, &mut token)?;
            self.core.add_ProcessFailed(&crashed, &mut token)?;
            self.core.add_WebMessageReceived(&message, &mut token)?;
            if let Pages::Folder(folder) = &**pages {
                self.core
                    .cast::<ICoreWebView2_3>()?
                    .SetVirtualHostNameToFolderMapping(
                        &HSTRING::from(HOST),
                        &HSTRING::from(folder.as_os_str()),
                        COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
                    )?;
            }
        }
        let mut address = pages.address();
        if let Some(folder) = folder {
            address.push_str("?page=folder&path=");
            address.push_str(&percent_encoded(folder));
        }
        self.page_start_ms.set(perf::now_ms());
        // SAFETY: as above.
        unsafe { self.core.Navigate(&HSTRING::from(address)) }
    }

    /// Loads the page once more, also after its process has ended.
    pub fn reload(&self) -> Result<()> {
        self.loading.borrow_mut().clear();
        self.loaded.set(false);
        self.page_start_ms.set(perf::now_ms());
        // SAFETY: COM call on a live object, on its thread.
        unsafe { self.core.Reload() }
    }

    /// Process time at which the page load began; the page counts its own marks from there.
    pub fn page_start_ms(&self) -> f64 {
        self.page_start_ms.get()
    }

    fn connect_resources(
        &self,
        hosts: impl Iterator<Item = &'static str>,
        listener: Rc<impl Listener>,
    ) -> Result<()> {
        let mut asked = false;
        for host in hosts {
            let addresses = HSTRING::from(format!("https://{host}/*"));
            // SAFETY: COM call on a live object, on its thread; the text outlives it.
            unsafe {
                self.core.AddWebResourceRequestedFilter(
                    &addresses,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                )?;
            }
            asked = true;
        }
        if !asked {
            return Ok(());
        }
        /// For all views, because an answer can arrive after the view was replaced.
        static LAST: AtomicU32 = AtomicU32::new(0);
        let loading = self.loading.clone();
        let requested = WebResourceRequestedEventHandler::create(Box::new(move |_, event| {
            let Some(event) = event else { return Ok(()) };
            let mut address = PWSTR::null();
            let mut range = PWSTR::null();
            // SAFETY: the event is live during its handler and, with a deferral, until that is
            // completed. Both texts are ours to free.
            let deferral = unsafe {
                let request = event.Request()?;
                request.Uri(&mut address)?;
                // Fails when there is no such header.
                let _ = request.Headers()?.GetHeader(w!("Range"), &mut range);
                event.GetDeferral()?
            };
            let number = LAST.fetch_add(1, Ordering::Relaxed);
            loading.borrow_mut().insert(number, (event, deferral));
            listener.resource(ResourceQuestion {
                number,
                address: take_pwstr(address),
                range: (!range.is_null()).then(|| take_pwstr(range)),
            });
            Ok(())
        }));
        let mut token = 0;
        // SAFETY: as above.
        unsafe { self.core.add_WebResourceRequested(&requested, &mut token) }
    }

    /// Answers a [`ResourceQuestion`].
    pub fn answer(&self, number: u32, resource: &Resource) -> Result<()> {
        let Some((event, deferral)) = self.loading.borrow_mut().remove(&number) else {
            return Ok(());
        };
        let headers = HSTRING::from(header_lines(resource));
        // SAFETY: COM calls on live objects, on their thread. The stream copies the bytes.
        unsafe {
            let body = SHCreateMemStream(Some(&resource.body));
            let answered = self
                .environment
                .CreateWebResourceResponse(
                    body.as_ref(),
                    i32::from(resource.status),
                    w!(""),
                    &headers,
                )
                .and_then(|response| event.SetResponse(&response));
            // Without a response the page sees a failed request.
            deferral.Complete()?;
            answered
        }
    }

    fn configure(&self, dark: bool) -> Result<()> {
        self.set_background(dark)?;
        let tools = cfg!(debug_assertions) || std::env::var_os("GOODFILES_DEVTOOLS").is_some();
        // SAFETY: COM calls on live objects, on their thread.
        unsafe {
            // The window itself accepts drops, see `gf_shell::Drops`. The windows of WebView2
            // belong to another process, lie above it and would be asked first.
            self.controller
                .cast::<ICoreWebView2Controller4>()?
                .SetAllowExternalDrop(false)?;
            let settings = self.core.Settings()?;
            settings.SetAreDevToolsEnabled(tools)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetIsZoomControlEnabled(false)?;
            settings.SetIsBuiltInErrorPageEnabled(false)?;
            settings
                .cast::<ICoreWebView2Settings3>()?
                .SetAreBrowserAcceleratorKeysEnabled(tools)?;
            let forms = settings.cast::<ICoreWebView2Settings4>()?;
            forms.SetIsGeneralAutofillEnabled(false)?;
            forms.SetIsPasswordAutosaveEnabled(false)?;
            settings
                .cast::<ICoreWebView2Settings5>()?
                .SetIsPinchZoomEnabled(false)?;
            settings
                .cast::<ICoreWebView2Settings6>()?
                .SetIsSwipeNavigationEnabled(false)?;
            // `app-region: drag` in the interface moves the window.
            settings
                .cast::<ICoreWebView2Settings9>()?
                .SetIsNonClientRegionSupportEnabled(true)?;
        }
        Ok(())
    }

    /// The colour until the page has drawn something.
    pub fn set_background(&self, dark: bool) -> Result<()> {
        let [r, g, b] = colors::background(dark);
        let background = COREWEBVIEW2_COLOR {
            A: 255,
            R: r,
            G: g,
            B: b,
        };
        let controller = self.controller.cast::<ICoreWebView2Controller2>()?;
        // SAFETY: COM call on a live object, on its thread.
        unsafe { controller.SetDefaultBackgroundColor(background) }
    }

    /// Title of the page, empty before it has one.
    pub fn title(&self) -> String {
        let mut title = PWSTR::null();
        // SAFETY: COM call on a live object, on its thread; `title` is ours to free.
        match unsafe { self.core.DocumentTitle(&mut title) } {
            Ok(()) => take_pwstr(title),
            Err(_) => String::new(),
        }
    }

    pub fn resize(&self, bounds: RECT) {
        // SAFETY: COM call on a live object, on its thread. A failure leaves the old size.
        let _ = unsafe { self.controller.SetBounds(bounds) };
    }

    pub fn focus(&self) {
        // SAFETY: as above.
        let _ = unsafe {
            self.controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
        };
    }

    pub fn moved(&self) {
        // SAFETY: as above.
        let _ = unsafe { self.controller.NotifyParentWindowPositionChanged() };
    }

    pub fn set_visible(&self, visible: bool) {
        // SAFETY: as above.
        let _ = unsafe { self.controller.SetIsVisible(visible) };
    }

    /// Hides the page and lets go of memory that it does not need for that. Showing it again
    /// takes no new loading.
    ///
    /// The page keeps running, so it hears about folders to open and about changed settings.
    /// `TrySuspend` would stop that, and WebView2 advises against using both.
    pub fn set_resting(&self, resting: bool) {
        self.set_visible(!resting);
        let level = if resting {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        };
        // SAFETY: as above. Older runtimes do not know it and keep their memory.
        let _ = self
            .core
            .cast::<ICoreWebView2_19>()
            .and_then(|core| unsafe { core.SetMemoryUsageTargetLevel(level) });
    }

    /// Whether WebView2 has taken over what [`Self::set_resting`] asked for.
    pub fn is_resting(&self) -> Result<bool> {
        let mut visible = BOOL::default();
        let mut level = COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL;
        // SAFETY: as above; both places live until the calls return.
        unsafe {
            self.controller.IsVisible(&mut visible)?;
            let core = self.core.cast::<ICoreWebView2_19>()?;
            core.MemoryUsageTargetLevel(&mut level)?;
        }
        Ok(!visible.as_bool() && level == COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW)
    }

    pub fn send(&self, json: &str) {
        let text = CoTaskMemPWSTR::from(json);
        // SAFETY: `text` lives until the call returns, which copies it.
        let _ = unsafe { self.core.PostWebMessageAsJson(*text.as_ref().as_pcwstr()) };
    }

    /// Hands bytes over through shared memory, without encoding them as text.
    pub fn send_frame(&self, bytes: &[u8]) -> Result<()> {
        // SAFETY: the buffer has the requested size and is not shared before it is filled.
        unsafe {
            let buffer = self
                .environment
                .cast::<ICoreWebView2Environment12>()?
                .CreateSharedBuffer(bytes.len() as u64)?;
            let mut target = std::ptr::null_mut();
            buffer.Buffer(&mut target)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
            self.core
                .cast::<ICoreWebView2_17>()?
                .PostSharedBufferToScript(
                    &buffer,
                    COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY,
                    w!("null"),
                )?;
            // The page keeps its own reference until it calls `releaseBuffer`.
            buffer.Close()
        }
    }

    pub fn close(&self) {
        // SAFETY: COM call on a live object, on its thread.
        let _ = unsafe { self.controller.Close() };
        self.loading.borrow_mut().clear();
    }
}

fn header_lines(resource: &Resource) -> String {
    let lines = resource.headers.iter();
    let lines: Vec<_> = lines
        .map(|(name, value)| format!("{name}: {value}"))
        .collect();
    lines.join("\r\n")
}

fn percent_encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// Version of the installed WebView2 Runtime, `None` when there is none.
pub fn runtime_version() -> Option<String> {
    let mut version = PWSTR::null();
    // SAFETY: `version` receives a string that `take_pwstr` frees.
    unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version) }.ok()?;
    (!version.is_null()).then(|| take_pwstr(version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_interface_can_be_shown() {
        let pages = Pages::Folder(PathBuf::new());
        assert!(pages.allows(&pages.address()));
        assert!(!pages.allows("https://app.goodfiles.example.com/"));
        assert!(!pages.allows("file:///C:/a.html"));
        let server = Pages::Address("http://localhost:5173/?lang=en".into());
        assert!(server.allows("http://localhost:5173/"));
        assert!(!server.allows("http://localhost:51730/"));
    }

    #[test]
    fn only_what_webview2_does_not_repair_is_a_crash() {
        let of = |kind| Crash::of(COREWEBVIEW2_PROCESS_FAILED_KIND(kind));
        let crashes: Vec<_> = (0..12).filter_map(of).collect();
        assert_eq!(crashes, [Crash::Browser, Crash::Page, Crash::Stuck]);
    }

    #[test]
    fn paths_survive_the_address() {
        assert_eq!(percent_encoded("D:\\a b&工"), "D%3A%5Ca%20b%26%E5%B7%A5");
    }

    #[test]
    fn only_development_builds_look_for_the_interface_elsewhere() {
        let Pages::Folder(folder) = Pages::find(None) else {
            panic!("no address was given");
        };
        // Tests have no interface beside them.
        assert_eq!(folder.ends_with("dist"), cfg!(debug_assertions));
    }

    #[test]
    fn headers_are_sent_one_per_line() {
        let mut picture = Resource::bytes("image/webp", vec![]);
        picture.headers.push(("Cache-Control", "no-store".into()));
        let expected = "Content-Type: image/webp\r\nCache-Control: no-store";
        assert_eq!(header_lines(&picture), expected);
    }
}
