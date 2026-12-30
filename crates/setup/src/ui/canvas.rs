//! Shapes in the look of the design, on top of Direct2D. All sizes are those at 100% scaling.

use super::text::Text;
use super::theme::{Color, Gradient, Shadow};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::{Interface, Result};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// Larger by `by` on every side.
    pub fn grown(&self, by: f32) -> Self {
        Self::new(
            self.x - by,
            self.y - by,
            self.w + by * 2.0,
            self.h + by * 2.0,
        )
    }

    pub fn moved(&self, x: f32, y: f32) -> Self {
        Self::new(self.x + x, self.y + y, self.w, self.h)
    }

    pub fn raw(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.right(),
            bottom: self.bottom(),
        }
    }

    pub fn rounded(&self, radius: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.raw(),
            radiusX: radius,
            radiusY: radius,
        }
    }
}

/// A point for Direct2D. Its type belongs to a crate that this one does not depend on, so it
/// is taken from a structure that has one.
macro_rules! point {
    ($x:expr, $y:expr) => {{
        let mut ellipse = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE::default();
        ellipse.point.X = $x;
        ellipse.point.Y = $y;
        ellipse.point
    }};
}

/// Like `point`: the first two pairs scale and turn, the third moves.
macro_rules! matrix {
    ($a:expr, $b:expr, $c:expr, $d:expr, $x:expr, $y:expr) => {{
        let mut brush = windows::Win32::Graphics::Direct2D::D2D1_BRUSH_PROPERTIES::default();
        brush.transform.M11 = $a;
        brush.transform.M12 = $b;
        brush.transform.M21 = $c;
        brush.transform.M22 = $d;
        brush.transform.M31 = $x;
        brush.transform.M32 = $y;
        brush.transform
    }};
}
pub(super) use matrix;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Minimize,
    Close,
    Check,
    Warning,
    CheckBox,
    CheckBoxOn,
}

pub struct Canvas<'a> {
    pub target: &'a ID2D1RenderTarget,
    factory: ID2D1Factory,
    /// Lines with round ends and corners.
    pub round: ID2D1StrokeStyle,
    /// Pixels for one unit.
    pub scale: f32,
    /// Everything is drawn this much opaque.
    pub alpha: f32,
}

pub fn raw(color: Color, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(color.r) / 255.0,
        g: f32::from(color.g) / 255.0,
        b: f32::from(color.b) / 255.0,
        a: color.a * alpha,
    }
}

