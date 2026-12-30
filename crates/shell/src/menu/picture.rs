//! Pictures of menu entries, which come in every format that Windows ever had.

use super::open::message;
use crate::icon;
use std::ffi::c_void;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDIBits, GetObjectW, HBITMAP, HDC,
    SelectObject,
};
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODA_DRAWENTIRE, ODS_DEFAULT, ODT_MENU,
};
use windows::Win32::UI::Shell::IContextMenu;
use windows::Win32::UI::WindowsAndMessaging::{
    HBMMENU_CALLBACK, HMENU, MENUITEMINFOW, WM_DRAWITEM, WM_MEASUREITEM,
};

/// Larger ones are no icons.
const MOST: i32 = 256;
/// For those that the extension draws itself, on screens with up to 200% scaling.
const DRAWN: std::ops::RangeInclusive<u32> = 8..=64;

/// The icon of an entry as an address that a page can show.
pub fn of(verbs: &IContextMenu, menu: HMENU, item: &MENUITEMINFOW) -> Option<String> {
    let picture = if item.hbmpItem == HBMMENU_CALLBACK {
        drawn(verbs, menu, item)
    } else {
        // Small numbers stand for the buttons of windows. Older extensions set only the mark
        // of an entry that is not checked.
        let bitmaps = [item.hbmpItem, item.hbmpUnchecked];
        let real = |bitmap: &HBITMAP| bitmap.0 as usize > 11;
        bitmaps.into_iter().find(real).and_then(pixels)
    };
    let mut picture = picture?;
    picture.finish();
    icon::of_pixels(picture.width, picture.height, &picture.bytes)
}

struct Picture {
    width: u32,
    height: u32,
    /// Blue, green, red and opacity, from the top.
    bytes: Vec<u8>,
}

impl Picture {
    fn pixels(&mut self) -> &mut [[u8; 4]] {
        self.bytes.as_chunks_mut().0
    }

    /// From colours that contain the opacity already, or from a picture without any, to
    /// independent colours and opacity.
    fn finish(&mut self) {
        let width = self.width as usize;
        let pixels = self.pixels();
        if pixels.iter().all(|pixel| pixel[3] == 0) {
            // The ground of such pictures has the colour that menus once had.
            let last = pixels.len().saturating_sub(1);
            let corners = [0, width - 1, last.saturating_sub(width - 1), last];
            let ground = corners.map(|at| pixels.get(at).copied().unwrap_or_default());
            let keyed = ground.iter().all(|corner| *corner == ground[0]);
            for pixel in pixels {
                pixel[3] = if keyed && *pixel == ground[0] { 0 } else { 255 };
            }
            return;
        }
        for pixel in pixels {
            let opacity = u32::from(pixel[3]);
            for colour in &mut pixel[..3] {
                let whole = (u32::from(*colour) * 255 + opacity / 2).checked_div(opacity);
                *colour = whole.unwrap_or(0).min(255) as u8;
            }
        }
    }
}

