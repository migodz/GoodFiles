//! A menu of Windows with all extensions, in the separate process.

use super::calls::Subject;
use super::{Through, entries, own};
use crate::items::{self, Place, places};
use crate::stand::Stand;
use gf_contracts::ErrorCode;
use gf_contracts::shell::ShellVerb;
use gf_runtime::Result;
use gf_worker::Task;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{IBindCtx, IDataObject};
use windows::Win32::UI::Shell::{
    BHID_DataObject, BHID_SFUIObject, CMF_ITEMMENU, CMF_NODEFAULT, CMF_NORMAL, IContextMenu,
    IContextMenu2, IContextMenu3, IShellFolder, IShellItemArray, SHBindToObject, SHBindToParent,
    SHCreateShellItemArrayFromIDLists, SHGetDesktopFolder,
};
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu, HMENU, WM_MENUCHAR};
use windows::core::Interface;

/// Numbers of the entries for Windows; zero means that nothing was chosen.
pub const FIRST: u32 = 1;
pub const LAST: u32 = 0x7FFF;
/// Looked up before the application hears that the menu makes progress.
const PART: usize = 200;

/// The menu and what it needs. Lives on one thread.
pub struct Open {
    pub verbs: IContextMenu,
    pub menu: HMENU,
    /// For the handlers of Windows itself, see [`own`].
    pub data: Option<IDataObject>,
    pub folder: Option<Place>,
    /// Owner of what extensions show meanwhile.
    _stand: Stand,
}

impl Open {
    pub fn new(subject: &Subject, through: Through, task: &Task) -> Result<Self> {
        let stand = Stand::at(0)?;
        let paths = subject.paths()?;
        let folder = subject.folder.as_ref();
        let mut flags = CMF_NORMAL;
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
        let verbs = through(verbs, data.as_ref());
        let open = Self {
            verbs,
            menu,
            data,
            folder,
            _stand: stand,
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
