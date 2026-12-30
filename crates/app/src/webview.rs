//! One WebView2 per window, all from one environment.

use crate::colors;
use gf_runtime::{data_folder, perf};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoTaskMemPWSTR, CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, WebMessageReceivedEventHandler,
    take_pwstr,
};
use windows::Win32::Foundation::{E_FAIL, E_POINTER, HWND, RECT};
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
            .filter(|folder| folder.is_dir());
        Self::Folder(installed.unwrap_or_else(|| {
            // Development builds run from the repository. WebView2 opens no file whose path
            // contains `..`, so the parent folders are resolved here.
            let mut folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            folder.pop();
            folder.pop();
            folder.join("ui").join("app").join("dist")
        }))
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

static PAGE_START: AtomicU64 = AtomicU64::new(0);

/// Process time at which the last page load began; the page counts its own marks from there.
pub fn page_start_ms() -> f64 {
    f64::from_bits(PAGE_START.load(Ordering::Relaxed))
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
                    })
                }));
                Ok(())
            },
        ));
        // SAFETY: called on the thread that owns `window`.
        unsafe { environment.CreateCoreWebView2Controller(window, &handler) }
    }

    /// Applies settings, connects `receive` and loads the interface. `failed` runs when it
    /// cannot be loaded; nothing would show the window then.
    pub fn load(
        &self,
        pages: &Rc<Pages>,
        folder: Option<&Path>,
        dark: bool,
        receive: impl Fn(String) + 'static,
        failed: impl Fn(Error) + 'static,
    ) -> Result<()> {
        self.configure(dark)?;
        let mut token = 0;

        let allowed = pages.clone();
        let navigation = NavigationStartingEventHandler::create(Box::new(move |_, event| {
            if let Some(event) = event {
                let mut uri = PWSTR::null();
                // SAFETY: the event is live during its handler, and `uri` is ours to free.
                unsafe { event.Uri(&mut uri) }?;
                if !allowed.allows(&take_pwstr(uri)) {
                    // SAFETY: as above.
                    unsafe { event.SetCancel(true) }?;
                }
            }
            Ok(())
        }));
        let loaded = Cell::new(false);
        let completed = NavigationCompletedEventHandler::create(Box::new(move |_, event| {
            let Some(event) = event else { return Ok(()) };
            let mut success = BOOL::default();
            let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
            // SAFETY: the event is live during its handler, and both values outlive the calls.
            unsafe {
                event.IsSuccess(&mut success)?;
                event.WebErrorStatus(&mut status)?;
            }
            // Later failures are refused addresses; the interface stays as it is.
            if success.as_bool() {
                loaded.set(true);
            } else if !loaded.get() {
                let text = format!("The interface cannot be loaded (status {}).", status.0);
                failed(Error::new(E_FAIL, text));
            }
            Ok(())
        }));
        let popup = NewWindowRequestedEventHandler::create(Box::new(|_, event| {
            // Handled without a window: the interface never opens browser windows.
            // SAFETY: the event is live during its handler.
            event.map_or(Ok(()), |event| unsafe { event.SetHandled(true) })
        }));
        let message = WebMessageReceivedEventHandler::create(Box::new(move |_, event| {
            if let Some(event) = event {
                let mut text = PWSTR::null();
                // SAFETY: the event is live during its handler, and `text` is ours to free.
                unsafe { event.WebMessageAsJson(&mut text) }?;
                receive(take_pwstr(text));
            }
            Ok(())
        }));
        // SAFETY: COM calls on live objects, on their thread.
        unsafe {
            self.core.add_NavigationStarting(&navigation, &mut token)?;
            self.core.add_NavigationCompleted(&completed, &mut token)?;
            self.core.add_NewWindowRequested(&popup, &mut token)?;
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
            address.push_str(&percent_encoded(&folder.to_string_lossy()));
        }
        PAGE_START.store(perf::now_ms().to_bits(), Ordering::Relaxed);
        // SAFETY: as above.
        unsafe { self.core.Navigate(&HSTRING::from(address)) }
    }

    fn configure(&self, dark: bool) -> Result<()> {
        let [r, g, b] = colors::background(dark);
        let background = COREWEBVIEW2_COLOR {
            A: 255,
            R: r,
            G: g,
            B: b,
        };
        let tools = cfg!(debug_assertions) || std::env::var_os("GOODFILES_DEVTOOLS").is_some();
        // SAFETY: COM calls on live objects, on their thread.
        unsafe {
            self.controller
                .cast::<ICoreWebView2Controller2>()?
                .SetDefaultBackgroundColor(background)?;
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
    }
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
    fn paths_survive_the_address() {
        assert_eq!(percent_encoded("D:\\a b&工"), "D%3A%5Ca%20b%26%E5%B7%A5");
    }
}
