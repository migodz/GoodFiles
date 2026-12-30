//! Sharpening and noise reduction.
//!
//! Both work on what the eye sees as detail in the whole picture: their reach follows the size
//! of the original and shrinks with a preview.

use super::Band;
use super::color::{BLUE, GREEN, RED, larger, smaller};
use super::geometry::Geometry;
use gf_contracts::media::Adjustments;
use std::ops::Range;

/// How far the filters reach in the result, whatever its size.
const MOST_REACH: f32 = 12.0;

#[derive(Default)]
pub(super) struct Detail {
    sharpen: f32,
    /// Weights from the center to one side.
    blur: Vec<f32>,
    denoise: f32,
    /// Half the width of the square that noise is averaged over.
    radius: f32,
}

/// Values of a pixel that are averaged at the same time.
type Sums = [f32; 8];

#[derive(Default)]
pub(super) struct Scratch {
    sums: Vec<Sums>,
    averages: Vec<Sums>,
    columns: Vec<Sums>,
    brightness: Vec<f32>,
    blurred: Vec<f32>,
    weight: Vec<f32>,
    line: Vec<f32>,
}

impl Detail {
    /// `None` when nothing changes.
    pub fn new(adjust: &Adjustments, geometry: &Geometry) -> Option<Self> {
        let denoise = adjust.denoise.max(0.0);
        if adjust.sharpen == 0.0 && denoise == 0.0 {
            return None;
        }
        // Single pixels of a large photo are neither sharp nor visible as such.
        let grain = (geometry.original / 2500.0).clamp(0.8, 3.0) * geometry.density;
        let spread = if adjust.sharpen < 0.0 { 1.6 } else { 1.0 };
        let spread = (grain * spread).clamp(0.1, MOST_REACH / 3.0);
        Some(Self {
            sharpen: adjust.sharpen,
            blur: if adjust.sharpen == 0.0 {
                vec![]
            } else {
                bell(spread)
            },
            denoise,
            radius: (grain * 2.0).min(MOST_REACH / 2.0),
        })
    }

    /// Rows above and below that sharpening needs.
    pub fn sharpen_margin(&self) -> usize {
        self.blur.len().saturating_sub(1)
    }

    /// Rows above and below that both need.
    pub fn margin(&self) -> usize {
        let noise = if self.denoise > 0.0 {
            2 * (self.radius as usize + 1)
        } else {
            0
        };
        self.sharpen_margin() + noise
    }

    /// Guided filter: within a small square, each value becomes a straight line over the
    /// brightness. Where the brightness hardly varies, that is the average; at an edge, the
    /// line follows the edge. Values of `denoise` below 0 have no effect.
    pub fn reduce_noise(&self, band: &mut Band, opaque: bool, scratch: &mut Scratch) {
        if self.denoise <= 0.0 {
            return;
        }
        let width = band.width;
        let [red, green, blue, alpha] = &mut band.planes;
        let Scratch {
            sums,
            averages,
            columns,
            ..
        } = scratch;
        sums.clear();
        let colors = red
            .iter()
            .zip(green.iter())
            .zip(blue.iter().zip(alpha.iter()));
        sums.extend(colors.map(|((&r, &g), (&b, &a))| {
            let y = RED * r + GREEN * g + BLUE * b;
            let (warm, cold) = (r - y, b - y);
            [y, y * y, warm, y * warm, cold, y * cold, a, 0.0]
        }));
        averages.resize(sums.len(), [0.0; 8]);
        average(sums, averages, columns, width, self.radius);
        // Differences in brightness below these count as noise.
        let light = (0.07 * self.denoise).powi(2);
        let color = (0.02 + 0.08 * self.denoise).powi(2);
        for value in averages.iter_mut() {
            let [y, yy, warm, y_warm, cold, y_cold, a, _] = *value;
            let variance = larger(0.0, yy - y * y);
            let slope = variance / (variance + light);
            let warm_slope = (y_warm - y * warm) / (variance + color);
            let cold_slope = (y_cold - y * cold) / (variance + color);
            *value = [
                slope,
                y - slope * y,
                warm_slope,
                warm - warm_slope * y,
                cold_slope,
                cold - cold_slope * y,
                a,
                0.0,
            ];
        }
        average(averages, sums, columns, width, self.radius);
        let full = smaller(1.0, self.denoise * 3.0);
        let colors = red.iter_mut().zip(green).zip(blue);
        for (((r, g), b), lines) in colors.zip(sums.iter()) {
            let y = RED * *r + GREEN * *g + BLUE * *b;
            // The color of invisible pixels must not spread into visible ones.
            let share = if opaque {
                1.0
            } else {
                larger(0.0, 1.0 - 4.0 * (1.0 - lines[6]))
            };
            let new = y + (lines[0] * y + lines[1] - y) * share;
            let mix = |old: f32, line: f32| old + (line - old) * full * share;
            let warm = mix(*r - y, lines[2] * y + lines[3]);
            let cold = mix(*b - y, lines[4] * y + lines[5]);
            let inside = |value: f32| smaller(1.0, larger(0.0, value));
            *r = inside(new + warm);
            *b = inside(new + cold);
            *g = inside(new - (RED * warm + BLUE * cold) / GREEN);
        }
    }

