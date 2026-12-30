//! The folder of the application with its contents showing through the frosted front, as in
//! docs/design/foundations.md, section 8.

use super::canvas::{Canvas, Part, Rect, matrix};
use super::model::FolderPose;
use super::pixels::{Pixels, Studio};
use super::theme::{Color, Gradient, Shadow, Theme, rgb};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::core::Result;

pub const WIDTH: f32 = 176.0;
pub const HEIGHT: f32 = 120.0;

/// Room for shadows, and above the folder for contents that stand out of it.
const MARGIN: f32 = 12.0;
const ABOVE: f32 = 36.0;

/// The design describes the folder at this width.
const UNIT: f32 = WIDTH / 196.0;
const RADIUS: f32 = 12.9 * UNIT;
const FRONT: f32 = 77.7 * UNIT;
const BLUR: f32 = WIDTH * 0.035;
const SATURATION: f32 = 1.5;

/// Pixels for one unit in the small picture behind the front. Three box filters of this
/// radius then have the wanted blur.
const BOX: usize = 3;
const COARSE: f32 = 3.464 / BLUR;

struct Sheet {
    /// Parts of the size of the folder.
    place: Rect,
    /// Degrees.
    turn: f32,
    photo: Option<usize>,
}

/// Two photos, and a document in front of them.
const SHEETS: [Sheet; 3] = [
    Sheet {
        place: Rect::new(0.06, 0.12, 0.56, 0.62),
        turn: -4.0,
        photo: Some(0),
    },
    Sheet {
        place: Rect::new(0.60, 0.10, 0.32, 0.62),
        turn: 5.0,
        photo: Some(1),
    },
    Sheet {
        place: Rect::new(0.33, 0.14, 0.36, 0.64),
        turn: 1.0,
        photo: None,
    },
];

/// Lines of the document: distance from the top, length and height, as parts of its size.
const HEADING: [f32; 3] = [0.10, 0.56, 0.047];
const LINES: [[f32; 3]; 6] = [
    [0.20, 0.34, 0.024],
    [0.30, 0.76, 0.024],
    [0.37, 0.70, 0.024],
    [0.44, 0.74, 0.024],
    [0.51, 0.76, 0.024],
    [0.58, 0.40, 0.024],
];

/// Cut from docs/design/assets/samples.
const PHOTOS: [&[u8]; 2] = [
    include_bytes!("../../assets/images/fjord.jpg"),
    include_bytes!("../../assets/images/dawn.jpg"),
];

pub struct Folder {
    studio: Studio,
    photos: [IWICBitmapSource; 2],
    /// The last picture, because the folder rarely changes while the rest does.
    drawn: Option<(Key, Pixels)>,
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    scale: f32,
    theme: Theme,
    pose: FolderPose,
}

impl Folder {
    pub fn new(studio: Studio) -> Result<Self> {
        Ok(Self {
            photos: [studio.decode(PHOTOS[0])?, studio.decode(PHOTOS[1])?],
            studio,
            drawn: None,
        })
    }

    /// Draws the folder with its upper left corner at `x`, `y`.
    pub fn draw(
        &mut self,
        canvas: &Canvas,
        x: f32,
        y: f32,
        theme: &Theme,
        pose: FolderPose,
    ) -> Result<()> {
        // While the application is installed the contents rise very slowly. Steps of a pixel
        // look the same and need a new picture only now and then.
        let steps = |value: f32, count: f32| (value * count).round() / count;
        let key = Key {
            scale: canvas.scale,
            theme: *theme,
            pose: FolderPose {
                lift: steps(pose.lift, HEIGHT * canvas.scale),
                filled: steps(pose.filled, 64.0),
            },
        };
        if self.drawn.as_ref().is_none_or(|(drawn, _)| *drawn != key) {
            self.drawn = Some((key, self.picture(&key)?));
        }
        if let Some((_, pixels)) = &self.drawn {
            let at = canvas.snap(Rect::new(x - MARGIN, y - ABOVE, 0.0, 0.0));
            let place = Rect::new(
                at.x,
                at.y,
                pixels.width as f32 / canvas.scale,
                pixels.height as f32 / canvas.scale,
            );
            let bitmap = pixels.bitmap(canvas.target)?;
            // SAFETY: the rectangle lives until the call returns.
            unsafe {
                canvas.target.DrawBitmap(
                    &bitmap,
                    Some(&place.raw()),
                    canvas.alpha,
                    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
                    None,
                );
            }
        }
        Ok(())
    }

