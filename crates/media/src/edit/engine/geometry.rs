//! Where each pixel of the edited picture comes from.
//!
//! The order is: quarter turns, flips as seen after turning, straightening, perspective, crop,
//! output size. All of it becomes one transformation, so that pixels are resampled only once.

use super::{Pixels, limit};
use gf_contracts::media::ImageEdit;
use gf_contracts::{ErrorCode, ErrorInfo};

/// Limits of the result, in pixels.
pub const LONGEST_SIDE: u32 = 32_768;
pub const MOST_PIXELS: u64 = 1 << 28;

/// How much a perspective of 1 enlarges one side of the picture and reduces the opposite one.
const PERSPECTIVE: f64 = 0.35;

/// Size of the picture before cropping and without `output_width` and `output_height`: the
/// interface draws the crop frame over a picture of this size, and `ImageEdit::crop` is
/// relative to it.
///
/// Straightening and perspective leave empty corners. As in other photo applications they are
/// never visible: the picture then is the largest centered part without them that has the same
/// proportions, at the same magnification. `straighten` turns clockwise when it is positive.
/// Positive `perspective_y` enlarges the top, as needed for a building seen from below, and
/// positive `perspective_x` the left.
pub fn size_before_crop(width: u32, height: u32, edit: &ImageEdit) -> (u32, u32) {
    Frame::new(width, height, edit).size
}

/// Size of the picture that [`super::render`] makes of a whole original, and its failures.
pub fn size_after(width: u32, height: u32, edit: &ImageEdit) -> Result<(u32, u32), ErrorInfo> {
    Geometry::new(width, height, edit, 1.0).map(|geometry| geometry.output)
}

/// The turned, straightened and corrected picture before cropping.
struct Frame {
    /// After quarter turns.
    turned: (f64, f64),
    /// Part of `turned` that stays visible.
    visible: f64,
    size: (u32, u32),
    angle: f64,
    /// Per pixel, from the center.
    perspective: (f64, f64),
}

impl Frame {
    fn new(width: u32, height: u32, edit: &ImageEdit) -> Self {
        let (width, height) = if edit.quarter_turns.is_multiple_of(2) {
            (width.max(1), height.max(1))
        } else {
            (height.max(1), width.max(1))
        };
        let turned = (f64::from(width), f64::from(height));
        let strength =
            |value: f32, side: f64| f64::from(limit(value, 1.0)) * PERSPECTIVE * 2.0 / side;
        let mut frame = Self {
            turned,
            visible: 1.0,
            size: (width, height),
            angle: f64::from(limit(edit.straighten, 45.0)).to_radians(),
            perspective: (
                strength(edit.perspective_x, turned.0),
                strength(edit.perspective_y, turned.1),
            ),
        };
        if frame.angle != 0.0 || frame.perspective != (0.0, 0.0) {
            frame.visible = frame.largest_part();
            let side = |side: f64| ((side * frame.visible).round() as u32).max(1);
            frame.size = (side(turned.0), side(turned.1));
        }
        frame
    }

    /// A corner of the visible part moves on a straight line as the part grows. Each side of
    /// the turned picture limits how far it may go.
    fn largest_part(&self) -> f64 {
        let half = (self.turned.0 / 2.0, self.turned.1 / 2.0);
        let mut largest = 1.0f64;
        for corner in [
            (half.0, half.1),
            (-half.0, half.1),
            (half.0, -half.1),
            (-half.0, -half.1),
        ] {
            let depth = corner.0 * self.perspective.0 + corner.1 * self.perspective.1;
            let (x, y) = self.level(corner.0, corner.1);
            for (position, half) in [(x, half.0), (-x, half.0), (y, half.1), (-y, half.1)] {
                let needed = position + half * depth;
                if needed > half {
                    largest = largest.min(half / needed);
                }
            }
        }
        largest
    }

    /// Undoes the straightening.
    fn level(&self, x: f64, y: f64) -> (f64, f64) {
        let (sin, cos) = self.angle.sin_cos();
        (x * cos + y * sin, y * cos - x * sin)
    }
}

