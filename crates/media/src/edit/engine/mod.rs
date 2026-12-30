//! Picture edits: turning, straightening, cropping, light, color and detail.
//!
//! Works on pixels in memory. Others read and write the files, so that the preview in the
//! editor and the saved picture come from the same [`render`].

mod color;
mod detail;
mod geometry;
mod resample;
mod suggest;
#[cfg(test)]
mod tests;

pub use geometry::{size_after, size_before_crop};
pub use suggest::suggest;

use color::Color;
use detail::Detail;
use geometry::Geometry;
use gf_contracts::media::{Adjustments, Histogram, ImageEdit};
use gf_contracts::{ErrorCode, ErrorInfo};
use rayon::prelude::*;
use resample::Sampler;

/// A picture as RGBA with 8 bits each, in sRGB or in a space whose values are spaced alike,
/// such as Display P3. Alpha is not multiplied into the colors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    /// Row by row from the top, without gaps.
    pub data: Vec<u8>,
}

impl Pixels {
    fn check(&self) -> Result<(), ErrorInfo> {
        let bytes = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4));
        if self.width == 0 || self.height == 0 || bytes != Some(self.data.len()) {
            return Err(ErrorCode::InvalidRequest.into());
        }
        Ok(())
    }

    pub fn opaque(&self) -> bool {
        self.data
            .par_chunks(1 << 20)
            .all(|part| part.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255))
    }

    /// For formats without transparency.
    pub fn put_on_white(&mut self) {
        self.data.par_chunks_mut(1 << 20).for_each(|part| {
            for [colors @ .., alpha] in part.as_chunks_mut::<4>().0 {
                let opaque = u32::from(*alpha);
                for color in colors {
                    let sum = u32::from(*color) * opaque + 255 * (255 - opaque);
                    *color = ((sum + 127) / 255) as u8;
                }
                *alpha = 255;
            }
        });
    }
}

/// Rows of the picture that is being made, one plane per channel, from 0 to 1.
#[derive(Default)]
struct Band {
    width: usize,
    planes: [Vec<f32>; 4],
}

impl Band {
    fn resize(&mut self, width: usize, rows: usize) {
        self.width = width;
        for plane in &mut self.planes {
            plane.resize(width * rows, 0.0);
        }
    }

    /// Red, green, blue and alpha of one row.
    fn row(&mut self, row: usize) -> [&mut [f32]; 4] {
        let range = row * self.width..(row + 1) * self.width;
        self.planes
            .each_mut()
            .map(|plane| &mut plane[range.clone()])
    }
}

/// Memory that one thread uses again for each band.
#[derive(Default)]
struct Scratch {
    band: Band,
    sampler: resample::Scratch,
    color: color::Scratch,
    detail: detail::Scratch,
}

/// Makes the edited picture.
///
/// `scale` is the size of `source` relative to the original, 1 for the original itself.
/// Sharpening and noise reduction shrink with it, so that a reduced preview looks like the
/// saved picture seen from the same distance. A preview is never larger than what `source` has
/// to show, so an enlargement with `output_width` only appears in the saved picture.
///
/// Values outside of their range are limited, those that are not numbers ignored. Fails with
/// `InvalidRequest` for a crop without any pixels and with `TooLarge` when the result would
/// exceed [`geometry::LONGEST_SIDE`] or [`geometry::MOST_PIXELS`].
pub fn render(source: &Pixels, edit: &ImageEdit, scale: f32) -> Result<Pixels, ErrorInfo> {
    source.check()?;
    let geometry = Geometry::new(source.width, source.height, edit, scale)?;
    let (width, height) = (geometry.output.0 as usize, geometry.output.1 as usize);
    let adjust = limited(&edit.adjust);
    let color = Color::new(&adjust);
    let detail = Detail::new(&adjust, &geometry);
    let mut data = vec![0; width * height * 4];

    if let (Some(orientation), None, None) = (geometry.exact(), &color, &detail) {
        let rows = data.par_chunks_mut(width * 4).enumerate();
        rows.for_each(|(y, row)| orientation.copy_row(source, y, row));
        return Ok(geometry.pixels(data));
    }

    let opaque = source.opaque();
    let sampler = Sampler::new(source, &geometry, opaque);
    let detail = detail.unwrap_or_default();
    let (before, around) = (detail.sharpen_margin(), detail.margin());
    // Bands overlap by the reach of the filters; higher ones repeat less work.
    let rows = (around * 6).max(32);
    let bands = data.par_chunks_mut(rows * width * 4).enumerate();
    bands.for_each_init(Scratch::default, |scratch, (index, out)| {
        let core = index * rows..(index * rows + out.len() / (width * 4));
        let widened = |by: usize| core.start.saturating_sub(by)..(core.end + by).min(height);
        let (loaded, colored) = (widened(around), widened(before));
        let band = &mut scratch.band;
        band.resize(width, loaded.len());
        sampler.fill(loaded.clone(), band, &mut scratch.sampler);
        detail.reduce_noise(band, opaque, &mut scratch.detail);
        if let Some(color) = &color {
            for y in colored.clone() {
                let [red, green, blue, _] = band.row(y - loaded.start);
                color.apply([red, green, blue], &mut scratch.color);
            }
        }
        let inside = |y: usize| y - loaded.start;
        let core = inside(core.start)..inside(core.end);
        let colored = inside(colored.start)..inside(colored.end);
        detail.sharpen(band, colored, core.clone(), opaque, &mut scratch.detail);
        for (y, out) in core.zip(out.chunks_exact_mut(width * 4)) {
            store(band.row(y), out);
        }
    });
    Ok(geometry.pixels(data))
}

