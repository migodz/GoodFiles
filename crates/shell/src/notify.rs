//! Notifications of Windows.
//!
//! Windows takes them from an application that is not in the start menu when its identity is
//! registered below the classes of the person, and calls a COM object of the application when
//! one is clicked. When no copy runs, COM starts one, which then finds out here what was
//! clicked.

use crate::APP_ID;
use crate::desktop::{Desktop, Places};
use crate::items;
use gf_contracts::settings::GetSettings;
use gf_contracts::shell::{Notification, NotificationActivated, Notify};
use gf_contracts::{Empty, ErrorCode};
use gf_runtime::{Builder, Context, Result, WeakContext, WindowId};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, PoisonError};
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::{
    CLASS_E_NOAGGREGATION, E_POINTER, ERROR_SERVICE_DISABLED, HWND, REGDB_E_CLASSNOTREG,
    WPN_E_NOTIFICATION_DISABLED, WPN_E_NOTIFICATION_TYPE_DISABLED, WPN_E_PLATFORM_UNAVAILABLE,
    WPN_E_TOAST_NOTIFICATION_DROPPED,
};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CO_MTA_USAGE_COOKIE, CoDecrementMTAUsage, CoIncrementMTAUsage,
    CoRegisterClassObject, CoRevokeClassObject, IClassFactory, IClassFactory_Impl,
    REGCLS_MULTIPLEUSE,
};
use windows::Win32::UI::Notifications::{
    INotificationActivationCallback, INotificationActivationCallback_Impl,
    NOTIFICATION_USER_INPUT_DATA,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::{
    BOOL, Error, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, Ref, implement,
};

/// Of the object that is called. Stays the same in all versions.
const ACTIVATOR: GUID = GUID::from_u128(0x7ed1c0f5_2b0d_4b43_9a5e_6d3f1c6b8e42);
/// Longer texts are cut off by Windows as well, and the whole may have 5 KB.
const MOST: usize = 400;
const WANTED: &str = "settings.notifyTransfers";

pub struct Notifier {
    places: Places,
    desktop: Arc<dyn Desktop>,
    server: Mutex<Option<Server>>,
}

impl Notifier {
    pub fn new(places: Places, desktop: Arc<dyn Desktop>) -> Self {
        Self {
            places,
            desktop,
            server: Mutex::default(),
        }
    }

    pub fn register(self: &Arc<Self>, builder: &mut Builder) {
        let own = self.clone();
        // A later one can replace an earlier one, so their order counts.
        builder.ordered::<Notify>(
            "shell.notify",
            |_| 0,
            move |context, notification| {
                if !in_foreground() && is_wanted(context) {
                    own.show(context, &notification)?;
                }
                Ok(Empty {})
            },
        );
    }

    /// Somebody can click a notification of an earlier run, and this copy may have been
    /// started for just that.
    pub fn start(self: &Arc<Self>, context: &Context) {
        if !self.places.keys.exists(&identity()) {
            return;
        }
        let (own, context) = (self.clone(), context.downgrade());
        std::thread::spawn(move || own.serve(context));
    }

    pub fn stop(&self) {
        let mut server = self.server.lock().unwrap_or_else(PoisonError::into_inner);
        *server = None;
    }

    fn show(&self, context: &Context, notification: &Notification) -> Result<()> {
        introduce(&self.places)?;
        self.serve(context.downgrade())?;
        let click = Click {
            process: std::process::id(),
            window: context.window(),
            id: notification.id.clone(),
        };
        let text = xml(&click, &notification.title, &notification.body);
        match toast(&text, &tag(&notification.id)) {
            Err(cause) if turned_off(cause.code()) => Ok(()),
            // A Windows without this part.
            Err(cause) if cause.code() == REGDB_E_CLASSNOTREG => Err(ErrorCode::Unavailable.into()),
            result => result.map_err(|cause| items::error(&cause)),
        }
    }

    fn serve(&self, context: WeakContext) -> Result<()> {
        let mut server = self.server.lock().unwrap_or_else(PoisonError::into_inner);
        if server.is_none() {
            let desktop = self.desktop.clone();
            let clicked = Clicked { context, desktop };
            *server = Some(Server::new(ACTIVATOR, clicked).map_err(|cause| items::error(&cause))?);
        }
        Ok(())
    }
}

/// Only transfers are announced, and the person can turn that off.
fn is_wanted(context: &Context) -> bool {
    let stored = context.call::<GetSettings>(Empty {});
    let chosen = stored.ok().and_then(|it| it.values.get(WANTED)?.as_bool());
    chosen.unwrap_or(true)
}

fn in_foreground() -> bool {
    // SAFETY: a plain call.
    belongs_here(unsafe { GetForegroundWindow() })
}

fn belongs_here(window: HWND) -> bool {
    let mut process = 0;
    // SAFETY: `process` lives until the call returns. Without a window it stays zero.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process == std::process::id()
}

fn identity() -> String {
    format!("Software\\Classes\\AppUserModelId\\{APP_ID}")
}

fn activator() -> String {
    format!("Software\\Classes\\CLSID\\{{{ACTIVATOR:?}}}")
}

/// Tells Windows the name to show, and what to call and to start after a click.
fn introduce(places: &Places) -> Result<()> {
    let server = format!("{}\\LocalServer32", activator());
    let class = format!("{{{ACTIVATOR:?}}}");
    for (key, value, text) in [
        (&server, "", places.command("--background")),
        (&identity(), "DisplayName", "GoodFiles".into()),
        (&identity(), "CustomActivator", class),
    ] {
        if places.keys.text(key, value).as_ref() != Some(&text) {
            places.keys.set_text(key, value, &text)?;
        }
    }
    Ok(())
}

/// Takes back what was registered here. Notifications that are still listed go as well.
pub fn remove(places: &Places) -> Result<()> {
    if places.real && places.keys.exists(&identity()) {
        let history = ToastNotificationManager::History();
        let _ = history.and_then(|history| history.ClearWithId(&HSTRING::from(APP_ID)));
    }
    let class = places.keys.delete_all(&activator());
    places.keys.delete_all(&identity()).and(class)
}

fn toast(text: &str, tag: &str) -> windows::core::Result<()> {
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(text))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    // The same tag and group replace what is shown.
    toast.SetTag(&HSTRING::from(tag))?;
    toast.SetGroup(&HSTRING::from("GoodFiles"))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)
}