    /// Adds to the brightness what a blurred copy lacks, or takes it away. `rows` are ready to
    /// be read, and `core` is what must be right.
    pub fn sharpen(
        &self,
        band: &mut Band,
        rows: Range<usize>,
        core: Range<usize>,
        opaque: bool,
        scratch: &mut Scratch,
    ) {
        if self.blur.is_empty() {
            return;
        }
        let width = band.width;
        let Scratch {
            brightness,
            blurred,
            weight,
            line,
            ..
        } = scratch;
        let count = rows.len() * width;
        for buffer in [&mut *brightness, blurred, weight] {
            buffer.resize(count, 0.0);
        }
        line.resize(width + 2 * self.sharpen_margin(), 0.0);
        for (index, row) in rows.clone().enumerate() {
            let [red, green, blue, alpha] = band.row(row);
            let range = index * width..(index + 1) * width;
            let brightness = &mut brightness[range.clone()];
            for x in 0..width {
                brightness[x] = RED * red[x] + GREEN * green[x] + BLUE * blue[x];
            }
            if opaque {
                self.blur_row(brightness, &mut blurred[range], line);
            } else {
                // Invisible pixels do not count.
                for (y, &a) in brightness.iter_mut().zip(alpha.iter()) {
                    *y *= a;
                }
                self.blur_row(brightness, &mut blurred[range.clone()], line);
                self.blur_row(alpha, &mut weight[range], line);
            }
        }
        let line = &mut line[..width];
        let mut weights = vec![0.0; if opaque { 0 } else { width }];
        for row in core {
            self.blur_column(blurred, row - rows.start, line);
            if !opaque {
                self.blur_column(weight, row - rows.start, &mut weights);
                for (value, weight) in line.iter_mut().zip(&weights) {
                    *value /= larger(*weight, 1e-3);
                }
            }
            let [red, green, blue, _] = band.row(row);
            let (red, green, blue) = (&mut red[..width], &mut green[..width], &mut blue[..width]);
            for x in 0..width {
                let y = RED * red[x] + GREEN * green[x] + BLUE * blue[x];
                let change = self.change(y - line[x]);
                let add = |value: f32| smaller(1.0, larger(0.0, value + change));
                (red[x], green[x], blue[x]) = (add(red[x]), add(green[x]), add(blue[x]));
            }
        }
    }

    #[inline(always)]
    fn change(&self, detail: f32) -> f32 {
        if self.sharpen < 0.0 {
            return detail * self.sharpen;
        }
        // Noise is too faint to be sharpened, and edges that are strong already would get halos.
        let squared = detail * detail;
        let visible = squared / (squared + 0.006 * 0.006);
        let size = if detail < 0.0 { -detail } else { detail };
        detail * visible * self.sharpen * 2.2 / (1.0 + 9.0 * size)
    }

