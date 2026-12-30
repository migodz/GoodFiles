//! Decodes and encodes whole pictures with the Windows Imaging Component.

use super::{Decoded, HIGH_QUALITY};
use crate::edit::change::upright;
use crate::edit::engine::Pixels;
use crate::pictures::isolated::headers::Header;
use crate::pictures::isolated::pixels::{self, fit};
use crate::pictures::isolated::platform::{
    File, Imaging, contents_of, dimensions, option, refused, space,
};
use gf_contracts::ErrorInfo;
use std::ptr::null;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Imaging::{
    GUID_ContainerFormatJpeg, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppRGBA, IWICBitmapFrameEncode,
    IWICBitmapSource, WICBitmapEncoderNoCache, WICConvertBitmapSource, WICJpegYCrCbSubsampling420,
    WICJpegYCrCbSubsampling444,
};
use windows::Win32::System::Com::StructuredStorage::IPropertyBag2;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{Interface, Result, w};

/// Lines that are handed to the encoder together.
const LINES: usize = 64;

pub fn decode(
    contents: &[u8],
    header: Option<Header>,
    place: Option<(u32, u32)>,
    step: u32,
) -> std::result::Result<Decoded, ErrorInfo> {
    let decode = || {
        let imaging = Imaging::new()?;
        let file = imaging.open(contents)?;
        let orientation = file.orientation(header)?;
        Ok((unturned(&imaging, &file, header, place, step)?, orientation))
    };
    let (decoded, orientation) = decode().map_err(refused)?;
    Ok(Decoded {
        pixels: upright(decoded.pixels, orientation)?,
        ..decoded
    })
}

/// Unlike the pictures for the screen, the values stay as they are in the file.
fn unturned(
    imaging: &Imaging,
    file: &File,
    header: Option<Header>,
    place: Option<(u32, u32)>,
    step: u32,
) -> Result<Decoded> {
    let size = dimensions(&file.frame)?;
    let part = header.filter(|whole| (whole.width, whole.height) != size);
    let animated = place.is_some() && part.is_some();
    if animated || imaging.is_for_print(&file.frame)? {
        return Ok(Decoded {
            pixels: colored(imaging.pixels(file, header, place, step)?),
            profile: None,
            converted: true,
        });
    }
    let target = fit(size.0, size.1, step);
    let source = match imaging.reduced(file, target) {
        Some(reduced) => reduced,
        None => file.frame.cast()?,
    };
    let pixels = if dimensions(&source)? == target {
        copy(&source)?
    } else {
        // SAFETY: Only asks for a value.
        let alpha = imaging.has_alpha(&unsafe { source.GetPixelFormat()? });
        colored(imaging.scaled(&source, target, alpha)?)
    };
    let profile = imaging.profile(&file.frame).and_then(|profile| {
        let mut length = 0;
        // SAFETY: The buffer has the length that the first call tells.
        unsafe {
            // Without a buffer it fails, but it tells the length.
            let _ = profile.GetProfileBytes(&mut [], &mut length);
            let mut bytes = vec![0; length as usize];
            profile.GetProfileBytes(&mut bytes, &mut length).ok()?;
            Some(bytes)
        }
    });
    Ok(Decoded {
        pixels,
        profile: profile.filter(|profile| !profile.is_empty()),
        converted: false,
    })
}

/// Computes the pixels without a second copy in between.
fn copy(source: &IWICBitmapSource) -> Result<Pixels> {
    // SAFETY: The object counts its references; the format is a constant.
    let source = unsafe { WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, source)? };
    let (width, height) = dimensions(&source)?;
    let (line, all) = space(width, height, 32)?;
    let mut data = vec![0; all];
    // SAFETY: The buffer is as long as the size and the length of a line say.
    unsafe { source.CopyPixels(null(), line, &mut data)? };
    Ok(Pixels {
        width,
        height,
        data,
    })
}

/// The same picture in the order red, green, blue.
fn colored(pixels: pixels::Pixels) -> Pixels {
    let data = match pixels.channels {
        4 => {
            let mut data = pixels.data;
            for pixel in data.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            data
        }
        _ => {
            let colors = pixels.data.as_chunks::<3>().0.iter();
            colors.flat_map(|&[b, g, r]| [r, g, b, 255]).collect()
        }
    };
    Pixels {
        width: pixels.width,
        height: pixels.height,
        data,
    }
}

/// A JPEG with this quality, or else a PNG.
pub fn encode(
    pixels: &Pixels,
    opaque: bool,
    quality: Option<u8>,
    alive: &dyn Fn(),
) -> std::result::Result<Vec<u8>, ErrorInfo> {
    let encode = || {
        let imaging = Imaging::new()?;
        let container = match quality {
            Some(_) => &GUID_ContainerFormatJpeg,
            None => &GUID_ContainerFormatPng,
        };
        // SAFETY: Pointers refer to local values that live through the calls. The options name
        // properties of the encoder with the types that it expects.
        unsafe {
            let stream = SHCreateMemStream(None).ok_or(E_FAIL)?;
            let encoder = imaging.factory().CreateEncoder(container, null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let (mut frame, mut options) = (None, None::<IPropertyBag2>);
            encoder.CreateNewFrame(&mut frame, &mut options)?;
            let frame = frame.ok_or(E_FAIL)?;
            if let (Some(quality), Some(options)) = (quality, &options) {
                let colors = match quality >= HIGH_QUALITY {
                    true => WICJpegYCrCbSubsampling444,
                    false => WICJpegYCrCbSubsampling420,
                };
                let share = VARIANT::from(f32::from(quality) / 100.0);
                options.Write(1, &option(w!("ImageQuality")), &share)?;
                let colors = VARIANT::from(colors.0 as u8);
                options.Write(1, &option(w!("JpegYCrCbSubsampling")), &colors)?;
            }
            frame.Initialize(options.as_ref())?;
            frame.SetSize(pixels.width, pixels.height)?;
            write(&frame, pixels, opaque, alive)?;
            frame.Commit()?;
            encoder.Commit()?;
            contents_of(&stream)
        }
    };
    encode().map_err(refused)
}

fn write(
    frame: &IWICBitmapFrameEncode,
    pixels: &Pixels,
    opaque: bool,
    alive: &dyn Fn(),
) -> Result<()> {
    let (format, channels) = match opaque {
        true => (GUID_WICPixelFormat24bppBGR, 3),
        false => (GUID_WICPixelFormat32bppBGRA, 4),
    };
    let mut accepted = format;
    // SAFETY: The format lives through the call.
    unsafe { frame.SetPixelFormat(&mut accepted)? };
    if accepted != format {
        return Err(E_FAIL.into());
    }
    let line = pixels.width as usize * 4;
    let mut lines = Vec::with_capacity(LINES * pixels.width as usize * channels);
    for part in pixels.data.chunks(LINES * line) {
        alive();
        lines.clear();
        let colors = part.as_chunks::<4>().0.iter();
        if opaque {
            lines.extend(colors.flat_map(|&[r, g, b, _]| [b, g, r]));
        } else {
            lines.extend(colors.flat_map(|&[r, g, b, alpha]| [b, g, r, alpha]));
        }
        let count = (part.len() / line) as u32;
        let length = pixels.width * channels as u32;
        // SAFETY: The buffer holds so many lines of this length.
        unsafe { frame.WritePixels(count, length, &lines)? };
    }
    Ok(())
}
