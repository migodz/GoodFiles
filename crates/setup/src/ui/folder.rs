//! The folder of the application with its contents showing through the frosted front, as in
//! docs/design/foundations.md, section 8.

use super::canvas::{Canvas, Part, Rect, matrix};
use super::model::FolderPose;
use super::pixels::{Pixels, Studio};
use super::theme::{Color, Shadow, Theme, rgb};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Imaging::IWICBitmapSource;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{Interface, Result};

pub const WIDTH: f32 = 176.0;
pub const HEIGHT: f32 = 120.0;

/// Room for shadows, and above the folder for contents that stand out of it.
const MARGIN: f32 = 12.0;
const ABOVE: f32 = 36.0;

/// The design describes the folder at this width.
const UNIT: f32 = WIDTH / 196.0;
const RADIUS: f32 = 12.9 * UNIT;
const FRONT: Rect = Rect::new(0.0, HEIGHT - 77.7 * UNIT, WIDTH, 77.7 * UNIT);
const FRONT_SHADOW: Shadow = Shadow {
    y: -2.0,
    blur: 8.0,
    spread: 0.0,
    color: Color {
        a: 0.08,
        ..rgb(0x28_1E14)
    },
};
const BLUR: f32 = WIDTH * 0.035;
const SATURATION: f32 = 1.5;

/// From where a sheet drops into the folder, as a part of the height.
const DROP: f32 = 0.24;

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

/// What the parts of the folder are made with.
pub struct Painter {
    studio: Studio,
    photos: [IWICBitmapSource; 2],
}

/// The folder as it is now.
#[derive(Default)]
pub struct Folder {
    layers: Option<Layers>,
    /// What somebody is painting.
    wanted: Option<(f32, Theme)>,
    /// The last picture, because the folder rarely changes while the rest does.
    drawn: Option<(Places, Pixels)>,
}

/// The parts of the folder, each on a picture of the whole. They are drawn once, larger than
/// needed, so that their edges are smooth in every direction. A movement only lays them over
/// each other by whole pixels.
pub struct Layers {
    scale: f32,
    theme: Theme,
    back: Pixels,
    /// None of these with a contrast theme.
    sheets: Vec<Pixels>,
    front: Option<Front>,
}

struct Front {
    shadow: Pixels,
    shape: Pixels,
    /// Light and lines on the edge.
    edge: Pixels,
}

/// How many pixels lower than usual each sheet is, and how opaque.
type Places = [(i32, f32); 3];

impl Folder {
    pub fn is_ready(&self) -> bool {
        self.layers.is_some()
    }

    /// Whether [`Layers`] for this have to be painted, which takes too long for the thread of
    /// the window. Says so only once.
    pub fn needs(&mut self, scale: f32, theme: &Theme) -> bool {
        let wanted = Some((scale, *theme));
        let known = self
            .layers
            .as_ref()
            .map(|layers| (layers.scale, layers.theme));
        if self.wanted.or(known) == wanted {
            return false;
        }
        self.wanted = wanted;
        true
    }

    pub fn receive(&mut self, layers: Layers) {
        // Others may be on their way when the scaling or the theme changes twice.
        if self
            .wanted
            .is_none_or(|wanted| wanted == (layers.scale, layers.theme))
        {
            self.wanted = None;
            self.layers = Some(layers);
            self.drawn = None;
        }
    }

    /// Draws the folder with its upper left corner at `x`, `y`. Until its layers for a new
    /// scaling are there, it stretches those that it has.
    pub fn draw(&mut self, canvas: &Canvas, x: f32, y: f32, pose: FolderPose) -> Result<()> {
        let Some(layers) = &self.layers else {
            return Ok(());
        };
        let scale = layers.scale;
        let places = pose.sheets.map(|inside| {
            let up = pose.lift + (1.0 - inside) * DROP;
            // Opaque well before it is in the folder.
            let alpha = (inside * 1.6).min(1.0);
            (-(up * HEIGHT * scale).round() as i32, alpha)
        });
        if self
            .drawn
            .as_ref()
            .is_none_or(|(drawn, _)| *drawn != places)
        {
            self.drawn = Some((places, layers.picture(places)));
        }
        if let Some((_, pixels)) = &self.drawn {
            let at = canvas.snap(Rect::new(x - MARGIN, y - ABOVE, 0.0, 0.0));
            let place = Rect::new(
                at.x,
                at.y,
                pixels.width as f32 / scale,
                pixels.height as f32 / scale,
            );
            let bitmap = pixels.bitmap(canvas.target)?;
            // SAFETY: the rectangle lives until the call returns.
            unsafe {
                canvas.target.DrawBitmap(
                    &bitmap,
                    Some(&place.raw()),
                    canvas.alpha,
                    if scale == canvas.scale {
                        D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
                    } else {
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
                    },
                    None,
                );
            }
        }
        Ok(())
    }
}

impl Layers {
    /// On a thread that does nothing else.
    pub fn paint(scale: f32, theme: &Theme) -> Result<Self> {
        // SAFETY: plain calls, on a thread that ends afterwards.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let painted = Painter::new().and_then(|painter| painter.layers(scale, theme));
        // SAFETY: nothing of COM is left on this thread.
        unsafe { CoUninitialize() };
        painted
    }
}

