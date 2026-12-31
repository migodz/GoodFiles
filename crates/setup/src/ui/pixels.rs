//! Pictures in memory: drawn with Direct2D, or read from and written to files with WIC.

use super::canvas::Canvas;
use super::theme::Color;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, Result};

/// Pixels in each direction for one of the result, where a picture is drawn larger first. On
/// screens with small pixels, fewer look the same and cost less.
pub fn detail(scale: f32) -> u32 {
    match scale {
        // Tests open many windows and look at none of the edges.
        _ if cfg!(test) => 1,
        ..1.5 => 4,
        _ => 3,
    }
}

/// Blue, green, red and alpha of every pixel, colours multiplied by alpha.
#[derive(Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl Pixels {
    pub fn filled(width: u32, height: u32, color: Color) -> Self {
        let part = |value: u8| (f32::from(value) * color.a).round() as u8;
        let pixel = [part(color.b), part(color.g), part(color.r), part(255)];
        Self {
            width,
            height,
            data: pixel.repeat((width * height) as usize),
        }
    }

    /// Every pixel becomes the average of a square of `detail` pixels to each side.
    pub fn shrunk(&self, detail: u32) -> Self {
        let (width, height) = (self.width / detail, self.height / detail);
        let count = detail * detail;
        let row = (self.width * 4) as usize;
        let detail = detail as usize;
        let mut data = Vec::with_capacity((width * height * 4) as usize);
        let mut sums = vec![0_u32; (width * 4) as usize];
        for rows in self.data.chunks_exact(row * detail) {
            sums.fill(0);
            for line in rows.chunks_exact(row) {
                let squares = line.chunks_exact(4 * detail);
                for (sum, square) in sums.as_chunks_mut::<4>().0.iter_mut().zip(squares) {
                    for pixel in square.as_chunks::<4>().0 {
                        for (sum, value) in sum.iter_mut().zip(pixel) {
                            *sum += u32::from(*value);
                        }
                    }
                }
            }
            data.extend(sums.iter().map(|sum| ((sum + count / 2) / count) as u8));
        }
        Self {
            width,
            height,
            data,
        }
    }

    /// Lays `top` over this picture of the same size, `down` pixels lower.
    pub fn cover(&mut self, top: &Self, down: i32, alpha: f32) {
        let row = (self.width * 4) as usize;
        let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
        let skip = |by: i32| usize::try_from(by).unwrap_or(0);
        let below = self.data.chunks_exact_mut(row).skip(skip(down));
        let above = top.data.chunks_exact(row).skip(skip(-down));
        for (below, above) in below.zip(above) {
            let pixels = above.as_chunks::<4>().0.iter();
            for (pixel, over) in below.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                let left = 255 - divide(u32::from(over[3]) * alpha);
                for (value, over) in pixel.iter_mut().zip(over) {
                    let sum = u32::from(*over) * alpha + u32::from(*value) * left;
                    *value = divide(sum).min(255) as u8;
                }
            }
        }
    }

    /// The rows from `first` up to `end`.
    pub fn rows(&self, first: u32, end: u32) -> Self {
        let row = (self.width * 4) as usize;
        let rows = self.data.chunks_exact(row);
        let count = (end - first) as usize;
        Self {
            width: self.width,
            height: end - first,
            data: rows
                .skip(first as usize)
                .take(count)
                .flatten()
                .copied()
                .collect(),
        }
    }

    /// Three box filters in each direction come close to the Gaussian one of CSS, whose
    /// deviation is given in pixels.
    pub fn blurred(mut self, deviation: f32) -> Self {
        let radius = (((4.0 * deviation * deviation + 1.0).sqrt() - 1.0) / 2.0).round() as usize;
        let (width, height) = (self.width as usize, self.height as usize);
        for _ in 0..3 {
            self.filter(radius, (height, width), (width, 1));
            self.filter(radius, (width, height), (1, width));
        }
        self
    }

    /// Takes the average of `radius` pixels to both sides, on `count` lines that begin `next`
    /// pixels from each other and have `length` pixels every `step`.
    fn filter(
        &mut self,
        radius: usize,
        (count, length): (usize, usize),
        (next, step): (usize, usize),
    ) {
        let size = 2 * radius as u32 + 1;
        // The pixels at the ends go on beyond the picture.
        let mut line = vec![[0_u8; 4]; length + 2 * radius];
        let pixels = self.data.as_chunks_mut::<4>().0;
        for start in (0..count).map(|index| index * next) {
            for (index, value) in line.iter_mut().enumerate() {
                let index = index.saturating_sub(radius).min(length - 1);
                *value = pixels[start + index * step];
            }
            let mut sums = [size / 2; 4];
            let (first, rest) = line.split_at(2 * radius);
            for pixel in first {
                for (sum, value) in sums.iter_mut().zip(pixel) {
                    *sum += u32::from(*value);
                }
            }
            for (index, (enters, leaves)) in rest.iter().zip(&line).enumerate() {
                for (sum, value) in sums.iter_mut().zip(enters) {
                    *sum += u32::from(*value);
                }
                pixels[start + index * step] = sums.map(|sum| (sum / size) as u8);
                for (sum, value) in sums.iter_mut().zip(leaves) {
                    *sum -= u32::from(*value);
                }
            }
        }
    }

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

/// `value / 255`, rounded, for products of two bytes.
fn divide(value: u32) -> u32 {
    let value = value + 128;
    (value + (value >> 8)) >> 8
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

pub fn direct2d() -> Result<ID2D1Factory> {
    // SAFETY: a plain call.
    unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }
}

impl Studio {
    /// The thread must have initialised COM.
    pub fn new() -> Result<Self> {
        // SAFETY: plain calls.
        unsafe {
            Ok(Self {
                direct2d: direct2d()?,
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

    /// Draws every edge smoothly, whatever its direction, by drawing larger than needed. In
    /// `paint`, lengths are those at 100% scaling and edges snap to the pixels of the result.
    pub fn draw_smoothly(
        &self,
        width: u32,
        height: u32,
        scale: f32,
        paint: impl FnOnce(&Canvas) -> Result<()>,
    ) -> Result<Pixels> {
        let detail = detail(scale);
        let large = self.draw(width * detail, height * detail, |target| {
            paint(&Canvas::larger(target, scale, detail as f32)?)
        })?;
        Ok(large.shrunk(detail))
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
    #[cfg(any(debug_assertions, feature = "simulate"))]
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