    fn blur_row(&self, from: &[f32], to: &mut [f32], line: &mut [f32]) {
        let margin = self.sharpen_margin();
        let width = from.len();
        line[..margin].fill(from[0]);
        line[margin..margin + width].copy_from_slice(from);
        line[margin + width..].fill(from[width - 1]);
        for (to, from) in to.iter_mut().zip(from) {
            *to = from * self.blur[0];
        }
        for (distance, &weight) in self.blur.iter().enumerate().skip(1) {
            let left = &line[margin - distance..][..width];
            let right = &line[margin + distance..][..width];
            for ((to, left), right) in to.iter_mut().zip(left).zip(right) {
                *to += weight * (left + right);
            }
        }
    }

    fn blur_column(&self, from: &[f32], row: usize, to: &mut [f32]) {
        let width = to.len();
        let last = from.len() / width - 1;
        let line = |row: usize| &from[row.min(last) * width..][..width];
        for (to, from) in to.iter_mut().zip(line(row)) {
            *to = from * self.blur[0];
        }
        for (distance, &weight) in self.blur.iter().enumerate().skip(1) {
            let (above, below) = (line(row.saturating_sub(distance)), line(row + distance));
            for ((to, above), below) in to.iter_mut().zip(above).zip(below) {
                *to += weight * (above + below);
            }
        }
    }
}

/// One half of a normal distribution, averaged over each pixel so that a spread of much less
/// than a pixel changes nothing.
fn bell(spread: f32) -> Vec<f32> {
    let reach = (spread * 3.0).ceil() as usize;
    let mut weights: Vec<f32> = (0..=reach)
        .map(|distance| {
            (0..8)
                .map(|part| {
                    let x = (distance as f32 + (part as f32 - 3.5) / 8.0) / spread;
                    (-0.5 * x * x).exp()
                })
                .sum()
        })
        .collect();
    let sum = weights[0] + 2.0 * weights[1..].iter().sum::<f32>();
    weights.iter_mut().for_each(|weight| *weight /= sum);
    weights
}

/// Average over a square with sides of `2 * radius + 1`, in time that does not depend on it.
/// `radius` need not be whole: the outermost pixels then count in part. `scratch` holds the
/// sums of the columns and one row.
fn average(from: &[Sums], to: &mut [Sums], scratch: &mut Vec<Sums>, width: usize, radius: f32) {
    let whole = radius as usize;
    let part = radius - whole as f32;
    let share = (2.0 * radius + 1.0).powi(-2);
    let last = from.len() / width - 1;
    let row = |row: usize| &from[row.min(last) * width..][..width];
    scratch.clear();
    scratch.resize(2 * width, [0.0; 8]);
    let (columns, line) = scratch.split_at_mut(width);
    for y in 0..=2 * whole {
        for (sum, value) in columns.iter_mut().zip(row(y.saturating_sub(whole))) {
            for (sum, value) in sum.iter_mut().zip(value) {
                *sum += value;
            }
        }
    }
    for (y, to) in to.chunks_exact_mut(width).enumerate() {
        let before = row(y.saturating_sub(whole + 1));
        let leaving = row(y.saturating_sub(whole));
        let after = row(y + whole + 1);
        for x in 0..width {
            let (sum, out) = (&mut columns[x], &mut line[x]);
            let (before, leaving, after) = (&before[x], &leaving[x], &after[x]);
            for lane in 0..8 {
                out[lane] = (sum[lane] + part * (before[lane] + after[lane])) * share;
                sum[lane] += after[lane] - leaving[lane];
            }
        }
        let at = |x: usize| &line[x.min(width - 1)];
        let mut sum = [0.0; 8];
        for x in 0..=2 * whole {
            for (sum, value) in sum.iter_mut().zip(at(x.saturating_sub(whole))) {
                *sum += value;
            }
        }
        for (x, out) in to.iter_mut().enumerate() {
            let before = at(x.saturating_sub(whole + 1));
            let leaving = at(x.saturating_sub(whole));
            let after = at(x + whole + 1);
            for lane in 0..8 {
                out[lane] = sum[lane] + part * (before[lane] + after[lane]);
                sum[lane] += after[lane] - leaving[lane];
            }
        }
    }
}
