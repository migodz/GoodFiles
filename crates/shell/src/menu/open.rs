//! A menu of Windows with all extensions, in the separate process.

use super::calls::{Chosen, Owner, Subject};
use super::{Through, entries, own};
use crate::items::{self, Place, places};
use crate::stand::Stand;
use gf_contracts::ErrorCode;
use gf_contracts::shell::ShellVerb;
use gf_runtime::Result;
use gf_worker::Task;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{IBindCtx, IDataObject};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{
    BHID_DataObject, BHID_SFUIObject, CMF_CANRENAME, CMF_EXTENDEDVERBS, CMF_ITEMMENU,
    CMF_NODEFAULT, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFOEX, DefSubclassProc,
    IContextMenu, IContextMenu2, IContextMenu3, IShellFolder, IShellItemArray, SHBindToObject,
    SHBindToParent, SHCreateShellItemArrayFromIDLists, SHCreateThreadRef, SHGetDesktopFolder,
    SHSetInstanceExplorer, SHSetThreadRef, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, DispatchMessageW, EnumWindows, GetForegroundWindow,
    GetMenuItemCount, GetMenuItemID, GetWindowThreadProcessId, HMENU, IsWindowVisible, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, TranslateMessage, WM_DRAWITEM,
    WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR,
};
use windows::core::{BOOL, HSTRING, Interface, PCSTR, PCWSTR};

/// Numbers of the entries for Windows; zero means that nothing was chosen.
pub const FIRST: u32 = 1;
pub const LAST: u32 = 0x7FFF;
/// The first is `CMIC_MASK_UNICODE`. With the other one, a command does not return while it
/// still needs this thread.
const UNICODE_AND_WAIT: u32 = 0x4000 | 0x100;
/// Looked up before the application hears that the menu makes progress.
const PART: usize = 200;

/// Whether an entry is in the menu itself and not in a group.
pub fn is_at_the_top(menu: HMENU, id: u32) -> bool {
    // SAFETY: plain calls, which refuse what is no menu.
    unsafe { (0..GetMenuItemCount(Some(menu))).any(|place| GetMenuItemID(menu, place) == id) }
}

/// Which entries a menu has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extent {
    /// As with a click.
    Usual,
    /// Also what File Explorer shows only with the Shift key.
    Complete,
}

/// The menu and what it needs. Lives on one thread.
pub struct Open {
    pub number: u32,
    pub verbs: IContextMenu,
    pub menu: HMENU,
    /// For the handlers of Windows itself, see [`own`].
    pub data: Option<IDataObject>,
    pub folder: Option<Place>,
    place: Option<PathBuf>,
    stand: Stand,
}

thread_local! {
    /// The menu that is on the screen, for messages of Windows about its entries.
    static SHOWN: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
}

impl Open {
    pub fn new(
        number: u32,
        subject: &Subject,
        extent: Extent,
        through: Through,
        task: &Task,
    ) -> Result<Self> {
        let stand = Stand::at(0)?;
        // SAFETY: the function lives as long as the process; the window belongs to this thread.
        let _ = unsafe { SetWindowSubclass(stand.0, Some(forward), 1, 0) };
        let paths = subject.paths()?;
        let folder = subject.folder.as_ref();
        let mut flags = CMF_NORMAL;
        if extent == Extent::Complete {
            flags |= CMF_EXTENDEDVERBS;
        }
        let (verbs, data, folder) = if paths.is_empty() {
            let folder = &folder.ok_or(ErrorCode::InvalidRequest)?.0;
            flags |= CMF_NODEFAULT;
            let place = Place::of(folder)?;
            // SAFETY: plain calls; the place lives until they return.
            let verbs = unsafe {
                SHBindToObject(None, place.0, None::<&IBindCtx>)
                    .and_then(|opened: IShellFolder| opened.CreateViewObject(stand.0))
            };
            let verbs = verbs.map_err(|cause| items::error_at(&cause, folder))?;
            (verbs, None, Some(place))
        } else {
            flags |= CMF_ITEMMENU;
            if extent == Extent::Complete {
                flags |= CMF_CANRENAME;
            }
            let mut all = Vec::with_capacity(paths.len());
            for part in paths.chunks(PART) {
                all.extend(places(part)?);
                task.alive();
            }
            let together = paths.iter().all(|path| path.parent() == paths[0].parent());
            let (verbs, data) = of_items(stand.0, &all, together)
                .map_err(|cause| items::error_at(&cause, &paths[0]))?;
            (verbs, data, None)
        };
        // SAFETY: a plain call. The menu belongs to the result from here on.
        let menu = unsafe { CreatePopupMenu() }.map_err(|cause| items::error(&cause))?;
        let place = subject.place();
        let verbs = through(verbs, data.as_ref());
        let open = Self {
            number,
            verbs,
            menu,
            data,
            folder,
            place,
            stand,
        };
        // SAFETY: a plain call on live objects.
        unsafe { open.verbs.QueryContextMenu(menu, 0, FIRST, LAST, flags) }
            .ok()
            .map_err(|cause| items::error(&cause))?;
        Ok(open)
    }