impl<'a> Canvas<'a> {
    pub fn new(target: &'a ID2D1RenderTarget, scale: f32) -> Result<Self> {
        // SAFETY: plain calls; the structure lives until the call returns.
        unsafe {
            let factory = target.GetFactory()?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 1.0,
                    ..Default::default()
                },
                None,
            )?;
            let this = Self {
                target,
                factory,
                round,
                scale,
                alpha: 1.0,
            };
            this.moved(0.0);
            Ok(this)
        }
    }

    /// Moves what follows down, by whole pixels so that edges stay sharp.
    pub fn moved(&self, by: f32) {
        let by = (by * self.scale).round();
        // SAFETY: the matrix lives until the call returns.
        unsafe {
            self.target
                .SetTransform(&matrix!(self.scale, 0.0, 0.0, self.scale, 0.0, by));
        }
    }

    /// The nearest place that is on whole pixels.
    pub fn snap(&self, rect: Rect) -> Rect {
        snap(rect, self.scale)
    }

    /// The thinnest line for `width`, on whole pixels.
    pub fn hair(&self, width: f32) -> f32 {
        (width * self.scale).floor().max(1.0) / self.scale
    }

    pub fn brush(&self, color: Color) -> Result<ID2D1SolidColorBrush> {
        // SAFETY: the colour lives until the call returns.
        unsafe {
            self.target
                .CreateSolidColorBrush(&raw(color, self.alpha), None)
        }
    }

    pub fn gradient(&self, colors: Gradient, top: f32, bottom: f32) -> Result<ID2D1Brush> {
        // SAFETY: plain calls; every argument lives until its call returns.
        unsafe {
            let stops = [0, 1].map(|index| D2D1_GRADIENT_STOP {
                position: index as f32,
                color: raw(colors[index], self.alpha),
            });
            let stops = self.target.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let ends = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: point!(0.0, top),
                endPoint: point!(0.0, bottom),
            };
            self.target
                .CreateLinearGradientBrush(&ends, None, &stops)?
                .cast()
        }
    }

    pub fn fill(&self, rect: Rect, radius: f32, color: Color) -> Result<()> {
        let brush = self.brush(color)?;
        // SAFETY: the rectangle lives until the call returns.
        unsafe {
            self.target
                .FillRoundedRectangle(&self.snap(rect).rounded(radius), &brush);
        }
        Ok(())
    }

    /// A line of `width` inside the edge of `rect`.
    pub fn outline(&self, rect: Rect, radius: f32, width: f32, color: Color) -> Result<()> {
        let brush = self.brush(color)?;
        let width = self.hair(width);
        let inner = self.snap(rect).grown(-width / 2.0);
        // SAFETY: the rectangle lives until the call returns.
        unsafe {
            self.target.DrawRoundedRectangle(
                &inner.rounded(radius - width / 2.0),
                &brush,
                width,
                None,
            );
        }
        Ok(())
    }

    /// The focus ring: `width` 2, outside of `rect` after a gap.
    pub fn focus_ring(&self, rect: Rect, radius: f32, gap: f32, color: Color) -> Result<()> {
        let width = self.hair(2.0);
        let outer = self.snap(rect).grown(gap + width);
        self.outline(outer, radius + gap + width, 2.0, color)
    }

    pub fn circle(&self, (x, y): (f32, f32), radius: f32, color: Color) -> Result<()> {
        let brush = self.brush(color)?;
        let mut ellipse = D2D1_ELLIPSE::default();
        ellipse.point.X = x;
        ellipse.point.Y = y;
        ellipse.radiusX = radius;
        ellipse.radiusY = radius;
        // SAFETY: the ellipse lives until the call returns.
        unsafe { self.target.FillEllipse(&ellipse, &brush) };
        Ok(())
    }

    /// A circle of a line with this radius to its middle.
    pub fn ring(&self, (x, y): (f32, f32), radius: f32, width: f32, color: Color) -> Result<()> {
        let brush = self.brush(color)?;
        let mut ellipse = D2D1_ELLIPSE::default();
        ellipse.point.X = x;
        ellipse.point.Y = y;
        ellipse.radiusX = radius;
        ellipse.radiusY = radius;
        // SAFETY: the ellipse lives until the call returns.
        unsafe { self.target.DrawEllipse(&ellipse, &brush, width, None) };
        Ok(())
    }

    pub fn text(&self, text: &Text, x: f32, y: f32, color: Color) -> Result<()> {
        let brush = self.brush(color)?;
        // SAFETY: plain calls.
        unsafe {
            self.target.DrawTextLayout(
                point!(x, y),
                &text.layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    /// Icons of Phosphor (MIT), drawn from the lines they consist of, in a square of `size`.
    pub fn icon(&self, icon: Icon, (x, y): (f32, f32), size: f32, color: Color) -> Result<()> {
        // The icons are designed on 256 units.
        let unit = size / 256.0;
        let lines = |points: &[(f32, f32)], width: f32, color: Color| -> Result<()> {
            let brush = self.brush(color)?;
            for pair in points.windows(2) {
                let [from, to] = [pair[0], pair[1]];
                // SAFETY: a plain call.
                unsafe {
                    self.target.DrawLine(
                        point!(x + from.0 * unit, y + from.1 * unit),
                        point!(x + to.0 * unit, y + to.1 * unit),
                        &brush,
                        width * unit,
                        &self.round,
                    );
                }
            }
            Ok(())
        };
        let part = |left: f32, size: f32| {
            Rect::new(x + left * unit, y + left * unit, size * unit, size * unit)
        };
        match icon {
            Icon::Minimize => {
                // On whole pixels, where a level line would blur between two rows.
                let width = (16.0 * unit * self.scale).round().max(1.0) / self.scale;
                let middle = y + 128.0 * unit;
                let line = Rect::new(x + 32.0 * unit, middle, 192.0 * unit, width);
                self.fill(line, 0.0, color)
            }
            Icon::Close => {
                lines(&[(56.0, 56.0), (200.0, 200.0)], 16.0, color)?;
                lines(&[(200.0, 56.0), (56.0, 200.0)], 16.0, color)
            }
            Icon::Check => lines(
                &[(88.0, 136.0), (112.0, 160.0), (168.0, 104.0)],
                18.0,
                color,
            ),
            Icon::Warning => {
                lines(&[(128.0, 80.0), (128.0, 136.0)], 18.0, color)?;
                self.circle((x + 128.0 * unit, y + 172.0 * unit), 12.0 * unit, color)
            }
            Icon::CheckBox => {
                let rect = self.snap(part(32.0, 192.0));
                self.outline(rect, 16.0 * unit, 16.0 * unit, color)
            }
            Icon::CheckBoxOn => self.fill(part(32.0, 192.0), 16.0 * unit, color),
        }
    }

    /// The mark of the application, in a square of `size`.
    pub fn logo(&self, x: f32, y: f32, size: f32, color: Color) -> Result<()> {
        let unit = size / 20.0;
        let faint = Color {
            a: color.a * 0.32,
            ..color
        };
        let back = Rect::new(x + 2.0 * unit, y + 3.0 * unit, 11.5 * unit, 14.0 * unit);
        let brush = self.brush(faint)?;
        // SAFETY: plain calls; every argument lives until its call returns.
        unsafe {
            self.target
                .FillRoundedRectangle(&back.rounded(3.2 * unit), &brush);
        }
        let at = |(px, py): (f32, f32)| (x + px * unit, y + py * unit);
        let curve = |a, b, to| Part::Curve(at(a), at(b), at(to));
        let front = self.shape(
            at((6.5, 6.2)),
            &[
                curve((6.5, 4.433), (7.933, 3.0), (9.7, 3.0)),
                Part::Line(at((12.4, 3.0))),
                curve((13.25, 3.0), (14.06, 3.34), (14.66, 3.94)),
                Part::Line(at((17.06, 6.34))),
                curve((17.66, 6.94), (18.0, 7.75), (18.0, 8.6)),
                Part::Line(at((18.0, 13.8))),
                curve((18.0, 15.567), (16.567, 17.0), (14.8, 17.0)),
                Part::Line(at((9.7, 17.0))),
                curve((7.933, 17.0), (6.5, 15.567), (6.5, 13.8)),
            ],
        )?;
        let brush = self.brush(color)?;
        // SAFETY: a plain call.
        unsafe { self.target.FillGeometry(&front, &brush, None) };
        Ok(())
    }

    /// A closed shape.
    pub fn shape(&self, start: (f32, f32), parts: &[Part]) -> Result<ID2D1PathGeometry> {
        // SAFETY: plain calls; every argument lives until its call returns.
        unsafe {
            let shape = self.factory.CreatePathGeometry()?;
            let sink = shape.Open()?;
            sink.BeginFigure(point!(start.0, start.1), D2D1_FIGURE_BEGIN_FILLED);
            for part in parts {
                match *part {
                    Part::Line((x, y)) => sink.AddLine(point!(x, y)),
                    Part::Curve(a, b, c) => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: point!(a.0, a.1),
                        point2: point!(b.0, b.1),
                        point3: point!(c.0, c.1),
                    }),
                }
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok(shape)
        }
    }

    /// A soft shadow behind `rect`, made of thin layers. Direct2D can blur, but only on a
    /// graphics card, which this program does without.
    pub fn shadow(&self, rect: Rect, radius: f32, shadow: Shadow) -> Result<()> {
        let rect = rect.moved(0.0, shadow.y).grown(shadow.spread);
        let radius = (radius + shadow.spread).max(0.0);
        if shadow.blur == 0.0 {
            let brush = self.brush(shadow.color)?;
            // SAFETY: the rectangle lives until the call returns.
            unsafe {
                self.target
                    .FillRoundedRectangle(&rect.rounded(radius), &brush);
            }
            return Ok(());
        }
        const LAYERS: usize = 12;
        // How dark a blurred edge is at `at`, from -1 inside to 1 outside.
        let dark = |at: f32| {
            let part = (1.0 - at) / 2.0;
            part * part * (3.0 - 2.0 * part)
        };
        for layer in 0..LAYERS {
            let edge = |index: usize| 1.0 - index as f32 * 2.0 / LAYERS as f32;
            let (outer, inner) = (edge(layer), edge(layer + 1));
            let grown = rect.grown(outer * shadow.blur);
            if grown.w <= 0.0 || grown.h <= 0.0 {
                break;
            }
            let brush = self.brush(Color {
                a: shadow.color.a * (dark(inner) - dark(outer)),
                ..shadow.color
            })?;
            let radius = (radius + outer * shadow.blur).max(0.0);
            // SAFETY: the rectangle lives until the call returns.
            unsafe {
                self.target
                    .FillRoundedRectangle(&grown.rounded(radius), &brush);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Part {
    Line((f32, f32)),
    Curve((f32, f32), (f32, f32), (f32, f32)),
}

pub fn snap(rect: Rect, scale: f32) -> Rect {
    let snap = |value: f32| (value * scale).round() / scale;
    let (x, y) = (snap(rect.x), snap(rect.y));
    Rect::new(x, y, snap(rect.right()) - x, snap(rect.bottom()) - y)
}
