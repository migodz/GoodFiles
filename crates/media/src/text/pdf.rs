//! PDF: a page is drawn, and what stands where is noted instead of painted.

mod lines;
pub mod script;

pub use lines::Line;

use super::{Stop, Text};
use crate::source::{Source, whole};
use gf_contracts::ErrorCode;
use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::hayro_syntax::{LoadPdfError, Pdf};
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, RenderContent, SoftMask, interpret_page,
};
use lines::Sign;

/// The reader needs the whole file in memory.
const LARGEST_FILE: u64 = 1 << 30;

pub fn open(file: &mut Source) -> Result<Pdf, Stop> {
    let bytes = whole(file, LARGEST_FILE)??;
    Ok(Pdf::new(bytes).map_err(|error| match error {
        LoadPdfError::Decryption(_) => ErrorCode::PasswordRequired,
        LoadPdfError::Invalid => ErrorCode::Corrupt,
    })?)
}

pub fn read(mut file: Source, text: &mut Text) -> Result<(), Stop> {
    let pdf = open(&mut file)?;
    let cache = InterpreterCache::new();
    for (number, page) in (1..).zip(pdf.pages().iter()) {
        text.page(number);
        for paragraph in lines::paragraphs(&lines_of(page, &cache, &pdf)) {
            text.add(&paragraph)?;
        }
    }
    Ok(())
}

fn read_page<'a>(
    page: &Page<'a>,
    cache: &InterpreterCache<'a>,
    pdf: &'a Pdf,
    signs: &mut lines::Page,
) {
    let settings = InterpreterSettings {
        render_content: RenderContent::all(),
        ..Default::default()
    };
    let (width, height) = page.render_dimensions();
    // Upright and with y pointing down, also for pages that are shown rotated.
    let transform = Affine::new(page.initial_transform(true).as_coeffs());
    let area = Rect::new(0.0, 0.0, width.into(), height.into());
    let mut context = Context::new(transform, area, cache, pdf.xref(), settings);
    interpret_page(page, &mut context, signs);
}

/// The lines of a page, in the order in which they were written.
pub fn lines_of<'a>(page: &Page<'a>, cache: &InterpreterCache<'a>, pdf: &'a Pdf) -> Vec<Line> {
    let mut signs = lines::Page::default();
    read_page(page, cache, pdf, &mut signs);
    signs.lines()
}

impl<'a> Device<'a> for lines::Page {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        let vertical = run.writing_mode() == WritingMode::Vertical;
        for glyph in run.glyphs() {
            let Some(unicode) = glyph.as_unicode() else {
                continue;
            };
            let advance = match &**glyph {
                Glyph::Outline(outline) => outline.advance_width(),
                Glyph::Type3(shape) => shape.advance_width(),
            };
            let advance = f64::from(advance.unwrap_or(500.0)).max(0.0);
            // Glyphs are 1000 units high.
            let place = props.transform * glyph.transform();
            let (start, end, along) = match vertical {
                // The middle of the character, from its top to its bottom.
                true => (
                    Point::new(advance / 2.0, 880.0),
                    Point::new(advance / 2.0, -120.0),
                    Point::new(0.0, -1.0),
                ),
                false => (Point::ZERO, Point::new(advance, 0.0), Point::new(1.0, 0.0)),
            };
            let along = place * along - place * Point::ZERO;
            let size = (place * Point::new(0.0, 1000.0) - place * Point::ZERO).hypot();
            let length = along.hypot();
            let usual = |value: f64| value > 1e-9 && value.is_finite();
            if !usual(size) || !usual(length) {
                continue;
            }
            let mut buffer = [0; 4];
            self.add(&Sign {
                text: match &unicode {
                    BfString::Char(c) => c.encode_utf8(&mut buffer),
                    BfString::String(text) => text,
                },
                start: place * start,
                end: place * end,
                size,
                along: along / length,
                vertical,
            });
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

#[cfg(test)]
mod tests;
