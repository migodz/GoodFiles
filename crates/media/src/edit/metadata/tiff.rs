//! TIFF files. They are written here and not by Windows, because their descriptions and their
//! pictures share one directory.

use super::exif::{Facts, Field, IPTC, PROFILE, Tiff, XMP};
use super::{Density, Metadata};
use crate::edit::engine::Pixels;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use gf_contracts::{ErrorCode, ErrorInfo};
use rayon::prelude::*;
use std::io::Write;

/// Bytes of the picture that are compressed together. Several parts are made at once.
const STRIP: usize = 1 << 20;
/// Layers of Photoshop.
const LAYERS: u16 = 37_724;

/// Whether there is more than one picture: further pages, or layers. True for what cannot be
/// read, which had better not be replaced.
pub fn has_more(file: &[u8]) -> bool {
    let first = Tiff::read(file).and_then(|tiff| tiff.first());
    first.is_none_or(|first| first.next != 0 || first.find(LAYERS).is_some())
}

/// Also of RAW files, which are built in the same way.
pub fn read(file: &[u8]) -> Metadata {
    let found = || {
        let tiff = Tiff::read(file)?;
        let first = tiff.first()?;
        let some = |tag| Some(tiff.bytes(first.find(tag)?).to_vec());
        let exif = tiff.facts()?.alone();
        Some(Metadata {
            density: exif.as_deref().and_then(density),
            exif,
            xmp: some(XMP),
            iptc: some(IPTC),
            profile: some(PROFILE),
            ..Metadata::default()
        })
    };
    found().unwrap_or_default()
}

/// From EXIF data, which always has the order of Intel here.
fn density(exif: &[u8]) -> Option<Density> {
    let tiff = Tiff::read(exif)?;
    let first = tiff.first()?;
    let side = |tag| {
        let (above, below) = tiff.bytes(first.find(tag)?).split_first_chunk()?;
        let above = u32::from_le_bytes(*above);
        let below = u32::from_le_bytes(*below.first_chunk()?);
        (above > 0 && below > 0).then(|| f64::from(above) / f64::from(below))
    };
    let per_metre = match tiff.number(first.find(296)?)? {
        2 => 1.0 / 0.0254,
        3 => 100.0,
        _ => return None,
    };
    Some(Density {
        across: side(282)? * per_metre,
        down: side(283)? * per_metre,
    })
}

/// Eight bits for each value, without loss. With a fourth channel only when it is needed.
pub fn write(pixels: &Pixels, opaque: bool, metadata: &Metadata) -> Result<Vec<u8>, ErrorInfo> {
    let channels = if opaque { 3 } else { 4 };
    let line = pixels.width as usize * 4;
    let rows = (STRIP / line).max(1);
    let strips: Vec<_> = pixels
        .data
        .par_chunks(rows * line)
        .map(|strip| pack(strip, line, channels))
        .collect::<std::io::Result<_>>()
        .map_err(|error| ErrorInfo::from_io(&error))?;
    let mut data = b"II*\0\0\0\0\0".to_vec();
    let mut starts = Vec::with_capacity(strips.len());
    for strip in &strips {
        starts.push(u32::try_from(data.len()).map_err(|_| ErrorCode::TooLarge)?);
        data.extend(strip);
        if !data.len().is_multiple_of(2) {
            data.push(0);
        }
    }
    let lengths: Vec<_> = strips.iter().map(|strip| strip.len() as u32).collect();
    let mut fields = vec![
        Field::longs(256, &[pixels.width]),
        Field::longs(257, &[pixels.height]),
        Field::shorts(258, &vec![8; channels]),
        // Compressed as ZIP files are, after subtracting the pixel on the left.
        Field::shorts(259, &[8]),
        Field::shorts(262, &[2]),
        Field::longs(273, &starts),
        Field::shorts(274, &[1]),
        Field::shorts(277, &[channels as u16]),
        Field::longs(278, &[rows as u32]),
        Field::longs(279, &lengths),
        Field::shorts(284, &[1]),
        Field::shorts(317, &[2]),
    ];
    if !opaque {
        fields.push(Field::shorts(338, &[2]));
    }
    for (tag, value) in [
        (XMP, &metadata.xmp),
        (IPTC, &metadata.iptc),
        (PROFILE, &metadata.profile),
    ] {
        if let Some(value) = value {
            fields.push(Field::bytes(tag, value.clone()));
        }
    }
    let mut facts = facts(metadata);
    if let Some(density) = &metadata.density {
        facts
            .main
            .retain(|field| !matches!(field.tag, 282 | 283 | 296));
        let side = |per_metre: f64| [(per_metre * 2.54).round() as u32, 100];
        for (tag, value) in [(282, density.across), (283, density.down)] {
            let field = Field::longs(tag, &side(value));
            // The same bytes as a fraction.
            facts.main.push(Field { kind: 5, ..field });
        }
        facts.main.push(Field::shorts(296, &[2]));
    }
    facts.append(fields, &mut data).ok_or(ErrorCode::TooLarge)?;
    Ok(data)
}

fn facts(metadata: &Metadata) -> Facts {
    let exif = metadata.exif.as_deref();
    let facts = exif.and_then(|exif| Tiff::read(exif)?.facts());
    facts.unwrap_or_default()
}

fn pack(strip: &[u8], line: usize, channels: usize) -> std::io::Result<Vec<u8>> {
    let mut packed = ZlibEncoder::new(Vec::with_capacity(strip.len() / 2), Compression::new(4));
    let mut row = vec![0; line / 4 * channels];
    for pixels in strip.chunks_exact(line) {
        let mut before = [0; 4];
        let pixels = pixels.as_chunks::<4>().0;
        for (out, pixel) in row.chunks_exact_mut(channels).zip(pixels) {
            for ((out, value), before) in out.iter_mut().zip(pixel).zip(&before) {
                *out = value.wrapping_sub(*before);
            }
            before = *pixel;
        }
        packed.write_all(&row)?;
    }
    packed.finish()
}