    /// What other applications have added.
    pub fn read(&self) -> Vec<ShellVerb> {
        entries::read(self, &own::Handlers)
    }

    pub fn show(&self, owner: &Owner) -> Chosen {
        self.move_to(owner);
        SHOWN.with(|shown| *shown.borrow_mut() = Some(self.verbs.clone()));
        // SAFETY: plain calls with our own window and menu. The window has to be in the
        // foreground, or the menu stays when the person clicks elsewhere.
        let chosen = unsafe {
            let _ = SetForegroundWindow(self.stand.0);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
            TrackPopupMenuEx(self.menu, flags.0, owner.x, owner.y, self.stand.0, None).0
        };
        SHOWN.with(|shown| *shown.borrow_mut() = None);
        let entry = u32::try_from(chosen)
            .ok()
            .and_then(|id| id.checked_sub(FIRST));
        let chosen = match entry {
            None => Chosen::Nothing,
            Some(entry) => {
                // Below that, a command of another application can have the same name.
                let own = entries::verb(&self.verbs, entry)
                    .filter(|_| is_at_the_top(self.menu, entry + FIRST));
                match own.and_then(|verb| own::ours(&verb)) {
                    Some(ours) => Chosen::Ours(ours),
                    None => Chosen::Entry(entry),
                }
            }
        };
        if !matches!(chosen, Chosen::Entry(_)) {
            self.give_back(owner);
        }
        chosen
    }

    /// Returns when the command and everything that it has started in this process has ended.
    pub fn run(&self, entry: u32, owner: &Owner) -> Result<()> {
        self.move_to(owner);
        let users = Users::count()?;
        let result = self.invoke(entry, owner);
        users.wait();
        self.give_back(owner);
        result
    }

