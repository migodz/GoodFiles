//! The picture of the window on the taskbar and in Alt+Tab, drawn like everything else.

use super::canvas::{Canvas, Rect};
use super::pixels::{Pixels, Studio};
use super::theme;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, HICON, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, SendMessageW,
    WM_SETICON,
};
use windows::core::Result;

/// Sizes at 100% scaling. The taskbar takes the large one and makes it smaller.
const SIZES: [(u32, u32); 2] = [(ICON_SMALL, 16), (ICON_BIG, 32)];

/// The icons stay until the program ends.
pub fn set(window: HWND, studio: &Studio) -> Result<()> {
    // SAFETY: a plain call.
    let dpi = unsafe { GetDpiForSystem() }.max(96);
    for (kind, size) in SIZES {
        let icon = icon(&draw(studio, size * dpi / 96)?)?;
        // SAFETY: a plain call on the window of this thread.
        unsafe {
            SendMessageW(
                window,
                WM_SETICON,
                Some(WPARAM(kind as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
    }
    Ok(())
}

/// The logo on a white tile, which stands out on every taskbar.
fn draw(studio: &Studio, size: u32) -> Result<Pixels> {
    const TILE: f32 = 16.0;
    studio.draw(size, size, |target| {
        let canvas = Canvas::new(target, size as f32 / TILE)?;
        let tile = Rect::new(0.0, 0.0, TILE, TILE);
        canvas.fill(tile, 3.6, theme::LIGHT.content)?;
        canvas.outline(tile, 3.6, 0.5, theme::LIGHT.ring)?;
        canvas.logo(2.5, 2.5, 11.0, theme::LIGHT.text)
    })
}

fn icon(pixels: &Pixels) -> Result<HICON> {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: pixels.width as i32,
        // Counts the mask too, which follows the picture.
        biHeight: pixels.height as i32 * 2,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    // SAFETY: a structure of numbers without gaps.
    let header = unsafe {
        std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of_val(&header))
    };
    let mut data = header.to_vec();
    // From bottom to top, with colours that are not multiplied by alpha.
    for row in pixels.data.chunks_exact(pixels.width as usize * 4).rev() {
        for pixel in row.as_chunks::<4>().0 {
            let alpha = u32::from(pixel[3]);
            let plain = |value: u8| (u32::from(value) * 255 / alpha.max(1)).min(255) as u8;
            data.extend([plain(pixel[0]), plain(pixel[1]), plain(pixel[2]), pixel[3]]);
        }
    }
    // Alpha takes the place of the mask, whose rows end at multiples of four bytes.
    let mask = pixels.width.div_ceil(32) * 4 * pixels.height;
    data.resize(data.len() + mask as usize, 0);
    // SAFETY: the data is complete and lives until the call returns.
    unsafe {
        CreateIconFromResourceEx(
            &data,
            true,
            0x0003_0000,
            pixels.width as i32,
            pixels.height as i32,
            LR_DEFAULTCOLOR,
        )
    }
}
