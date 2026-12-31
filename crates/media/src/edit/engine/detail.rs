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

/// Planes that are averaged: the first ones are products of colors, or lines, and the last one
/// is alpha, which is left out of opaque pictures.
const PLANES: usize = 7;

#[derive(Default)]
pub(super) struct Scratch {
    products: Averaging,
    lines: Averaging,
    averages: Vec<f32>,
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
    ///
    /// Only the rows of `core` are right afterwards. Everything in between is kept for just as
    /// many rows as are needed at the same time: that fits into the cache of the processor.
    #[inline(always)]
    pub fn reduce_noise(
        &self,
        band: &mut Band,
        core: Range<usize>,
        opaque: bool,
        scratch: &mut Scratch,
    ) {
        if self.denoise <= 0.0 {
            return;
        }
        let width = band.width;
        let last = band.planes[0].len() / width - 1;
        let planes = if opaque { PLANES - 1 } else { PLANES };
        let Scratch {
            products,
            lines,
            averages,
            ..
        } = scratch;
        averages.resize(planes * width, 0.0);
        let ahead = self.radius as usize + 1;
        let first = core.start.saturating_sub(ahead);
        products.begin(self.radius, planes, width);
        lines.begin(self.radius, planes, width);
        let (mut read, mut lined) = (first.saturating_sub(ahead), first);
        for y in core {
            while lined <= (y + ahead).min(last) {
                while read <= (lined + ahead).min(last) {
                    multiply(band.row(read), products.row(read));
                    read += 1;
                }
                products.average(lined, last, lines.row(lined));
                self.fit_lines(lines.row(lined), width);
                lined += 1;
            }
            lines.average(y, last, averages);
            self.follow_lines(band.row(y), averages, opaque);
        }
    }

    /// From averages to lines: how steep each one is, and where it begins.
    #[inline(always)]
    fn fit_lines(&self, averages: &mut [f32], width: usize) {
        // Differences in brightness below these count as noise.
        let light = (0.07 * self.denoise).powi(2);
        let color = (0.02 + 0.08 * self.denoise).powi(2);
        let [y, yy, warm, y_warm, cold, y_cold] =
            split(averages, width).map(|row| &mut row[..width]);
        for x in 0..width {
            let average = y[x];
            let variance = larger(0.0, yy[x] - average * average);
            let slope = variance / (variance + light);
            let share = 1.0 / (variance + color);
            let warm_slope = (y_warm[x] - average * warm[x]) * share;
            let cold_slope = (y_cold[x] - average * cold[x]) * share;
            (y[x], yy[x]) = (slope, average - slope * average);
            (warm[x], y_warm[x]) = (warm_slope, warm[x] - warm_slope * average);
            (cold[x], y_cold[x]) = (cold_slope, cold[x] - cold_slope * average);
        }
    }

    #[inline(always)]
    fn follow_lines(&self, planes: [&mut [f32]; 4], lines: &mut [f32], opaque: bool) {
        let width = planes[0].len();
        let [red, green, blue, _] = planes.map(|plane| &mut plane[..width]);
        let full = smaller(1.0, self.denoise * 3.0);
        let (lines, alpha) = lines.split_at_mut((PLANES - 1) * width);
        // The color of invisible pixels must not spread into visible ones.
        for alpha in alpha.iter_mut() {
            *alpha = larger(0.0, 1.0 - 4.0 * (1.0 - *alpha));
        }
        let [slope, start, warm_slope, warm_start, cold_slope, cold_start] =
            split(lines, width).map(|row| &row[..width]);
        // Never read, but just as long.
        let alpha = if opaque { slope } else { &alpha[..width] };
        for x in 0..width {
            let (r, g, b) = (red[x], green[x], blue[x]);
            let y = RED * r + GREEN * g + BLUE * b;
            let share = if opaque { 1.0 } else { alpha[x] };
            let new = y + (slope[x] * y + start[x] - y) * share;
            let color = full * share;
            let (warm, cold) = (r - y, b - y);
            let warm = warm + (warm_slope[x] * y + warm_start[x] - warm) * color;
            let cold = cold + (cold_slope[x] * y + cold_start[x] - cold) * color;
            let new_green = new - (RED * warm + BLUE * cold) * (1.0 / GREEN);
            red[x] = smaller(1.0, larger(0.0, new + warm));
            green[x] = smaller(1.0, larger(0.0, new_green));
            blue[x] = smaller(1.0, larger(0.0, new + cold));
        }
    }

    /// Adds to the brightness what a blurred copy lacks, or takes it away. `rows` are ready to
    /// be read, and `core` is what must be right.
    #[inline(always)]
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

    #[inline(always)]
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