fn store(planes: [&mut [f32]; 4], out: &mut [u8]) {
    let [red, green, blue, alpha] = planes;
    let colors = red
        .iter()
        .zip(green.iter())
        .zip(blue.iter().zip(alpha.iter()));
    for (out, ((r, g), (b, a))) in out.as_chunks_mut::<4>().0.iter_mut().zip(colors) {
        for (out, value) in out.iter_mut().zip([r, g, b, a]) {
            *out = (value * 255.0 + 0.5) as u8;
        }
    }
}

fn limited(adjust: &Adjustments) -> Adjustments {
    let value = |value: f32| limit(value, 1.0);
    Adjustments {
        exposure: value(adjust.exposure),
        contrast: value(adjust.contrast),
        highlights: value(adjust.highlights),
        shadows: value(adjust.shadows),
        whites: value(adjust.whites),
        blacks: value(adjust.blacks),
        temperature: value(adjust.temperature),
        tint: value(adjust.tint),
        vibrance: value(adjust.vibrance),
        saturation: value(adjust.saturation),
        sharpen: value(adjust.sharpen),
        denoise: value(adjust.denoise),
    }
}

/// What is not a number counts as 0, which changes nothing.
fn limit(value: f32, most: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-most, most)
    } else {
        0.0
    }
}

/// Counts the values of each channel and of the brightness, without pixels that are fully
/// transparent. All four are relative to the same highest number, so that they can be compared.
pub fn histogram(pixels: &Pixels) -> Histogram {
    let counts = counts(&pixels.data);
    let highest = counts.iter().flatten().copied().max().unwrap_or(0).max(1);
    let [red, green, blue, luminance] = counts.map(|channel| {
        let relative = |count: u32| (f64::from(count) / f64::from(highest)) as f32;
        channel.into_iter().map(relative).collect()
    });
    Histogram {
        red,
        green,
        blue,
        luminance,
    }
}

fn counts(data: &[u8]) -> [[u32; 256]; 4] {
    // In parts of 65,536, which together are exactly one.
    let weight = |part: f32| (part * 65_536.0).round() as u32;
    let (red, green) = (weight(color::RED), weight(color::GREEN));
    let blue = 65_536 - red - green;
    let none = || [[0u32; 256]; 4];
    data.par_chunks(1 << 20)
        .fold(none, |mut counts, part| {
            for &[r, g, b, alpha] in part.as_chunks::<4>().0 {
                if alpha == 0 {
                    continue;
                }
                let light = u32::from(r) * red + u32::from(g) * green + u32::from(b) * blue;
                let light = (light + 32_768) >> 16;
                let values = [r.into(), g.into(), b.into(), light as usize];
                for (channel, value) in counts.iter_mut().zip(values) {
                    channel[value] += 1;
                }
            }
            counts
        })
        .reduce(none, |mut all, part| {
            for (all, part) in all.iter_mut().flatten().zip(part.iter().flatten()) {
                *all += part;
            }
            all
        })
}