fn header(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // From the top.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

struct Memory(HDC);

impl Memory {
    fn new() -> Option<Self> {
        // SAFETY: a plain call.
        let memory = unsafe { CreateCompatibleDC(None) };
        (!memory.is_invalid()).then_some(Self(memory))
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: our own, which nothing uses after this.
        let _ = unsafe { DeleteDC(self.0) };
    }
}

fn pixels(bitmap: HBITMAP) -> Option<Picture> {
    let mut about = BITMAP::default();
    let memory = Memory::new()?;
    // SAFETY: the structures live until the calls return, and the buffer has the size that the
    // header describes. A handle that is no bitmap is refused.
    unsafe {
        let size = size_of::<BITMAP>() as i32;
        if GetObjectW(bitmap.into(), size, Some((&raw mut about).cast())) == 0 {
            return None;
        }
        let (width, height) = (about.bmWidth, about.bmHeight.abs());
        if !(1..=MOST).contains(&width) || !(1..=MOST).contains(&height) {
            return None;
        }
        let mut bytes = vec![0; (width * height * 4) as usize];
        let mut header = header(width, height);
        let rows = GetDIBits(
            memory.0,
            bitmap,
            0,
            height as u32,
            Some(bytes.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        );
        (rows == height).then_some(Picture {
            width: width as u32,
            height: height as u32,
            bytes,
        })
    }
}

/// Lets the extension draw on black and on white: the difference is the opacity, which it does
/// not tell.
fn drawn(verbs: &IContextMenu, menu: HMENU, item: &MENUITEMINFOW) -> Option<Picture> {
    let mut size = MEASUREITEMSTRUCT {
        CtlType: ODT_MENU,
        itemID: item.wID,
        itemData: item.dwItemData,
        ..Default::default()
    };
    let place = LPARAM(&raw mut size as isize);
    message(verbs, WM_MEASUREITEM, WPARAM(0), place)?;
    let (width, height) = (size.itemWidth, size.itemHeight);
    if !DRAWN.contains(&width) || !DRAWN.contains(&height) {
        return None;
    }
    let on = |ground| drawn_on(verbs, menu, item, (width as i32, height as i32), ground);
    let (mut black, white) = (on(0)?, on(255)?);
    for (black, white) in black
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(white.as_chunks::<4>().0)
    {
        black[3] = 255 - white[1].saturating_sub(black[1]);
    }
    if black.iter().all(|&byte| byte == 0) {
        return None;
    }
    Some(Picture {
        width,
        height,
        bytes: black,
    })
}

fn drawn_on(
    verbs: &IContextMenu,
    menu: HMENU,
    item: &MENUITEMINFOW,
    (width, height): (i32, i32),
    ground: u8,
) -> Option<Vec<u8>> {
    let memory = Memory::new()?;
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: the bitmap has as many bytes as are read and written here, and lives until it is
    // deleted at the end; the structure lives until the message has been handled.
    unsafe {
        let header = header(width, height);
        let bitmap = CreateDIBSection(None, &header, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let length = (width * height * 4) as usize;
        std::ptr::write_bytes(bits.cast::<u8>(), ground, length);
        let before = SelectObject(memory.0, bitmap.into());
        let order = DRAWITEMSTRUCT {
            CtlType: ODT_MENU,
            itemID: item.wID,
            itemAction: ODA_DRAWENTIRE,
            itemState: ODS_DEFAULT,
            hwndItem: HWND(menu.0),
            hDC: memory.0,
            rcItem: RECT {
                right: width,
                bottom: height,
                ..Default::default()
            },
            itemData: item.dwItemData,
            ..Default::default()
        };
        let drawn = message(
            verbs,
            WM_DRAWITEM,
            WPARAM(0),
            LPARAM(&raw const order as isize),
        );
        let _ = GdiFlush();
        let bytes = std::slice::from_raw_parts(bits.cast::<u8>(), length).to_vec();
        SelectObject(memory.0, before);
        let _ = DeleteObject(bitmap.into());
        drawn.map(|_| bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(pixels: &[[u8; 4]]) -> Picture {
        Picture {
            width: 2,
            height: (pixels.len() / 2) as u32,
            bytes: pixels.concat(),
        }
    }

    #[test]
    fn colours_become_independent_of_their_opacity() {
        let mut half = picture(&[[64, 0, 128, 128], [0, 0, 0, 0]]);
        half.finish();
        assert_eq!(half.pixels(), [[128, 0, 255, 128], [0, 0, 0, 0]]);
        // Colours that are brighter than possible stay within bounds.
        let mut wrong = picture(&[[200, 0, 0, 10], [0, 0, 0, 255]]);
        wrong.finish();
        assert_eq!(wrong.pixels(), [[255, 0, 0, 10], [0, 0, 0, 255]]);
    }

    #[test]
    fn the_ground_of_an_old_picture_becomes_transparent() {
        let (ground, ink) = ([255, 255, 255, 0], [0, 0, 200, 0]);
        let mut old = Picture {
            width: 3,
            height: 3,
            bytes: [
                ground, ground, ground, ground, ink, ground, ground, ground, ground,
            ]
            .concat(),
        };
        old.finish();
        let pixels = old.pixels();
        assert_eq!((pixels[0][3], pixels[4]), (0, [0, 0, 200, 255]));
        // Without a common ground, everything is part of the picture.
        let mut full = picture(&[ground, ink, ink, ground]);
        full.finish();
        assert!(full.pixels().iter().all(|pixel| pixel[3] == 255));
    }
}