    #[inline(always)]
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

/// Rows of the same number of planes, one after another.
#[inline(always)]
fn split<const N: usize>(rows: &mut [f32], width: usize) -> [&mut [f32]; N] {
    let mut rows = rows.chunks_exact_mut(width);
    std::array::from_fn(|_| rows.next().unwrap_or_default())
}

/// What the lines are made of: the brightness, two differences of colors, and their products
/// with the brightness.
#[inline(always)]
fn multiply(planes: [&mut [f32]; 4], products: &mut [f32]) {
    let width = planes[0].len();
    let [red, green, blue, alpha] = planes.map(|plane| &plane[..width]);
    let (products, last) = products.split_at_mut((PLANES - 1) * width);
    let [y, yy, warm, y_warm, cold, y_cold] = split(products, width).map(|row| &mut row[..width]);
    for x in 0..width {
        let bright = RED * red[x] + GREEN * green[x] + BLUE * blue[x];
        let differences = (red[x] - bright, blue[x] - bright);
        (y[x], yy[x]) = (bright, bright * bright);
        (warm[x], y_warm[x]) = (differences.0, bright * differences.0);
        (cold[x], y_cold[x]) = (differences.1, bright * differences.1);
    }
    if !last.is_empty() {
        last.copy_from_slice(alpha);
    }
}

/// Averages over a square with sides of `2 * radius + 1`, row by row. `radius` need not be
/// whole: the outermost pixels then count in part.
#[derive(Default)]
struct Averaging {
    whole: usize,
    part: f32,
    share: f32,
    width: usize,
    /// Of one row with all its planes.
    length: usize,
    /// The latest rows, each in the place that is left when its number is divided by theirs.
    rows: Vec<f32>,
    /// Of the rows around the next one, for each column.
    sums: Vec<f32>,
    begun: bool,
    /// One row of one plane, with what lies beyond its ends.
    line: Vec<f32>,
}

impl Averaging {
    fn begin(&mut self, radius: f32, planes: usize, width: usize) {
        self.whole = radius as usize;
        self.part = radius - self.whole as f32;
        self.share = (2.0 * radius + 1.0).powi(-2);
        self.width = width;
        self.length = planes * width;
        self.rows.resize(self.count() * self.length, 0.0);
        self.sums.resize(self.length, 0.0);
        self.begun = false;
        self.line.resize(width + 2 * (self.whole + 1), 0.0);
    }

    /// Rows that are needed for one average.
    fn count(&self) -> usize {
        2 * self.whole + 3
    }

    #[inline(always)]
    fn row(&mut self, row: usize) -> &mut [f32] {
        let place = row % self.count() * self.length;
        &mut self.rows[place..][..self.length]
    }

    /// Of row `y`, which follows the one before. Beyond the row `last`, it goes on the same.
    #[inline(always)]
    fn average(&mut self, y: usize, last: usize, out: &mut [f32]) {
        let (whole, part, share, width) = (self.whole, self.part, self.share, self.width);
        let (count, length) = (self.count(), self.length);
        let (rows, sums) = (&self.rows, &mut self.sums[..]);
        let row = |row: usize| &rows[row.min(last) % count * length..][..length];
        if !self.begun {
            self.begun = true;
            sums.fill(0.0);
            for distance in 0..=2 * whole {
                let row = row((y + distance).saturating_sub(whole));
                for (sum, value) in sums.iter_mut().zip(row) {
                    *sum += value;
                }
            }
        }
        let before = row(y.saturating_sub(whole + 1)).chunks_exact(width);
        let leaving = row(y.saturating_sub(whole)).chunks_exact(width);
        let after = row(y + whole + 1).chunks_exact(width);
        let rows = before.zip(leaving).zip(after);
        let planes = sums
            .chunks_exact_mut(width)
            .zip(out.chunks_exact_mut(width));
        let line = &mut self.line[..width + 2 * (whole + 1)];
        for ((sums, out), ((before, leaving), after)) in planes.zip(rows) {
            // Of a length that the compiler can see, which makes the loops quick.
            let (sums, out) = (&mut sums[..width], &mut out[..width]);
            let [before, leaving, after] = [before, leaving, after].map(|row| &row[..width]);
            let middle = &mut line[whole + 1..][..width];
            for x in 0..width {
                middle[x] = (sums[x] + part * (before[x] + after[x])) * share;
                sums[x] += after[x] - leaving[x];
            }
            let (left, right) = (middle[0], middle[width - 1]);
            line[..=whole].fill(left);
            line[whole + 1 + width..].fill(right);
            let line = &line[..];
            // Rows that are moved to both sides by the same number of pixels.
            let beside = |distance: usize| {
                let (left, right) = (whole + 1 - distance, whole + 1 + distance);
                (&line[left..][..width], &line[right..][..width])
            };
            let ((middle, _), (left, right)) = (beside(0), beside(whole + 1));
            if whole == 0 {
                for x in 0..width {
                    out[x] = middle[x] + part * (left[x] + right[x]);
                }
                continue;
            }
            let (next, other) = beside(1);
            for x in 0..width {
                out[x] = middle[x] + (next[x] + other[x]) + part * (left[x] + right[x]);
            }
            for distance in 2..=whole {
                let (left, right) = beside(distance);
                for x in 0..width {
                    out[x] += left[x] + right[x];
                }
            }
        }
    }
}
