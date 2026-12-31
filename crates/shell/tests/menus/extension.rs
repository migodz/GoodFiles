//! An extension as other applications write them. The name of the file says what it does.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CLASS_E_NOAGGREGATION, COLORREF, E_INVALIDARG, E_NOTIMPL, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{CreateBitmap, CreateSolidBrush, DeleteObject, FillRect};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoRegisterClassObject, IClassFactory, IClassFactory_Impl, IDataObject,
    REGCLS_MULTIPLEUSE,
};
use windows::Win32::System::Registry::HKEY;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, GCS_HELPTEXTW, GCS_VERBW, IContextMenu,
    IContextMenu_Impl, IContextMenu2_Impl, IContextMenu3, IContextMenu3_Impl, IShellExtInit,
    IShellExtInit_Impl, IShellItemArray, SHCreateShellItemArrayFromDataObject, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DestroyWindow, HBMMENU_CALLBACK, HMENU,
    InsertMenuItemW, MENUITEMINFOW, MF_GRAYED, MF_STRING, MFT_OWNERDRAW, MIIM_BITMAP, MIIM_FTYPE,
    MIIM_ID, MIIM_STRING, MIIM_SUBMENU, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, WINDOW_EX_STYLE,
    WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WS_POPUP,
};
use windows::core::{BOOL, GUID, HRESULT, Interface, PSTR, PWSTR, Ref, Result, implement, w};

pub const CLASS: GUID = GUID::from_u128(0x5B1E1C62_7C0B_4B5E_9F6E_2A4C7D1130A1);

const RUN: u32 = 0;
const DRAWN: u32 = 1;
const PATH: u32 = 2;
const LATER: u32 = 3;
const OFF: u32 = 4;

/// Makes the extension known in this process, as if its library had been loaded.
pub fn offer() {
    let factory: IClassFactory = Factory.into();
    // SAFETY: a plain call; the class stays until the process ends.
    unsafe { CoRegisterClassObject(&CLASS, &factory, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE) }
        .unwrap();
}

/// The extension in the place of a menu of the shell. That of the shell stays for other files.
pub fn alone(menu: IContextMenu, data: Option<&IDataObject>) -> IContextMenu {
    let extension: IShellExtInit = Extension::default().into();
    // SAFETY: a plain call.
    let ready = unsafe { extension.Initialize(None, data, None) };
    let ours = data.is_some_and(is_ours);
    if ready.is_ok() && ours {
        extension.cast().unwrap()
    } else {
        menu
    }
}

fn is_ours(data: &IDataObject) -> bool {
    first(data).is_ok_and(|file| file.extension().is_some_and(|kind| kind == "gfmenutest"))
}