impl Painter {
    /// The thread must have initialised COM.
    pub fn new() -> Result<Self> {
        let studio = Studio::new()?;
        Ok(Self {
            photos: [studio.decode(PHOTOS[0])?, studio.decode(PHOTOS[1])?],
            studio,
        })
    }

    pub fn layers(&self, scale: f32, theme: &Theme) -> Result<Layers> {
        let colors = &theme.colors;
        let size = |length: f32| (length * scale).ceil() as u32;
        let (width, height) = (size(WIDTH + MARGIN * 2.0), size(HEIGHT + ABOVE + MARGIN));
        let draw = |turned: Rect, degrees: f32, paint: &dyn Fn(&Canvas) -> Result<()>| {
            self.studio.draw_smoothly(width, height, scale, |canvas| {
                canvas.placed((MARGIN, ABOVE), turned, degrees);
                paint(canvas)
            })
        };
        let level = Rect::default();
        let contrast = theme.high_contrast;
        let back = draw(level, 0.0, &|canvas| {
            let fill = |inset: f32, brush: &ID2D1Brush| -> Result<()> {
                let (start, parts) = back(inset);
                let shape = canvas.shape(start, &parts)?;
                // SAFETY: a plain call.
                unsafe { canvas.target.FillGeometry(&shape, brush, None) };
                Ok(())
            };
            if !contrast {
                let colors = [colors.folder_back_top, colors.folder_back_bottom];
                return fill(0.0, &canvas.gradient(colors, 0.0, HEIGHT)?);
            }
            // Leaves a line around it.
            fill(0.0, &canvas.brush(colors.text)?.cast()?)?;
            fill(canvas.hair(1.0), &canvas.brush(colors.content)?.cast()?)?;
            canvas.fill(FRONT, RADIUS, colors.content)?;
            canvas.outline(FRONT, RADIUS, 1.0, colors.text)
        })?;
        let mut sheets = Vec::new();
        let mut front = None;
        if !contrast {
            let shadow = |shadow: &Shadow, rect: Rect, radius: f32, degrees: f32| {
                let blurry = self.studio.draw(width, height, |target| {
                    let canvas = Canvas::new(target, scale)?;
                    canvas.placed((MARGIN, ABOVE + shadow.y), rect, degrees);
                    let rect = rect.grown(shadow.spread);
                    canvas.fill(rect, radius + shadow.spread, shadow.color)
                })?;
                // The blur of CSS is two deviations.
                Result::Ok(blurry.blurred(shadow.blur / 2.0 * scale))
            };
            for sheet in &SHEETS {
                let rect = Rect::new(
                    sheet.place.x * WIDTH,
                    sheet.place.y * HEIGHT,
                    sheet.place.w * WIDTH,
                    sheet.place.h * HEIGHT,
                );
                let radius = 3.5 * UNIT;
                let (soft, sharp): (Vec<_>, Vec<_>) = theme
                    .paper_shadow
                    .iter()
                    .rev()
                    .partition(|shadow| shadow.blur > 0.0);
                let mut picture = Pixels::filled(width, height, Color { a: 0.0, ..rgb(0) });
                for soft in soft {
                    picture.cover(&shadow(soft, rect, radius, sheet.turn)?, 0, 1.0);
                }
                let paper = draw(rect, sheet.turn, &|canvas| {
                    for line in &sharp {
                        let rect = canvas.snap(rect).grown(line.spread);
                        rounded(canvas, rect, radius + line.spread, line.color)?;
                    }
                    match sheet.photo {
                        Some(photo) => self.photo(canvas, photo, rect, radius),
                        None => document(canvas, theme, rect, radius),
                    }
                })?;
                picture.cover(&paper, 0, 1.0);
                sheets.push(picture);
            }
            front = Some(Front {
                shadow: shadow(&FRONT_SHADOW, FRONT, RADIUS, 0.0)?,
                shape: draw(level, 0.0, &|canvas| {
                    canvas.fill(FRONT, RADIUS, rgb(0xFF_FFFF))
                })?,
                edge: draw(level, 0.0, &|canvas| {
                    let light = edge(FRONT, canvas.hair(1.0));
                    let light = canvas.shape((FRONT.x, FRONT.y + RADIUS), &light)?;
                    let brush = canvas.brush(colors.folder_edge)?;
                    // SAFETY: a plain call.
                    unsafe { canvas.target.FillGeometry(&light, &brush, None) };
                    canvas.outline(FRONT, RADIUS, 0.5, colors.folder_ring)
                })?,
            });
        }
        Ok(Layers {
            scale,
            theme: *theme,
            back,
            sheets,
            front,
        })
    }