    fn invoke(&self, entry: u32, owner: &Owner) -> Result<()> {
        let folder = self.place.as_deref().map(HSTRING::from);
        // For older extensions: only what the code page of Windows can say.
        let narrow = folder.as_ref().map(ansi);
        let command = CMINVOKECOMMANDINFOEX {
            cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: UNICODE_AND_WAIT | CMIC_MASK_PTINVOKE,
            hwnd: self.stand.0,
            lpVerb: PCSTR(entry as usize as *const u8),
            lpVerbW: PCWSTR(entry as usize as *const u16),
            lpDirectory: narrow
                .as_ref()
                .map_or(PCSTR::null(), |text| PCSTR(text.as_ptr())),
            lpDirectoryW: folder
                .as_ref()
                .map_or(PCWSTR::null(), |text| PCWSTR(text.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ptInvoke: POINT {
                x: owner.x,
                y: owner.y,
            },
            ..Default::default()
        };
        // SAFETY: the structure and its texts live until the call returns. A number in the place
        // of a verb means the entry with this number.
        let result = unsafe { self.verbs.InvokeCommand((&raw const command).cast()) };
        match result {
            // The person has said no to a question.
            Err(cause) if cause.code() == ERROR_CANCELLED.to_hresult() => {
                Err(ErrorCode::Cancelled.into())
            }
            Err(cause) => Err(items::error(&cause)),
            Ok(()) => Ok(()),
        }
    }

    /// Dialogs open over their owner.
    fn move_to(&self, owner: &Owner) {
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: a plain call with our own window.
        let _ = unsafe { SetWindowPos(self.stand.0, None, owner.x, owner.y, 0, 0, flags) };
    }

    /// The window of the application gets the focus again, unless something else has it.
    fn give_back(&self, owner: &Owner) {
        let window = HWND(owner.window as *mut _);
        // SAFETY: plain calls; a window that is gone is refused.
        unsafe {
            let front = GetForegroundWindow();
            if owner.window != 0 && (front == self.stand.0 || front.is_invalid()) {
                let _ = SetForegroundWindow(window);
            }
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: our own menu, which nothing uses after this.
        let _ = unsafe { DestroyMenu(self.menu) };
    }
}

fn of_items(
    window: HWND,
    places: &[Place],
    together: bool,
) -> windows::core::Result<(IContextMenu, Option<IDataObject>)> {
    let whole: Vec<_> = places.iter().map(|place| place.0.cast_const()).collect();
    // SAFETY: the places live until the calls return; the last parts belong to them.
    unsafe {
        if together {
            let mut children = Vec::with_capacity(whole.len());
            let mut parent: Option<IShellFolder> = None;
            for place in &whole {
                let mut child = std::ptr::null_mut();
                if parent.is_none() {
                    parent = Some(SHBindToParent(*place, Some(&mut child))?);
                } else {
                    child = windows::Win32::UI::Shell::ILFindLastID(*place);
                }
                children.push(child.cast_const());
            }
            let parent = parent.ok_or_else(windows::core::Error::empty)?;
            let data = parent.GetUIObjectOf(window, &children, None);
            return Ok((parent.GetUIObjectOf(window, &children, None)?, data.ok()));
        }
        let array: IShellItemArray = SHCreateShellItemArrayFromIDLists(&whole)?;
        let data = array.BindToHandler(None, &BHID_DataObject);
        let verbs = array.BindToHandler(None, &BHID_SFUIObject);
        // The desktop has everything in it.
        let verbs = verbs.or_else(|_| SHGetDesktopFolder()?.GetUIObjectOf(window, &whole, None))?;
        Ok((verbs, data.ok()))
    }
}

/// `None` when the extension does not handle the message.
pub fn message(verbs: &IContextMenu, what: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    // SAFETY: plain calls on a live object; the caller passes what the message needs.
    unsafe {
        if let Ok(verbs) = verbs.cast::<IContextMenu3>() {
            let mut result = LRESULT(0);
            verbs.HandleMenuMsg2(what, w, l, Some(&mut result)).ok()?;
            return Some(result);
        }
        // This one cannot answer.
        if what == WM_MENUCHAR {
            return None;
        }
        let verbs: IContextMenu2 = verbs.cast().ok()?;
        verbs.HandleMenuMsg(what, w, l).ok()?;
        Some(LRESULT(0))
    }
}

unsafe extern "system" fn forward(
    window: HWND,
    what: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let about_menu = matches!(
        what,
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
    );
    // The extension may send messages itself, so nothing stays borrowed.
    let shown = about_menu.then(|| SHOWN.with(|shown| shown.borrow().clone()));
    if let Some(verbs) = shown.flatten()
        && let Some(result) = message(&verbs, what, w, l)
    {
        // What a dialog or a window answers after it has handled a message about a menu.
        return match what {
            WM_INITMENUPOPUP => LRESULT(0),
            WM_MENUCHAR => result,
            _ => LRESULT(1),
        };
    }
    // SAFETY: passes on what Windows has sent.
    unsafe { DefSubclassProc(window, what, w, l) }
}

/// Threads and objects of extensions that need this process.
struct Users(Option<windows::core::IUnknown>);

static USERS: AtomicI32 = AtomicI32::new(0);

impl Users {
    fn count() -> Result<Self> {
        let mut reference = None;
        // SAFETY: the counter lives as long as the process.
        let made = unsafe { SHCreateThreadRef(USERS.as_ptr(), &mut reference) };
        // SAFETY: plain calls; both keep a reference of their own.
        made.and_then(|()| unsafe {
            SHSetInstanceExplorer(reference.as_ref());
            SHSetThreadRef(reference.as_ref())
        })
        .map_err(|cause| items::error(&cause))?;
        Ok(Self(reference))
    }

    /// Handles messages meanwhile. An extension may leave a window open without a reference.
    fn wait(mut self) {
        // SAFETY: plain calls.
        unsafe {
            let _ = SHSetThreadRef(None);
            SHSetInstanceExplorer(None);
        }
        self.0 = None;
        loop {
            handle_messages(0);
            if USERS.load(Ordering::Acquire) <= 0 && !has_window() {
                return;
            }
            handle_messages(1000);
        }
    }
}

/// Handles what has arrived, after waiting for it for at most this many milliseconds.
fn handle_messages(limit: u32) {
    let mut message = MSG::default();
    // SAFETY: the usual loop; `message` lives through each call.
    unsafe {
        MsgWaitForMultipleObjectsEx(None, limit, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// Whether this process shows a window.
fn has_window() -> bool {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let mut process = 0;
        // SAFETY: plain calls; the caller passes the place of a `bool`, which lives through
        // the search.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            if process == GetCurrentProcessId() && IsWindowVisible(window).as_bool() {
                *(found.0 as *mut bool) = true;
            }
            BOOL::from(!*(found.0 as *mut bool))
        }
    }
    let mut found = false;
    // SAFETY: `found` lives until the call returns. It fails when the search ends early.
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut found as isize)) };
    found
}

fn ansi(text: &HSTRING) -> Vec<u8> {
    use windows::Win32::Globalization::{CP_ACP, WideCharToMultiByte};
    let mut bytes = vec![0; text.len() * 2 + 1];
    // SAFETY: the texts live until the call returns.
    let length =
        unsafe { WideCharToMultiByte(CP_ACP, 0, text, Some(&mut bytes), PCSTR::null(), None) };
    bytes.truncate(length.max(0) as usize);
    bytes.push(0);
    bytes
}