fn first(data: &IDataObject) -> Result<PathBuf> {
    // SAFETY: plain calls; nobody frees the text, which a test may do.
    let path = unsafe {
        let items: IShellItemArray = SHCreateShellItemArrayFromDataObject(data)?;
        items
            .GetItemAt(0)?
            .GetDisplayName(SIGDN_FILESYSPATH)?
            .to_hstring()
    };
    Ok(PathBuf::from(path.to_os_string()))
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<'_, windows::core::IUnknown>,
        kind: *const GUID,
        object: *mut *mut c_void,
    ) -> Result<()> {
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let menu: IContextMenu3 = Extension::default().into();
        // SAFETY: passes on what the caller gave.
        unsafe { menu.query(kind, object) }.ok()
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

#[implement(IShellExtInit, IContextMenu3)]
#[derive(Default)]
struct Extension {
    file: RefCell<PathBuf>,
    first: Cell<u32>,
    group: Cell<HMENU>,
}

impl Extension_Impl {
    fn does(&self, what: &str) -> bool {
        let file = self.file.borrow();
        file.file_stem()
            .is_some_and(|name| name.to_string_lossy().starts_with(what))
    }
}

impl IShellExtInit_Impl for Extension_Impl {
    fn Initialize(&self, _: *const ITEMIDLIST, data: Ref<'_, IDataObject>, _: HKEY) -> Result<()> {
        let data = data.ok()?;
        *self.file.borrow_mut() = first(data)?;
        Ok(())
    }
}

impl IContextMenu_Impl for Extension_Impl {
    fn QueryContextMenu(&self, menu: HMENU, index: u32, first: u32, _: u32, _: u32) -> HRESULT {
        if self.does("crash") {
            // SAFETY: none. This is what the separate process is for.
            unsafe { std::ptr::null_mut::<u32>().write_volatile(1) };
        }
        if self.does("hang") {
            std::thread::sleep(Duration::from_secs(120));
        }
        self.first.set(first);
        let size = size_of::<MENUITEMINFOW>() as u32;
        // SAFETY: the texts are constants, which nobody changes, and the structures live until
        // the calls return. The menu and the bitmap belong to the menu of the shell.
        unsafe {
            // Red with half of its opacity.
            let pixels = [[0_u8, 0, 128, 128]; 256];
            let icon = CreateBitmap(16, 16, 1, 32, Some(pixels.as_ptr().cast()));
            let item = MENUITEMINFOW {
                cbSize: size,
                fMask: MIIM_ID | MIIM_STRING | MIIM_BITMAP,
                wID: first + RUN,
                dwTypeData: PWSTR(w!("运行测试(&T)...").as_ptr().cast_mut()),
                hbmpItem: icon,
                ..Default::default()
            };
            InsertMenuItemW(menu, index, true, &item).unwrap();
            let item = MENUITEMINFOW {
                cbSize: size,
                fMask: MIIM_ID | MIIM_FTYPE | MIIM_BITMAP,
                fType: MFT_OWNERDRAW,
                wID: first + DRAWN,
                hbmpItem: HBMMENU_CALLBACK,
                ..Default::default()
            };
            InsertMenuItemW(menu, index + 1, true, &item).unwrap();
            let item = MENUITEMINFOW {
                cbSize: size,
                fMask: MIIM_ID | MIIM_STRING,
                wID: first + PATH,
                dwTypeData: PWSTR(w!("复制路径").as_ptr().cast_mut()),
                ..Default::default()
            };
            InsertMenuItemW(menu, index + 2, true, &item).unwrap();
            let group = CreatePopupMenu().unwrap();
            self.group.set(group);
            let item = MENUITEMINFOW {
                cbSize: size,
                fMask: MIIM_STRING | MIIM_SUBMENU,
                hSubMenu: group,
                dwTypeData: PWSTR(w!("测试 && 分组").as_ptr().cast_mut()),
                ..Default::default()
            };
            InsertMenuItemW(menu, index + 3, true, &item).unwrap();
        }
        HRESULT((OFF + 1).cast_signed())
    }

    fn InvokeCommand(&self, command: *const CMINVOKECOMMANDINFO) -> Result<()> {
        // SAFETY: the caller always passes the longer structure.
        let command = unsafe { &*command.cast::<CMINVOKECOMMANDINFOEX>() };
        let entry = command.lpVerb.0 as usize;
        if self.does("refuse") {
            return Err(E_INVALIDARG.into());
        }
        if self.does("window") {
            open_window();
        }
        // SAFETY: a text or null.
        let folder = unsafe { command.lpDirectoryW.to_string() }.unwrap_or_default();
        let mark = self.file.borrow().with_extension("ran");
        std::fs::write(mark, format!("{entry} {folder}"))?;
        Ok(())
    }

    fn GetCommandString(
        &self,
        entry: usize,
        kind: u32,
        _: *const u32,
        text: PSTR,
        _: u32,
    ) -> Result<()> {
        let answer = match (entry as u32, kind) {
            (RUN, GCS_VERBW) => w!("gftest.run"),
            (PATH, GCS_VERBW) => w!("CopyAsPath"),
            (DRAWN, GCS_HELPTEXTW) => w!("自绘的条目"),
            _ => return Err(E_NOTIMPL.into()),
        };
        // SAFETY: the caller has more room than these texts need.
        unsafe {
            let units = answer.as_wide();
            let place = text.0.cast::<u16>();
            std::ptr::copy_nonoverlapping(units.as_ptr(), place, units.len());
            place.add(units.len()).write(0);
        }
        Ok(())
    }
}

impl IContextMenu2_Impl for Extension_Impl {
    fn HandleMenuMsg(&self, what: u32, w: WPARAM, l: LPARAM) -> Result<()> {
        self.HandleMenuMsg2(what, w, l, std::ptr::null_mut())
    }
}

impl IContextMenu3_Impl for Extension_Impl {
    fn HandleMenuMsg2(&self, what: u32, w: WPARAM, l: LPARAM, _: *mut LRESULT) -> Result<()> {
        // SAFETY: Windows, or the application in its place, passes these structures.
        unsafe {
            match what {
                WM_INITMENUPOPUP if w.0 == self.group.get().0 as usize => {
                    let (menu, first) = (self.group.get(), self.first.get());
                    let id = |entry| (first + entry) as usize;
                    AppendMenuW(menu, MF_STRING, id(LATER), w!("稍后加入"))?;
                    AppendMenuW(menu, MF_STRING | MF_GRAYED, id(OFF), w!("不可用"))?;
                }
                WM_MEASUREITEM => {
                    let size = &mut *(l.0 as *mut MEASUREITEMSTRUCT);
                    (size.itemWidth, size.itemHeight) = (16, 16);
                }
                WM_DRAWITEM => {
                    let order = &*(l.0 as *const DRAWITEMSTRUCT);
                    let brush = CreateSolidBrush(COLORREF(0x0000_80FF));
                    let half = RECT {
                        right: 8,
                        ..order.rcItem
                    };
                    FillRect(order.hDC, &half, brush);
                    let _ = DeleteObject(brush.into());
                }
                _ => return Err(E_NOTIMPL.into()),
            }
        }
        Ok(())
    }
}

/// Stays open after the command has returned, without telling anybody.
fn open_window() {
    thread_local! {
        static OPENED: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    OPENED.with(|opened| opened.set(Some(Instant::now())));
    let place = POINT { x: 10, y: 10 };
    // SAFETY: plain calls; the timer ends with the window.
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WS_POPUP,
            place.x,
            place.y,
            50,
            50,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        SetTimer(Some(window), 1, 1500, Some(close));
    }
    unsafe extern "system" fn close(
        window: windows::Win32::Foundation::HWND,
        _: u32,
        _: usize,
        _: u32,
    ) {
        // SAFETY: our own window.
        let _ = unsafe { DestroyWindow(window) };
    }
}
