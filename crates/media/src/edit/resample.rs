//! Reads the source at the places that the geometry asks for.
//!
//! Colors are averaged as they are stored, like Windows and browsers do when they make the
//! reduced picture of the preview, and weighted by alpha, so that the color of invisible pixels
//! never shows at an edge.

use super::geometry::{Geometry, Orientation, Projection};
use super::{Band, Pixels};
use std::ops::Range;

/// Red, green and blue multiplied by alpha, and alpha, all from 0 to 255.
type Color = [f32; 4];

pub(super) struct Sampler<'a> {
    source: &'a Pixels,
    opaque: bool,
    way: Way<'a>,
}

enum Way<'a> {
    Exact(&'a Orientation),
    Scaled {
        orientation: &'a Orientation,
        /// Pixels in a row of the part that is shown.
        width: usize,
        columns: Weights,
        rows: Weights,
    },
    Projected(&'a Projection, Box<Phases>),
}

#[derive(Default)]
pub(super) struct Scratch {
    line: Vec<Color>,
    scaled: Vec<Color>,
    rows: Vec<Color>,
    weights: [Vec<f32>; 2],
}

impl<'a> Sampler<'a> {
    pub fn new(source: &'a Pixels, geometry: &'a Geometry, opaque: bool) -> Self {
        let way = if let Some(orientation) = geometry.exact() {
            Way::Exact(orientation)
        } else if let Some(projection) = &geometry.projection {
            Way::Projected(projection, phases())
        } else {
            Way::Scaled {
                orientation: &geometry.orientation,
                width: geometry.crop.0 as usize,
                columns: Weights::new(geometry.crop.0, geometry.output.0),
                rows: Weights::new(geometry.crop.1, geometry.output.1),
            }
        };
        Self {
            source,
            opaque,
            way,
        }
    }

    /// Fills the band with these rows of the result.
    pub fn fill(&self, rows: Range<usize>, band: &mut Band, scratch: &mut Scratch) {
        match &self.way {
            Way::Exact(orientation) => {
                for (row, y) in rows.enumerate() {
                    self.load_exact(orientation, y, band.row(row));
                }
            }
            Way::Scaled {
                orientation,
                width,
                columns,
                rows: weights,
            } => {
                // Each line of the source is added to all rows that it belongs to and then
                // forgotten: there may be very many for a few rows.
                let needed =
                    weights.starts[rows.start]..weights.starts[rows.end - 1] + weights.taps;
                scratch.line.resize(*width, [0.0; 4]);
                scratch.rows.clear();
                scratch.rows.resize(band.width * rows.len(), [0.0; 4]);
                for from in needed {
                    if self.opaque {
                        self.load::<true>(orientation, from, &mut scratch.line);
                    } else {
                        self.load::<false>(orientation, from, &mut scratch.line);
                    }
                    let taps = columns.starts.iter().zip(columns.of_all());
                    scratch.scaled.clear();
                    scratch.scaled.extend(taps.map(|(&start, weights)| {
                        weigh(weights, &scratch.line[start..start + weights.len()])
                    }));
                    let sums = scratch.rows.chunks_exact_mut(band.width);
                    for (y, sums) in rows.clone().zip(sums) {
                        let tap = from.wrapping_sub(weights.starts[y]);
                        let Some(&weight) = weights.of(y).get(tap) else {
                            continue;
                        };
                        for (sum, color) in sums.iter_mut().zip(&scratch.scaled) {
                            add(sum, weight, color);
                        }
                    }
                }
                for (row, line) in scratch.rows.chunks_exact(band.width).enumerate() {
                    self.unload(line, band.row(row));
                }
            }
            Way::Projected(projection, phases) => {
                scratch.line.resize(band.width, [0.0; 4]);
                let (line, weights) = (&mut scratch.line, &mut scratch.weights);
                for (row, y) in rows.enumerate() {
                    if self.opaque {
                        self.project::<true>(projection, phases, y, line, weights);
                    } else {
                        self.project::<false>(projection, phases, y, line, weights);
                    }
                    self.unload(line, band.row(row));
                }
            }
        }
    }

    fn load_exact(&self, orientation: &Orientation, y: usize, planes: [&mut [f32]; 4]) {
        let [red, green, blue, alpha] = planes;
        let (start, step) = orientation.position(self.source, 0, y);
        let out = red.iter_mut().zip(green).zip(blue.iter_mut().zip(alpha));
        let pixels = self.source.data.as_chunks().0;
        let write = |((r, g), (b, a)): ((&mut f32, &mut f32), (&mut f32, &mut f32)),
                     pixel: &[u8; 4]| {
            for (out, &value) in [r, g, b, a].into_iter().zip(pixel) {
                *out = f32::from(value) / 255.0;
            }
        };
        if step == 1 {
            let pixels = out.zip(&pixels[start..]);
            pixels.for_each(|(out, pixel)| write(out, pixel));
        } else {
            for (x, out) in out.enumerate() {
                write(out, &pixels[start.wrapping_add_signed(step * x as isize)]);
            }
        }
    }

    fn load<const OPAQUE: bool>(&self, orientation: &Orientation, y: usize, line: &mut [Color]) {
        let (start, step) = orientation.position(self.source, 0, y);
        let pixels = self.source.data.as_chunks().0;
        for (x, color) in line.iter_mut().enumerate() {
            *color = Self::color::<OPAQUE>(&pixels[start.wrapping_add_signed(step * x as isize)]);
        }
    }

    #[inline(always)]
    fn color<const OPAQUE: bool>(pixel: &[u8; 4]) -> Color {
        let [r, g, b, a] = pixel.map(f32::from);
        if OPAQUE {
            // Alpha is always 255.
            [r, g, b, a]
        } else {
            let share = a / 255.0;
            [r * share, g * share, b * share, a]
        }
    }

    /// Back to colors that are not multiplied. The filters may swing beyond the limits.
    fn unload(&self, line: &[Color], planes: [&mut [f32]; 4]) {
        let [red, green, blue, alpha] = planes;
        let out = red.iter_mut().zip(green).zip(blue.iter_mut().zip(alpha));
        for (((r, g), (b, a)), color) in out.zip(line) {
            let share = if self.opaque {
                *a = 1.0;
                1.0 / 255.0
            } else {
                *a = (color[3] / 255.0).clamp(0.0, 1.0);
                if color[3] > 0.25 { 1.0 / color[3] } else { 0.0 }
            };
            for (out, value) in [r, g, b].into_iter().zip(color) {
                *out = (value * share).clamp(0.0, 1.0);
            }
        }
    }

    fn project<const OPAQUE: bool>(
        &self,
        projection: &Projection,
        phases: &Phases,
        y: usize,
        line: &mut [Color],
        weights: &mut [Vec<f32>; 2],
    ) {
        let rows = projection.rows;
        let y = y as f64 + 0.5;
        let start = rows.map(|row| (row[0] * 0.5 + row[1] * y + row[2]) as f32);
        let right = rows.map(|row| row[0] as f32);
        let down = rows.map(|row| row[1] as f32);
        for (x, color) in line.iter_mut().enumerate() {
            let along = x as f32;
            let depth = 1.0 / (start[2] + right[2] * along);
            let at = [0, 1].map(|axis| (start[axis] + right[axis] * along) * depth);
            // Pixels of the source, along each of its axes, for one of the result.
            let reach = [0, 1].map(|axis| {
                let right = (right[axis] - at[axis] * right[2]) * depth;
                let down = (down[axis] - at[axis] * down[2]) * depth;
                (right * right + down * down).sqrt()
            });
            // Up to here, the reduction is too small to need a wider filter.
            *color = if reach[0] < 1.05 && reach[1] < 1.05 {
                self.sample::<OPAQUE>(phases, at)
            } else {
                self.average::<OPAQUE>(at, reach, weights)
            };
        }
    }

    /// Four by four pixels.
    #[inline(always)]
    fn sample<const OPAQUE: bool>(&self, phases: &Phases, at: [f32; 2]) -> Color {
        let [(left, column), (top, row)] = at.map(|at| {
            // Moved by some pixels, the position is positive and `as` rounds it down.
            let at = at + 7.5;
            let whole = at as i32;
            let phase = ((at - whole as f32) * PHASES as f32 + 0.5) as i32;
            (whole - 9, &phases[(phase as usize).min(PHASES)])
        });
        let (width, height) = (self.source.width as i32, self.source.height as i32);
        let mut sum = [0.0; 4];
        if left >= 0 && top >= 0 && left + 4 <= width && top + 4 <= height {
            let start = top as usize * width as usize + left as usize;
            let pixels = &self.source.data.as_chunks().0[start..];
            let lines = pixels.chunks(width as usize);
            let lines = lines.filter_map(|line| line.first_chunk::<4>());
            for (line, &weight) in lines.zip(row) {
                let mut across = [0.0; 4];
                for (pixel, &weight) in line.iter().zip(column) {
                    add(&mut across, weight, &Self::color::<OPAQUE>(pixel));
                }
                add(&mut sum, weight, &across);
            }
        } else {
            self.gather::<OPAQUE>((left, top), column, row, &mut sum);
        }
        sum
    }

    /// A wider filter where the picture gets smaller.
    fn average<const OPAQUE: bool>(
        &self,
        at: [f32; 2],
        reach: [f32; 2],
        weights: &mut [Vec<f32>; 2],
    ) -> Color {
        let mut corner = [0; 2];
        for axis in 0..2 {
            let reach = reach[axis].max(1.0);
            let first = (at[axis] - 2.0 * reach).floor();
            corner[axis] = first as i32;
            let taps = (4.0 * reach).ceil() as usize + 1;
            let weights = &mut weights[axis];
            weights.clear();
            weights
                .extend((0..taps).map(|tap| cubic((first + tap as f32 + 0.5 - at[axis]) / reach)));
            let sum: f32 = weights.iter().sum();
            weights.iter_mut().for_each(|weight| *weight /= sum);
        }
        let mut sum = [0.0; 4];
        self.gather::<OPAQUE>((corner[0], corner[1]), &weights[0], &weights[1], &mut sum);
        sum
    }

    /// Continues the pixels at the border beyond it.
    fn gather<const OPAQUE: bool>(
        &self,
        corner: (i32, i32),
        columns: &[f32],
        rows: &[f32],
        sum: &mut Color,
    ) {
        let (width, height) = (self.source.width as i32, self.source.height as i32);
        let pixels = self.source.data.as_chunks().0;
        for (y, &weight) in (corner.1..).zip(rows) {
            let row = y.clamp(0, height - 1) as usize * width as usize;
            let mut across = [0.0; 4];
            for (x, &weight) in (corner.0..).zip(columns) {
                let pixel = &pixels[row + x.clamp(0, width - 1) as usize];
                add(&mut across, weight, &Self::color::<OPAQUE>(pixel));
            }
            add(sum, weight, &across);
        }
    }
}

#[inline(always)]
fn add(sum: &mut Color, weight: f32, color: &Color) {
    for (sum, value) in sum.iter_mut().zip(color) {
        *sum += weight * value;
    }
}

#[inline(always)]
fn weigh(weights: &[f32], colors: &[Color]) -> Color {
    let mut sum = [0.0; 4];
    for (&weight, color) in weights.iter().zip(colors) {
        add(&mut sum, weight, color);
    }
    sum
}

/// Weights of the four nearest pixels for positions between two pixels.
type Phases = [[f32; 4]; PHASES + 1];
const PHASES: usize = 256;

fn phases() -> Box<Phases> {
    Box::new(std::array::from_fn(|phase| {
        let at = phase as f32 / PHASES as f32;
        std::array::from_fn(|tap| cubic(tap as f32 - 1.0 - at))
    }))
}

/// Catmull-Rom: passes through the pixels, so that straightening stays sharp.
fn cubic(x: f32) -> f32 {
    let x = x.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

fn lanczos(x: f64) -> f64 {
    let part = std::f64::consts::PI * x;
    if x.abs() < 1e-9 {
        1.0
    } else if x.abs() < 3.0 {
        3.0 * part.sin() * (part / 3.0).sin() / (part * part)
    } else {
        0.0
    }
}

/// Which pixels of a row or column make up each one of a longer or shorter one.
struct Weights {
    starts: Vec<usize>,
    /// For each pixel.
    taps: usize,
    weights: Vec<f32>,
}

impl Weights {
    fn new(from: u32, to: u32) -> Self {
        let from = from as usize;
        let step = from as f64 / f64::from(to);
        let reach = step.max(1.0);
        let taps = ((6.0 * reach).ceil() as usize + 1).min(from);
        let mut starts = Vec::with_capacity(to as usize);
        let mut weights = vec![0.0; taps * to as usize];
        for (index, weights) in weights.chunks_exact_mut(taps).enumerate() {
            let center = (index as f64 + 0.5) * step;
            let first = (center - 3.0 * reach).floor() as i64;
            let start = first.clamp(0, (from - taps) as i64);
            let last = (center + 3.0 * reach).ceil() as i64;
            let mut sum = 0.0;
            for at in first..last {
                let weight = lanczos((at as f64 + 0.5 - center) / reach);
                // The pixels at the border stand for those beyond it.
                let inside = at.clamp(0, from as i64 - 1) - start;
                if let Some(slot) = weights.get_mut(inside as usize) {
                    *slot += weight as f32;
                    sum += weight;
                }
            }
            weights.iter_mut().for_each(|weight| *weight /= sum as f32);
            starts.push(start as usize);
        }
        Self {
            starts,
            taps,
            weights,
        }
    }

    fn of(&self, index: usize) -> &[f32] {
        &self.weights[index * self.taps..][..self.taps]
    }

    fn of_all(&self) -> impl Iterator<Item = &[f32]> {
        self.weights.chunks_exact(self.taps)
    }
}