/// Quarter turns and flips, as a way through the source: a step to the right and a step down
/// in the turned picture each are a step along one axis of the source.
#[derive(Debug, Clone, Copy)]
pub(super) struct Orientation {
    /// Horizontal and vertical place in the source: `right * x + down * y + start`, where `x`
    /// and `y` belong to the turned picture.
    right: (i64, i64),
    down: (i64, i64),
    start: (i64, i64),
    /// Top left corner of what is shown, in pixels of the turned picture.
    corner: (u32, u32),
}

impl Orientation {
    fn new(width: u32, height: u32, edit: &ImageEdit) -> Self {
        let (width, height) = (i64::from(width), i64::from(height));
        let (mut right, mut down, mut start, turned) = match edit.quarter_turns % 4 {
            0 => ((1, 0), (0, 1), (0, 0), (width, height)),
            1 => ((0, -1), (1, 0), (0, height), (height, width)),
            2 => ((-1, 0), (0, -1), (width, height), (width, height)),
            _ => ((0, 1), (-1, 0), (width, 0), (height, width)),
        };
        if edit.flip_horizontal {
            start = (start.0 + right.0 * turned.0, start.1 + right.1 * turned.0);
            right = (-right.0, -right.1);
        }
        if edit.flip_vertical {
            start = (start.0 + down.0 * turned.1, start.1 + down.1 * turned.1);
            down = (-down.0, -down.1);
        }
        Self {
            right,
            down,
            start,
            corner: (0, 0),
        }
    }

    /// Position of a pixel in the source, and the distance to the next one on its right, both
    /// counted in pixels of memory.
    pub fn position(&self, source: &Pixels, x: usize, y: usize) -> (usize, isize) {
        let (x, y) = (
            x as i64 + i64::from(self.corner.0),
            y as i64 + i64::from(self.corner.1),
        );
        // A pixel covers the area from its number to the next one; going backwards begins at
        // the far side of it.
        let along = |right: i64, down: i64, start: i64| {
            start + right * x + down * y - i64::from(right + down < 0)
        };
        let column = along(self.right.0, self.down.0, self.start.0);
        let row = along(self.right.1, self.down.1, self.start.1);
        let width = i64::from(source.width);
        (
            (row * width + column) as usize,
            (self.right.1 * width + self.right.0) as isize,
        )
    }

    /// One row of the turned picture without any change.
    pub fn copy_row(&self, source: &Pixels, y: usize, out: &mut [u8]) {
        let (start, step) = self.position(source, 0, y);
        if step == 1 {
            out.copy_from_slice(&source.data[start * 4..][..out.len()]);
            return;
        }
        let pixels = source.data.as_chunks::<4>().0;
        for (x, out) in out.as_chunks_mut().0.iter_mut().enumerate() {
            *out = pixels[start.wrapping_add_signed(step * x as isize)];
        }
    }
}

/// From a place in the result to the one in the source, both in pixels from the top left corner:
/// `(rows[0] · p, rows[1] · p) / rows[2] · p` with `p = (x, y, 1)`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Projection {
    pub rows: [[f64; 3]; 3],
}

pub(super) struct Geometry {
    /// Of the result.
    pub output: (u32, u32),
    /// Of the part that is shown, in pixels of `source`.
    pub crop: (u32, u32),
    pub orientation: Orientation,
    /// Only when straightening or perspective ask for it.
    pub projection: Option<Projection>,
    /// Pixels of the result for each pixel of the original.
    pub density: f32,
    /// Longest side of the original.
    pub original: f32,
}

impl Geometry {
    pub fn new(width: u32, height: u32, edit: &ImageEdit, scale: f32) -> Result<Self, ErrorInfo> {
        let scale = if scale.is_finite() && scale > 0.0 {
            f64::from(scale).clamp(1e-3, 1.0)
        } else {
            1.0
        };
        let frame = Frame::new(width, height, edit);
        let (x, crop_width, y, crop_height) = match &edit.crop {
            None => (0, frame.size.0, 0, frame.size.1),
            Some(crop) => {
                let (x, width) = part(crop.x, crop.width, frame.size.0)?;
                let (y, height) = part(crop.y, crop.height, frame.size.1)?;
                (x, width, y, height)
            }
        };
        let crop = (crop_width, crop_height);
        let output = output_size(crop, edit, scale < 1.0)?;
        let mut orientation = Orientation::new(width, height, edit);
        orientation.corner = (x, y);
        let step = (
            f64::from(output.0) / f64::from(crop.0),
            f64::from(output.1) / f64::from(crop.1),
        );
        let moved = frame.angle != 0.0 || frame.perspective != (0.0, 0.0);
        Ok(Self {
            output,
            crop,
            projection: moved.then(|| projection(&frame, &orientation, step)),
            orientation,
            density: ((step.0 * step.1).sqrt() * scale) as f32,
            original: (f64::from(width.max(height)) / scale) as f32,
        })
    }

