//! Pictures in memory: drawn with Direct2D, or read from and written to files with WIC.

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, Result};

/// Blue, green, red and alpha of every pixel, colours multiplied by alpha.
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Pixels {
    pub fn bitmap(&self, target: &ID2D1RenderTarget) -> Result<ID2D1Bitmap> {
        // SAFETY: the data has `height` rows of `width` pixels and lives until the call returns.
        unsafe {
            target.CreateBitmap(
                D2D_SIZE_U {
                    width: self.width,
                    height: self.height,
                },
                Some(self.data.as_ptr().cast()),
                self.width * 4,
                &D2D1_BITMAP_PROPERTIES {
                    pixelFormat: format(D2D1_ALPHA_MODE_PREMULTIPLIED),
                    dpiX: 96.0,
                    dpiY: 96.0,
                },
            )
        }
    }
}

pub fn format(alpha: D2D1_ALPHA_MODE) -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: alpha,
    }
}

/// Without a graphics card: the same picture everywhere, and no driver that can fail.
pub fn properties(alpha: D2D1_ALPHA_MODE) -> D2D1_RENDER_TARGET_PROPERTIES {
    D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        pixelFormat: format(alpha),
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    }
}

#[derive(Clone)]
pub struct Studio {
    pub direct2d: ID2D1Factory,
    imaging: IWICImagingFactory,
}

impl Studio {
    /// The thread must have initialised COM.
    pub fn new() -> Result<Self> {
        // SAFETY: plain calls.
        unsafe {
            Ok(Self {
                direct2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                imaging: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
            })
        }
    }

    /// Draws on a transparent picture.
    pub fn draw(
        &self,
        width: u32,
        height: u32,
        paint: impl FnOnce(&ID2D1RenderTarget) -> Result<()>,
    ) -> Result<Pixels> {
        // SAFETY: plain calls; the buffer has the size that its rows need.
        unsafe {
            let bitmap = self.imaging.CreateBitmap(
                width,
                height,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapCacheOnLoad,
            )?;
            let target = self
                .direct2d
                .CreateWicBitmapRenderTarget(&bitmap, &properties(D2D1_ALPHA_MODE_PREMULTIPLIED))?;
            target.BeginDraw();
            target.Clear(None);
            let painted = paint(&target);
            target.EndDraw(None, None)?;
            painted?;
            let mut data = vec![0; (width * height * 4) as usize];
            bitmap.CopyPixels(std::ptr::null(), width * 4, &mut data)?;
            Ok(Pixels {
                width,
                height,
                data,
            })
        }
    }

    /// Reads a picture that is part of the program.
    pub fn decode(&self, file: &'static [u8]) -> Result<IWICBitmapSource> {
        // SAFETY: plain calls; the data is never freed.
        unsafe {
            let stream = self.imaging.CreateStream()?;
            stream.InitializeFromMemory(file)?;
            let frame = self
                .imaging
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?
                .GetFrame(0)?;
            let converted = self.imaging.CreateFormatConverter()?;
            converted.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            // Decoded once, not at every drawing.
            self.imaging
                .CreateBitmapFromSource(&converted, WICBitmapCacheOnLoad)?
                .cast()
        }
    }

    /// Writes an opaque picture as a PNG file.
    #[cfg(debug_assertions)]
    pub fn save(&self, pixels: &Pixels, path: &std::path::Path) -> Result<()> {
        use windows::Win32::Foundation::GENERIC_WRITE;
        use windows::core::HSTRING;
        // SAFETY: plain calls; every argument lives until its call returns.
        unsafe {
            let stream = self.imaging.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
            let encoder = self
                .imaging
                .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.ok_or(windows::Win32::Foundation::E_POINTER)?;
            frame.Initialize(None)?;
            frame.SetSize(pixels.width, pixels.height)?;
            let mut format = GUID_WICPixelFormat24bppBGR;
            frame.SetPixelFormat(&mut format)?;
            let opaque: Vec<u8> = pixels
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
                .collect();
            frame.WritePixels(pixels.height, pixels.width * 3, &opaque)?;
            frame.Commit()?;
            encoder.Commit()
        }
    }
}