    fn picture(&self, key: &Key) -> Result<Pixels> {
        let Key { scale, theme, pose } = *key;
        let colors = &theme.colors;
        let size = |length: f32| (length * scale).ceil() as u32;
        self.studio.draw(
            size(WIDTH + MARGIN * 2.0),
            size(HEIGHT + ABOVE + MARGIN),
            |target| {
                let canvas = Canvas::new(target, scale)?;
                let origin = ((MARGIN * scale).round(), (ABOVE * scale).round());
                place(target, scale, origin, None);
                let back = canvas.shape((0.0, RADIUS), &back())?;
                let front = Rect::new(0.0, HEIGHT - FRONT, WIDTH, FRONT);
                if theme.high_contrast {
                    let line = canvas.brush(colors.text)?;
                    let inside = canvas.brush(colors.content)?;
                    // SAFETY: plain calls.
                    unsafe {
                        target.FillGeometry(&back, &inside, None);
                        target.DrawGeometry(&back, &line, canvas.hair(1.0), &canvas.round);
                    }
                    canvas.fill(front, RADIUS, colors.content)?;
                    return canvas.outline(front, RADIUS, 1.0, colors.text);
                }
                let brush = canvas.gradient(
                    [colors.folder_back_top, colors.folder_back_bottom],
                    0.0,
                    HEIGHT,
                )?;
                // SAFETY: a plain call.
                unsafe { target.FillGeometry(&back, &brush, None) };
                let room = Rect::new(-MARGIN, -ABOVE, WIDTH + 2.0 * MARGIN, ABOVE + HEIGHT - 1.0);
                // SAFETY: the rectangle lives until the call returns.
                unsafe {
                    target.PushAxisAlignedClip(&room.raw(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                let sheets = self.sheets(&canvas, origin, &theme, pose);
                // SAFETY: ends the clip from above, also after an error.
                unsafe { target.PopAxisAlignedClip() };
                sheets?;
                canvas.shadow(
                    front,
                    RADIUS,
                    Shadow {
                        y: -2.0,
                        blur: 8.0,
                        spread: 0.0,
                        color: Color {
                            a: 0.08,
                            ..rgb(0x28_1E14)
                        },
                    },
                )?;
                self.frosted(&canvas, &theme, pose, front)
            },
        )
    }

    /// The front lets the contents through, blurred.
    fn frosted(&self, canvas: &Canvas, theme: &Theme, pose: FolderPose, front: Rect) -> Result<()> {
        let size = |length: f32| (length * COARSE).ceil() as u32;
        let mut behind = self.studio.draw(size(WIDTH), size(HEIGHT), |target| {
            let canvas = Canvas::new(target, COARSE)?;
            let all = Rect::new(-1.0, -1.0, WIDTH + 2.0, HEIGHT + 2.0);
            canvas.fill(all, 0.0, theme.colors.folder_back_bottom)?;
            self.sheets(&canvas, (0.0, 0.0), theme, pose)
        })?;
        blur(&mut behind);
        filter(&mut behind, SATURATION, theme.folder_brightness);
        tint(&mut behind, theme.folder_front, front);
        let bitmap = behind.bitmap(canvas.target)?;
        let shape = front.rounded(RADIUS);
        // SAFETY: plain calls; every argument lives until its call returns.
        unsafe {
            let brush = canvas.target.CreateBitmapBrush(
                &bitmap,
                Some(&D2D1_BITMAP_BRUSH_PROPERTIES {
                    extendModeX: D2D1_EXTEND_MODE_CLAMP,
                    extendModeY: D2D1_EXTEND_MODE_CLAMP,
                    interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                }),
                None,
            )?;
            let size = 1.0 / COARSE;
            brush.SetTransform(&matrix!(size, 0.0, 0.0, size, 0.0, 0.0));
            canvas.target.FillRoundedRectangle(&shape, &brush);
            let light =
                canvas.shape((front.x, front.y + RADIUS), &edge(front, canvas.hair(1.0)))?;
            let color = canvas.brush(theme.colors.folder_edge)?;
            canvas.target.FillGeometry(&light, &color, None);
        }
        canvas.outline(front, RADIUS, 0.5, theme.colors.folder_ring)
    }

    fn sheets(
        &self,
        canvas: &Canvas,
        origin: (f32, f32),
        theme: &Theme,
        pose: FolderPose,
    ) -> Result<()> {
        if pose.filled <= 0.0 {
            return Ok(());
        }
        let mut canvas = Canvas::new(canvas.target, canvas.scale)?;
        canvas.alpha = pose.filled;
        let radius = 3.5 * UNIT;
        for sheet in &SHEETS {
            let rect = Rect::new(
                sheet.place.x * WIDTH,
                (sheet.place.y - pose.lift) * HEIGHT,
                sheet.place.w * WIDTH,
                sheet.place.h * HEIGHT,
            );
            place(
                canvas.target,
                canvas.scale,
                origin,
                Some((rect, sheet.turn)),
            );
            for shadow in theme.paper_shadow {
                canvas.shadow(rect, radius, *shadow)?;
            }
            match sheet.photo {
                Some(photo) => self.photo(&canvas, photo, rect, radius)?,
                None => document(&canvas, theme, rect, radius)?,
            }
        }
        place(canvas.target, canvas.scale, origin, None);
        Ok(())
    }

    fn photo(&self, canvas: &Canvas, photo: usize, rect: Rect, radius: f32) -> Result<()> {
        // SAFETY: plain calls; every argument lives until its call returns.
        unsafe {
            let bitmap = canvas
                .target
                .CreateBitmapFromWicBitmap(&self.photos[photo], None)?;
            let size = bitmap.GetSize();
            let brush = canvas.target.CreateBitmapBrush(
                &bitmap,
                Some(&D2D1_BITMAP_BRUSH_PROPERTIES {
                    extendModeX: D2D1_EXTEND_MODE_CLAMP,
                    extendModeY: D2D1_EXTEND_MODE_CLAMP,
                    interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                }),
                None,
            )?;
            brush.SetOpacity(canvas.alpha);
            brush.SetTransform(&matrix!(
                rect.w / size.width,
                0.0,
                0.0,
                rect.h / size.height,
                rect.x,
                rect.y
            ));
            canvas
                .target
                .FillRoundedRectangle(&rect.rounded(radius), &brush);
        }
        Ok(())
    }
}

fn document(canvas: &Canvas, theme: &Theme, rect: Rect, radius: f32) -> Result<()> {
    let fill = |rect: Rect, radius: f32, color| -> Result<()> {
        let brush = canvas.brush(color)?;
        // SAFETY: the rectangle lives until the call returns.
        unsafe {
            canvas
                .target
                .FillRoundedRectangle(&rect.rounded(radius), &brush);
        }
        Ok(())
    };
    fill(rect, radius, theme.colors.paper)?;
    let line = |[top, width, height]: [f32; 3]| {
        Rect::new(
            rect.x + rect.w * 0.12,
            rect.y + rect.h * top,
            rect.w * width,
            rect.h * height,
        )
    };
    let heading = line(HEADING);
    fill(heading, heading.h / 2.0, theme.colors.paper_text)?;
    for at in LINES {
        let line = line(at);
        fill(line, line.h / 2.0, theme.colors.paper_line)?;
    }
    Ok(())
}

/// Outline of the back with its tab, from the left end of the upper left corner.
fn back() -> [Part; 10] {
    let at = |x: f32, y: f32| (x * UNIT, y * UNIT);
    // A corner of the design, a quadratic curve, written as a cubic one.
    let corner = |from: (f32, f32), over: (f32, f32), to: (f32, f32)| {
        let near = |end: (f32, f32)| {
            (
                end.0 + (over.0 - end.0) * 2.0 / 3.0,
                end.1 + (over.1 - end.1) * 2.0 / 3.0,
            )
        };
        Part::Curve(near(from), near(to), to)
    };
    let bottom = HEIGHT / UNIT;
    [
        corner(at(0.0, 12.9), at(0.0, 0.0), at(12.9, 0.0)),
        Part::Line(at(62.7, 0.0)),
        Part::Curve(at(72.5, 0.0), at(73.5, 11.4), at(83.3, 11.4)),
        Part::Line(at(183.1, 11.4)),
        corner(at(183.1, 11.4), at(196.0, 11.4), at(196.0, 24.3)),
        Part::Line(at(196.0, bottom - 12.9)),
        corner(
            at(196.0, bottom - 12.9),
            at(196.0, bottom),
            at(183.1, bottom),
        ),
        Part::Line(at(12.9, bottom)),
        corner(at(12.9, bottom), at(0.0, bottom), at(0.0, bottom - 12.9)),
        Part::Line(at(0.0, 12.9)),
    ]
}

/// Light on the upper edge, `width` wide, that runs out around the corners: the shape of the
/// front without the same shape moved down.
fn edge(front: Rect, width: f32) -> [Part; 6] {
    // Turns a curve into a quarter of a circle.
    const ROUND: f32 = 0.5523 * RADIUS;
    let (left, right, side) = (front.x, front.right(), front.y + RADIUS);
    let (inner_left, inner_right) = (left + RADIUS, right - RADIUS);
    let (top, below) = (front.y, front.y + width);
    [
        Part::Curve(
            (left, side - ROUND),
            (inner_left - ROUND, top),
            (inner_left, top),
        ),
        Part::Line((inner_right, top)),
        Part::Curve(
            (inner_right + ROUND, top),
            (right, side - ROUND),
            (right, side),
        ),
        Part::Curve(
            (right, side - ROUND + width),
            (inner_right + ROUND, below),
            (inner_right, below),
        ),
        Part::Line((inner_left, below)),
        Part::Curve(
            (inner_left - ROUND, below),
            (left, side - ROUND + width),
            (left, side),
        ),
    ]
}

/// Draws from `origin` in pixels on, turned around the middle of a rectangle.
fn place(target: &ID2D1RenderTarget, scale: f32, origin: (f32, f32), turned: Option<(Rect, f32)>) {
    let (rect, degrees) = turned.unwrap_or_default();
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (x, y) = rect.center();
    // SAFETY: the matrix lives until the call returns.
    unsafe {
        target.SetTransform(&matrix!(
            scale * cos,
            scale * sin,
            -scale * sin,
            scale * cos,
            scale * (x - x * cos + y * sin) + origin.0,
            scale * (y - x * sin - y * cos) + origin.1
        ));
    }
}

/// Three box filters in each direction come close to a Gaussian one.
fn blur(pixels: &mut Pixels) {
    let (width, height) = (pixels.width as usize, pixels.height as usize);
    let mut pass = |count: usize, length: usize, step: usize, next: usize| {
        let mut line = vec![0u32; length];
        for start in 0..count {
            for channel in 0..4 {
                let at = |index: usize| (start * next + index * step) * 4 + channel;
                for (index, value) in line.iter_mut().enumerate() {
                    let window = index as isize - BOX as isize..=(index + BOX) as isize;
                    *value = window
                        .map(|index| {
                            let index = index.clamp(0, length as isize - 1) as usize;
                            u32::from(pixels.data[at(index)])
                        })
                        .sum();
                }
                let size = 2 * BOX as u32 + 1;
                for (index, value) in line.iter().enumerate() {
                    pixels.data[at(index)] = ((value + size / 2) / size) as u8;
                }
            }
        }
    };
    for _ in 0..3 {
        pass(height, width, 1, width);
        pass(width, height, width, 1);
    }
}

/// `saturate()` and `brightness()` of CSS.
fn filter(pixels: &mut Pixels, saturation: f32, brightness: f32) {
    for pixel in pixels.data.as_chunks_mut::<4>().0 {
        let [b, g, r] = [0, 1, 2].map(|channel| f32::from(pixel[channel]));
        let gray = 0.213 * r + 0.715 * g + 0.072 * b;
        for (channel, value) in [b, g, r].into_iter().enumerate() {
            let value = (gray + (value - gray) * saturation) * brightness;
            pixel[channel] = value.round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Lays the translucent colours of the front over what is behind it.
fn tint(pixels: &mut Pixels, [top, bottom]: Gradient, front: Rect) {
    let mix = |from: f32, to: f32, part: f32| from + (to - from) * part;
    let rows = pixels.data.chunks_exact_mut(pixels.width as usize * 4);
    for (row, line) in rows.enumerate() {
        let y = (row as f32 + 0.5) / COARSE;
        let part = ((y - front.y) / front.h).clamp(0.0, 1.0);
        let alpha = mix(top.a, bottom.a, part);
        let over = [(top.b, bottom.b), (top.g, bottom.g), (top.r, bottom.r)]
            .map(|(top, bottom)| mix(top.into(), bottom.into(), part));
        for pixel in line.as_chunks_mut::<4>().0 {
            for (value, over) in pixel.iter_mut().zip(over) {
                *value = mix((*value).into(), over, alpha).round() as u8;
            }
        }
    }
}
