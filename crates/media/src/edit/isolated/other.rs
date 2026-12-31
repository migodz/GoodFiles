//! Stands in for the encoders and decoders of Windows on other systems, where only development
//! and tests run. Knows JPEG, PNG and the TIFF files that this module writes.

use super::{Decoded, HIGH_QUALITY};
use crate::edit::change::upright;
use crate::edit::engine::{self, Pixels};
use crate::pictures::contents::Format;
use crate::pictures::isolated::headers::Header;
use gf_contracts::media::ImageEdit;
use gf_contracts::{ErrorCode, ErrorInfo};
use jpeg_encoder::{ColorType, SamplingFactor};
use std::io::Cursor;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

fn damaged<T>(_: T) -> ErrorInfo {
    ErrorCode::Corrupt.into()
}

pub fn decode(
    contents: &[u8],
    header: Option<Header>,
    _: Option<(u32, u32)>,
    step: u32,
) -> Result<Decoded, ErrorInfo> {
    behave(contents);
    let (pixels, converted) = match Format::of(contents) {
        Some(Format::Jpeg) => jpeg(contents)?,
        Some(Format::Png) => (png(contents)?, false),
        Some(Format::Tiff) => (tiff(contents).ok_or(ErrorCode::Unsupported)?, false),
        _ => return Err(ErrorCode::Unsupported.into()),
    };
    let longer = pixels.width.max(pixels.height);
    let mut smaller = ImageEdit::default();
    if longer > step {
        match pixels.width >= pixels.height {
            true => smaller.output_width = Some(step),
            false => smaller.output_height = Some(step),
        }
    }
    let pixels = match longer > step {
        true => engine::render(&pixels, &smaller, 1.0)?,
        false => pixels,
    };
    Ok(Decoded {
        pixels: upright(pixels, header.map_or(1, |header| header.orientation))?,
        profile: None,
        converted,
    })
}

fn jpeg(contents: &[u8]) -> Result<(Pixels, bool), ErrorInfo> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(contents), options);
    decoder.decode_headers().map_err(damaged)?;
    let inks = decoder.info().is_some_and(|info| info.components == 4);
    let data = decoder.decode().map_err(damaged)?;
    let (width, height) = decoder.dimensions().ok_or(ErrorCode::Corrupt)?;
    let pixels = Pixels {
        width: width as u32,
        height: height as u32,
        data,
    };
    Ok((pixels, inks))
}

fn png(contents: &[u8]) -> Result<Pixels, ErrorInfo> {
    let mut decoder = png::Decoder::new(Cursor::new(contents));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(damaged)?;
    let mut data = vec![0; reader.output_buffer_size().ok_or(ErrorCode::TooLarge)?];
    let info = reader.next_frame(&mut data).map_err(damaged)?;
    data.truncate(info.buffer_size());
    let data = match info.color_type {
        png::ColorType::Rgba => data,
        png::ColorType::Rgb => with_alpha(data.as_chunks::<3>().0),
        png::ColorType::GrayscaleAlpha => {
            let pairs = data.as_chunks::<2>().0.iter();
            pairs.flat_map(|&[v, alpha]| [v, v, v, alpha]).collect()
        }
        _ => data.iter().flat_map(|&v| [v, v, v, 255]).collect(),
    };
    Ok(Pixels {
        width: info.width,
        height: info.height,
        data,
    })
}

fn with_alpha(colors: &[[u8; 3]]) -> Vec<u8> {
    colors
        .iter()
        .flat_map(|&[r, g, b]| [r, g, b, 255])
        .collect()
}

/// As `metadata::write_tiff` makes them.
fn tiff(contents: &[u8]) -> Option<Pixels> {
    use crate::edit::metadata::Tiff;
    use std::io::Read;
    let tiff = Tiff::read(contents)?;
    let first = tiff.first()?;
    let number = |tag| tiff.number(first.find(tag)?);
    let (width, height, channels) = (number(256)?, number(257)?, number(277)? as usize);
    if number(259)? != 8 || number(317)? != 2 || !tiff.is_little() {
        return None;
    }
    let list = |tag| {
        let values = tiff.bytes(first.find(tag)?).as_chunks::<4>().0.iter();
        Some(values.map(|&value| u32::from_le_bytes(value) as usize))
    };
    let mut data = Vec::new();
    for (start, length) in list(273)?.zip(list(279)?) {
        let strip = contents.get(start..start + length)?;
        let mut rows = Vec::new();
        let mut packed = flate2::read::ZlibDecoder::new(strip);
        packed.read_to_end(&mut rows).ok()?;
        for row in rows.chunks_exact(width as usize * channels) {
            let mut before = [0, 0, 0, if channels == 3 { 255_u8 } else { 0 }];
            for pixel in row.chunks_exact(channels) {
                for (before, value) in before.iter_mut().zip(pixel) {
                    *before = before.wrapping_add(*value);
                }
                data.extend(before);
            }
        }
    }
    (data.len() == width as usize * height as usize * 4).then_some(Pixels {
        width,
        height,
        data,
    })
}

/// A JPEG with this quality, or else a PNG.
pub fn encode(
    pixels: &Pixels,
    opaque: bool,
    quality: Option<u8>,
    _: &dyn Fn(),
) -> Result<Vec<u8>, ErrorInfo> {
    let mut file = Vec::new();
    let failed = |_| ErrorInfo::from(ErrorCode::Internal);
    let Some(quality) = quality else {
        let mut encoder = png::Encoder::new(&mut file, pixels.width, pixels.height);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_color(if opaque {
            png::ColorType::Rgb
        } else {
            png::ColorType::Rgba
        });
        let colors: Vec<u8>;
        let data = if opaque {
            let pixels = pixels.data.as_chunks::<4>().0.iter();
            colors = pixels.flat_map(|&[r, g, b, _]| [r, g, b]).collect();
            &colors
        } else {
            &pixels.data
        };
        let failed = |_| ErrorInfo::from(ErrorCode::Internal);
        let mut writer = encoder.write_header().map_err(failed)?;
        writer.write_image_data(data).map_err(failed)?;
        writer.finish().map_err(failed)?;
        return Ok(file);
    };
    let mut encoder = jpeg_encoder::Encoder::new(&mut file, quality);
    encoder.set_sampling_factor(match quality >= HIGH_QUALITY {
        true => SamplingFactor::F_1_1,
        false => SamplingFactor::F_2_2,
    });
    let side = |side: u32| u16::try_from(side).map_err(|_| ErrorCode::TooLarge);
    let (width, height) = (side(pixels.width)?, side(pixels.height)?);
    encoder
        .encode(&pixels.data, width, height, ColorType::Rgba)
        .map_err(failed)?;
    Ok(file)
}

/// Tests need files that take long or end the process.
fn behave(contents: &[u8]) {
    if contents.ends_with(b"gf-test:slow") {
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
    if contents.ends_with(b"gf-test:crash") {
        std::process::abort();
    }
}