/// By the person, or by an administrator.
fn turned_off(code: HRESULT) -> bool {
    [
        WPN_E_NOTIFICATION_DISABLED,
        WPN_E_NOTIFICATION_TYPE_DISABLED,
        WPN_E_PLATFORM_UNAVAILABLE,
        WPN_E_TOAST_NOTIFICATION_DROPPED,
        ERROR_SERVICE_DISABLED.to_hresult(),
    ]
    .contains(&code)
}

/// Tags can have 64 characters, and the ids of the interface have no limit.
fn tag(id: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in id.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn xml(click: &Click, title: &str, body: &str) -> String {
    let click = escaped(&click.to_text(), usize::MAX);
    let mut texts = format!("<text>{}</text>", escaped(title, MOST));
    if !body.is_empty() {
        texts += &format!("<text>{}</text>", escaped(body, MOST));
    }
    format!(
        "<toast launch=\"{click}\"><visual><binding template=\"ToastGeneric\">{texts}</binding></visual></toast>"
    )
}

/// For an attribute as well. Characters that XML does not have are left out.
fn escaped(text: &str, most: usize) -> String {
    let allowed = |sign: &char| {
        matches!(sign, '\t' | '\n' | '\r')
            || (*sign >= ' ' && !matches!(sign, '\u{fffe}' | '\u{ffff}'))
    };
    let mut result = String::with_capacity(text.len());
    for sign in text.chars().filter(allowed).take(most) {
        match sign {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '"' => result.push_str("&quot;"),
            '\'' => result.push_str("&apos;"),
            '\t' | '\n' | '\r' => result.push_str(&format!("&#{};", u32::from(sign))),
            _ => result.push(sign),
        }
    }
    result
}

/// What Windows gives back after a click.
#[derive(Debug, PartialEq, Eq)]
struct Click {
    /// Numbers of windows only mean something in the same process.
    process: u32,
    window: WindowId,
    id: String,
}

impl Click {
    fn to_text(&self) -> String {
        format!("{}.{}.{}", self.process, self.window.0, self.id)
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.splitn(3, '.');
        Some(Self {
            process: parts.next()?.parse().ok()?,
            window: WindowId(parts.next()?.parse().ok()?),
            id: parts.next()?.to_owned(),
        })
    }
}

#[implement(INotificationActivationCallback)]
#[derive(Clone)]
struct Clicked {
    context: WeakContext,
    desktop: Arc<dyn Desktop>,
}

impl Clicked {
    fn tell(&self, text: &str) {
        let click = Click::parse(text);
        let asked = click
            .as_ref()
            .filter(|click| click.process == std::process::id() && click.window != WindowId::NONE);
        let window = self.desktop.show(asked.map(|click| click.window));
        if let (Some(click), Some(window), Some(context)) = (click, window, self.context.upgrade())
        {
            let activated = NotificationActivated { id: click.id };
            context.for_window(window).emit_to_window(activated);
        }
    }
}

impl INotificationActivationCallback_Impl for Clicked_Impl {
    fn Activate(
        &self,
        _: &PCWSTR,
        text: &PCWSTR,
        _: *const NOTIFICATION_USER_INPUT_DATA,
        _: u32,
    ) -> windows::core::Result<()> {
        // SAFETY: Windows passes a text that ends with zero, or none.
        let text = (!text.is_null()).then(|| unsafe { text.to_string() });
        self.tell(&text.and_then(std::result::Result::ok).unwrap_or_default());
        Ok(())
    }
}

#[implement(IClassFactory)]
struct Factory(Clicked);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        interface: *const GUID,
        object: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if object.is_null() || interface.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: COM passes a place for the object.
        unsafe { *object = std::ptr::null_mut() };
        if !outer.is_null() {
            return Err(Error::from(CLASS_E_NOAGGREGATION));
        }
        let callback: INotificationActivationCallback = self.0.clone().into();
        // SAFETY: as above.
        unsafe { callback.query(interface, object) }.ok()
    }

    fn LockServer(&self, _: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Takes the calls of COM on threads of its own, for as long as the value lives.
struct Server {
    class: u32,
    /// Keeps the apartment that has no thread, to which the class belongs.
    apartment: CO_MTA_USAGE_COOKIE,
}

impl Server {
    fn new(class: GUID, clicked: Clicked) -> windows::core::Result<Self> {
        // SAFETY: plain calls; the object is kept by COM.
        without_apartment(move || unsafe {
            let apartment = CoIncrementMTAUsage()?;
            let factory: IClassFactory = Factory(clicked).into();
            let made =
                CoRegisterClassObject(&class, &factory, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE);
            if made.is_err() {
                let _ = CoDecrementMTAUsage(apartment);
            }
            Ok(Self {
                class: made?,
                apartment,
            })
        })
    }
}

// SAFETY: the cookie is a number for the whole process, not a pointer that is followed.
unsafe impl Send for Server {}

impl Drop for Server {
    fn drop(&mut self) {
        let (class, apartment) = (self.class, self.apartment.0 as usize);
        // SAFETY: both belong to this value and are given back once.
        let _ = without_apartment(move || unsafe {
            CoRevokeClassObject(class)?;
            CoDecrementMTAUsage(CO_MTA_USAGE_COOKIE(apartment as *mut _))
        });
    }
}

/// A new thread belongs to the apartment without a thread; this one may have its own.
fn without_apartment<T: Send + 'static>(
    task: impl FnOnce() -> windows::core::Result<T> + Send + 'static,
) -> windows::core::Result<T> {
    let thread = std::thread::spawn(task);
    let failed = |_| Err(Error::from(windows::Win32::Foundation::E_UNEXPECTED));
    thread.join().unwrap_or_else(failed)
}

#[cfg(test)]
mod tests;
