//! The picture of the window. Every control of Windows on it copies its part from here.

#[cfg(any(debug_assertions, feature = "simulate"))]
use super::pixels::Pixels;
use super::pixels::properties;
#[cfg(any(debug_assertions, feature = "simulate"))]
use std::ffi::c_void;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::D2D1_ALPHA_MODE_IGNORE;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Gdi::*;
use windows::core::{Interface, Result};

pub struct Surface {
    context: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    #[cfg(any(debug_assertions, feature = "simulate"))]
    bits: *mut c_void,
    target: ID2D1DCRenderTarget,
    pub width: i32,
    pub height: i32,
}

impl Surface {
    pub fn new(direct2d: &ID2D1Factory, width: i32, height: i32) -> Result<Self> {
        // SAFETY: plain calls; every argument lives until its call returns, and `drop` frees
        // what is created here.
        unsafe {
            let context = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    // From top to bottom.
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0);
            let bitmap = match bitmap {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    let _ = DeleteDC(context);
                    return Err(error);
                }
            };
            let before = SelectObject(context, bitmap.into());
            let target = direct2d.CreateDCRenderTarget(&properties(D2D1_ALPHA_MODE_IGNORE));
            let target = match target {
                Ok(target) => target,
                Err(error) => {
                    free(context, bitmap, before);
                    return Err(error);
                }
            };
            Ok(Self {
                context,
                bitmap,
                before,
                #[cfg(any(debug_assertions, feature = "simulate"))]
                bits,
                target,
                width,
                height,
            })
        }
    }

    pub fn draw(
        &self,
        scale: f32,
        paint: impl FnOnce(&ID2D1RenderTarget) -> Result<()>,
    ) -> Result<()> {
        let all = RECT {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        };
        // SAFETY: plain calls on objects that `self` keeps.
        unsafe {
            self.target.BindDC(self.context, &all)?;
            // Like the application itself: colours at the edges of letters help only where
            // pixels are large.
            self.target.SetTextAntialiasMode(if scale < 1.5 {
                D2D1_TEXT_ANTIALIAS_MODE_DEFAULT
            } else {
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
            });
            self.target.BeginDraw();
            let painted = paint(&self.target.cast()?);
            self.target.EndDraw(None, None)?;
            painted
        }
    }

    /// Copies the part that begins at `x`, `y`.
    pub fn copy(&self, to: HDC, x: i32, y: i32, size: RECT) {
        // SAFETY: plain calls; `to` comes from Windows for the current message.
        unsafe {
            let _ = GdiFlush();
            let (width, height) = (size.right - size.left, size.bottom - size.top);
            let _ = BitBlt(to, 0, 0, width, height, Some(self.context), x, y, SRCCOPY);
        }
    }

    #[cfg(any(debug_assertions, feature = "simulate"))]
    pub fn pixels(&self) -> Pixels {
        let length = (self.width * self.height * 4) as usize;
        // SAFETY: Windows allocated this many bytes for the bitmap, which `self` keeps.
        let data = unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits.cast::<u8>(), length)
        };
        Pixels {
            width: self.width as u32,
            height: self.height as u32,
            data: data.to_vec(),
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: created in `new`, and used by nobody else.
        unsafe { free(self.context, self.bitmap, self.before) };
    }
}

/// # Safety
/// The objects must belong together and not be used afterwards.
unsafe fn free(context: HDC, bitmap: HBITMAP, before: HGDIOBJ) {
    // SAFETY: as the caller promises.
    unsafe {
        SelectObject(context, before);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(context);
    }
}
