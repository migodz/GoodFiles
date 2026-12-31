//! The icon of the application on its windows: small in title bars, large in the switcher and
//! the taskbar. Windows would stretch one of another size, so it follows the scaling.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::LoadIconWithScaleDown;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, SendMessageW, WM_SETICON,
};
use windows::core::{PCWSTR, Result};

/// Number of the icon among the resources of the program, see `build/resources.rs`.
const ICON: PCWSTR = PCWSTR(std::ptr::without_provenance(1));

/// Gives a window its icons, again when its scaling has changed. Without them the window works
/// all the same.
pub fn apply(window: HWND) {
    for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        // SAFETY: plain calls on a window of this thread. The icons are never destroyed.
        unsafe {
            let size = GetSystemMetricsForDpi(metric, GetDpiForWindow(window));
            if let Ok(icon) = load(size) {
                let kind = WPARAM(kind as usize);
                SendMessageW(window, WM_SETICON, Some(kind), Some(LPARAM(icon as isize)));
            }
        }
    }
}

/// The icon with this many pixels. All windows share it until the process ends, because there
/// are only as many as there are scalings of the monitors.
fn load(size: i32) -> Result<usize> {
    static LOADED: Mutex<Option<HashMap<i32, usize>>> = Mutex::new(None);
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    let loaded = loaded.get_or_insert_default();
    if let Some(icon) = loaded.get(&size) {
        return Ok(*icon);
    }
    // SAFETY: plain calls.
    let icon = unsafe {
        let program: HINSTANCE = GetModuleHandleW(None)?.into();
        LoadIconWithScaleDown(Some(program), ICON, size, size)?.0 as usize
    };
    loaded.insert(size, icon);
    Ok(icon)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW};
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    use windows::Win32::System::LibraryLoader::{
        FindResourceExW, LoadResource, LockResource, SizeofResource,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetIconInfo, GetWindowRect, HICON, ICONINFO, RT_MANIFEST, RT_VERSION, WM_DPICHANGED,
        WM_GETICON,
    };
    use windows::core::{HSTRING, w};

    const ENGLISH: u16 = 0x0409;
    const CHINESE: u16 = 0x0804;

    /// Width in pixels of the icon that a window shows.
    pub fn shown(window: HWND, kind: u32) -> i32 {
        let mut info = ICONINFO::default();
        let mut bitmap = BITMAP::default();
        // SAFETY: plain calls; the structures live until they return.
        unsafe {
            let icon = SendMessageW(window, WM_GETICON, Some(WPARAM(kind as usize)), None);
            assert_ne!(icon.0, 0);
            GetIconInfo(HICON(icon.0 as *mut c_void), &mut info).unwrap();
            let target = Some((&raw mut bitmap).cast());
            GetObjectW(info.hbmColor.into(), size_of::<BITMAP>() as i32, target);
            let _ = DeleteObject(info.hbmColor.into());
            let _ = DeleteObject(info.hbmMask.into());
        }
        bitmap.bmWidth
    }

    /// A window takes the icons of its scaling when that changes.
    pub fn follow_scaling(window: HWND) {
        // SAFETY: plain calls; the area lives until they return.
        unsafe {
            let dpi = GetDpiForWindow(window);
            for kind in [ICON_SMALL, ICON_BIG] {
                let kind = Some(WPARAM(kind as usize));
                SendMessageW(window, WM_SETICON, kind, Some(LPARAM(0)));
                assert_eq!(SendMessageW(window, WM_GETICON, kind, None).0, 0);
            }
            let mut area = RECT::default();
            GetWindowRect(window, &mut area).unwrap();
            let both = WPARAM((dpi | dpi << 16) as usize);
            let area = LPARAM((&raw const area) as isize);
            SendMessageW(window, WM_DPICHANGED, Some(both), Some(area));
            for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
                assert_eq!(shown(window, kind), GetSystemMetricsForDpi(metric, dpi));
            }
        }
    }

    fn resource(kind: PCWSTR, language: u16) -> Vec<u8> {
        // SAFETY: plain calls. A resource stays in memory as long as the program.
        unsafe {
            let program = Some(GetModuleHandleW(None).unwrap());
            let found = FindResourceExW(program, kind, ICON, language);
            assert!(!found.is_invalid());
            let data = LockResource(LoadResource(program, found).unwrap());
            let size = SizeofResource(program, found) as usize;
            std::slice::from_raw_parts(data.cast(), size).to_vec()
        }
    }

    #[test]
    fn every_scaling_has_its_own_icon() {
        // Small and large, at 100% to 400%.
        for size in [16, 20, 24, 28, 32, 40, 48, 56, 64, 80, 96, 112, 128] {
            assert_eq!(load(size), load(size));
            assert_ne!(load(size), load(size + 1));
        }
    }

    #[test]
    fn the_program_has_a_manifest() {
        let manifest = String::from_utf8(resource(RT_MANIFEST, ENGLISH)).unwrap();
        assert!(manifest.contains("PerMonitorV2"));
        assert!(manifest.contains("longPathAware"));
    }

    #[test]
    fn the_program_tells_its_version_in_both_languages() {
        for language in [ENGLISH, CHINESE] {
            // The structure is only a part of what Windows makes of the file.
            assert!(!resource(RT_VERSION, language).is_empty());
        }
        let file = HSTRING::from(std::env::current_exe().unwrap().as_path());
        // SAFETY: the information lives as long as what is read from it.
        unsafe {
            let size = GetFileVersionInfoSizeW(&file, None);
            let mut info = vec![0_u8; size as usize];
            GetFileVersionInfoW(&file, None, size, info.as_mut_ptr().cast()).unwrap();
            let query = |name: &HSTRING| {
                let mut value = std::ptr::null_mut();
                let mut length = 0;
                let found = VerQueryValueW(info.as_ptr().cast(), name, &mut value, &mut length);
                assert!(found.as_bool(), "{name}");
                (value, length as usize)
            };
            let (fixed, _) = query(&HSTRING::from("\\"));
            let fixed = &*fixed.cast::<VS_FIXEDFILEINFO>();
            assert_eq!(fixed.dwSignature, 0xFEEF_04BD);
            let part = |text: &str| text.parse::<u32>().unwrap();
            assert_eq!(
                fixed.dwFileVersionMS >> 16,
                part(env!("CARGO_PKG_VERSION_MAJOR"))
            );
            assert_eq!(
                fixed.dwFileVersionMS & 0xFFFF,
                part(env!("CARGO_PKG_VERSION_MINOR"))
            );

            let (languages, _) = query(&HSTRING::from("\\VarFileInfo\\Translation"));
            let [language, page] = *languages.cast::<[u16; 2]>();
            let text = |name: &str| {
                let name = format!("\\StringFileInfo\\{language:04X}{page:04X}\\{name}");
                let (value, length) = query(&HSTRING::from(name));
                let value = std::slice::from_raw_parts(value.cast::<u16>(), length);
                String::from_utf16_lossy(value)
            };
            assert_eq!(text("FileDescription"), "GoodFiles\0");
            let version = format!("{}\0", env!("CARGO_PKG_VERSION"));
            assert_eq!(text("ProductVersion"), version);
        }
    }

    #[test]
    fn a_window_shows_icons_of_the_right_size() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
        };
        // SAFETY: plain calls on a window of this thread.
        unsafe {
            let (class, style) = (w!("STATIC"), WS_OVERLAPPEDWINDOW);
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                None,
                style,
                0,
                0,
                9,
                9,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            apply(window);
            let dpi = GetDpiForWindow(window);
            assert_eq!(
                shown(window, ICON_SMALL),
                GetSystemMetricsForDpi(SM_CXSMICON, dpi)
            );
            assert_eq!(
                shown(window, ICON_BIG),
                GetSystemMetricsForDpi(SM_CXICON, dpi)
            );
            DestroyWindow(window).unwrap();
        }
    }
}