    fn photo(&self, canvas: &Canvas, photo: usize, rect: Rect, radius: f32) -> Result<()> {
        let rect = canvas.snap(rect);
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

impl Layers {
    fn picture(&self, places: Places) -> Pixels {
        let mut picture = self.back.clone();
        let Some(front) = &self.front else {
            return picture;
        };
        let (width, height) = (picture.width, picture.height);
        let mut contents = Pixels::filled(width, height, Color { a: 0.0, ..rgb(0) });
        for (sheet, (down, alpha)) in self.sheets.iter().zip(places) {
            if alpha > 0.0 {
                contents.cover(sheet, down, alpha);
            }
        }
        let pixel = |length: f32| (length * self.scale).round() as u32;
        // Nothing hangs out of the folder below.
        let mut contents = contents.rows(0, pixel(ABOVE) + pixel(HEIGHT - 1.0));
        picture.cover(&contents, 0, 1.0);
        picture.cover(&front.shadow, 0, 1.0);
        // Only what the front shows, and as much above it as its blur reaches.
        let first = pixel(ABOVE + FRONT.y - BLUR * 3.0);
        contents = contents.rows(first, contents.height);
        let color = self.theme.colors.folder_back_bottom;
        let mut behind = Pixels::filled(width, contents.height, color);
        behind.cover(&contents, 0, 1.0);
        let behind = behind.blurred(BLUR * self.scale);
        self.glass(&mut picture, &behind, first, &front.shape);
        picture.cover(&front.edge, 0, 1.0);
        picture
    }

    /// Lays the front over the picture: what is `behind` it from row `first` on, with
    /// `saturate()` and `brightness()` of CSS, and the translucent colours over that.
    fn glass(&self, picture: &mut Pixels, behind: &Pixels, first: u32, shape: &Pixels) {
        let mix = |from: f32, to: f32, part: f32| from + (to - from) * part;
        let [top, bottom] = self.theme.folder_front;
        let row = picture.width as usize * 4;
        let start = first as usize * row;
        let below = picture.data[start..].chunks_exact_mut(row);
        // The last row behind stands for the one that has nothing.
        let last = behind.height.saturating_sub(1) as usize;
        for (index, (line, shape)) in below.zip(shape.data[start..].chunks_exact(row)).enumerate() {
            let y = (first as f32 + index as f32 + 0.5) / self.scale - ABOVE;
            let part = ((y - FRONT.y) / FRONT.h).clamp(0.0, 1.0);
            let alpha = mix(top.a, bottom.a, part);
            let over = [(top.b, bottom.b), (top.g, bottom.g), (top.r, bottom.r)]
                .map(|(top, bottom)| mix(top.into(), bottom.into(), part));
            let behind = &behind.data[index.min(last) * row..][..row];
            let pixels = line.as_chunks_mut::<4>().0.iter_mut();
            let shape = shape.as_chunks::<4>().0.iter();
            for ((pixel, behind), shape) in pixels.zip(behind.as_chunks::<4>().0).zip(shape) {
                if shape[3] == 0 {
                    continue;
                }
                let covered = f32::from(shape[3]) / 255.0;
                let [b, g, r] = [0, 1, 2].map(|channel| f32::from(behind[channel]));
                let gray = 0.213 * r + 0.715 * g + 0.072 * b;
                let mut colors = [255.0; 4];
                for ((color, from), over) in colors.iter_mut().zip([b, g, r]).zip(over) {
                    let vivid = (gray + (from - gray) * SATURATION) * self.theme.folder_brightness;
                    *color = mix(vivid.clamp(0.0, 255.0), over, alpha);
                }
                for (value, color) in pixel.iter_mut().zip(colors) {
                    *value = mix((*value).into(), color, covered).round() as u8;
                }
            }
        }
    }
}

/// Not on whole pixels, because it is turned.
fn rounded(canvas: &Canvas, rect: Rect, radius: f32, color: Color) -> Result<()> {
    let brush = canvas.brush(color)?;
    // SAFETY: the rectangle lives until the call returns.
    unsafe {
        canvas
            .target
            .FillRoundedRectangle(&rect.rounded(radius), &brush);
    }
    Ok(())
}

fn document(canvas: &Canvas, theme: &Theme, rect: Rect, radius: f32) -> Result<()> {
    let rect = canvas.snap(rect);
    rounded(canvas, rect, radius, theme.colors.paper)?;
    let line = |[top, width, height]: [f32; 3], color| {
        let height = rect.h * height;
        let line = Rect::new(
            rect.x + rect.w * 0.12,
            rect.y + rect.h * top,
            rect.w * width,
            height,
        );
        rounded(canvas, line, height / 2.0, color)
    };
    line(HEADING, theme.colors.paper_text)?;
    for at in LINES {
        line(at, theme.colors.paper_line)?;
    }
    Ok(())
}

/// Outline of the back with its tab, smaller by `inset` on every side: the left end of the upper
/// left corner, and the way from there.
fn back(inset: f32) -> ((f32, f32), [Part; 10]) {
    let at = |x: f32, y: f32| {
        let inside = |value: f32, size: f32| inset + value * UNIT * (1.0 - 2.0 * inset / size);
        (inside(x, WIDTH), inside(y, HEIGHT))
    };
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
    let parts = [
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
    ];
    (at(0.0, 12.9), parts)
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