    /// Set when every pixel of the result is one of the source.
    pub fn exact(&self) -> Option<&Orientation> {
        (self.projection.is_none() && self.output == self.crop).then_some(&self.orientation)
    }

    pub fn pixels(&self, data: Vec<u8>) -> Pixels {
        Pixels {
            width: self.output.0,
            height: self.output.1,
            data,
        }
    }
}

/// Whole pixels, so that cropping alone does not change any.
fn part(start: f32, length: f32, side: u32) -> Result<(u32, u32), ErrorInfo> {
    let end = start + length;
    if !(end.is_finite() && length > 0.0 && start < 1.0 && end > 0.0) {
        return Err(ErrorCode::InvalidRequest.into());
    }
    let pixel = |position: f32| (f64::from(position.clamp(0.0, 1.0)) * f64::from(side)).round();
    let start = (pixel(start) as u32).min(side - 1);
    let end = (pixel(end) as u32).max(start + 1);
    Ok((start, end - start))
}

/// `reduced` is for a preview, which shows no more pixels than there are.
fn output_size(crop: (u32, u32), edit: &ImageEdit, reduced: bool) -> Result<(u32, u32), ErrorInfo> {
    let (crop_width, crop_height) = (f64::from(crop.0), f64::from(crop.1));
    let wanted = |side: Option<u32>| side.filter(|&side| side > 0).map(f64::from);
    let (width, height) = match (wanted(edit.output_width), wanted(edit.output_height)) {
        (None, None) => (crop_width, crop_height),
        (Some(width), None) => (width, width * crop_height / crop_width),
        (None, Some(height)) => (height * crop_width / crop_height, height),
        (Some(width), Some(height)) => (width, height),
    };
    let factor = if reduced {
        (crop_width / width).max(crop_height / height).min(1.0)
    } else {
        1.0
    };
    // Rounding down when it is reduced never shows more pixels than there are.
    let side = |side: f64| {
        let side = if factor < 1.0 {
            (side * factor + 1e-6).floor()
        } else {
            side.round()
        };
        (side as u32).max(1)
    };
    let (width, height) = (side(width), side(height));
    if width.max(height) > LONGEST_SIDE || u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Err(ErrorCode::TooLarge.into());
    }
    Ok((width, height))
}

fn projection(frame: &Frame, orientation: &Orientation, step: (f64, f64)) -> Projection {
    // Pixels of the result to the straightened picture, from its center.
    let along = |step: f64, corner: u32, side: u32, turned: f64| {
        let magnification = turned * frame.visible / f64::from(side);
        (
            magnification / step,
            f64::from(corner) * magnification - turned * frame.visible / 2.0,
        )
    };
    let (x_step, left) = along(step.0, orientation.corner.0, frame.size.0, frame.turned.0);
    let (y_step, top) = along(step.1, orientation.corner.1, frame.size.1, frame.turned.1);
    let at = |x: f64, y: f64, one: f64| {
        let (x, y) = (x * x_step + left * one, y * y_step + top * one);
        let depth = one - x * frame.perspective.0 - y * frame.perspective.1;
        let (x, y) = frame.level(x, y);
        let (x, y) = (
            x + frame.turned.0 / 2.0 * depth,
            y + frame.turned.1 / 2.0 * depth,
        );
        let source = |right: i64, down: i64, start: i64| {
            right as f64 * x + down as f64 * y + start as f64 * depth
        };
        [
            source(orientation.right.0, orientation.down.0, orientation.start.0),
            source(orientation.right.1, orientation.down.1, orientation.start.1),
            depth,
        ]
    };
    // Linear in all three, so the columns are the images of the unit vectors.
    let columns = [at(1.0, 0.0, 0.0), at(0.0, 1.0, 0.0), at(0.0, 0.0, 1.0)];
    Projection {
        rows: [0, 1, 2].map(|row| columns.map(|column| column[row])),
    }
}
