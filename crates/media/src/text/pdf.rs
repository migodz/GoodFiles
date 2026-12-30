//! PDF: glyphs with their places become lines, and lines become paragraphs.

use super::{Stop, Text};
use crate::source::{Source, whole};
use gf_contracts::ErrorCode;
use hayro_interpret::font::GlyphRun;
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::hayro_syntax::{LoadPdfError, Pdf};
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect, Vec2};

use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, RenderContent, SoftMask, interpret_page,
};

/// The reader needs the whole file in memory.
const LARGEST_FILE: u64 = 1 << 30;

pub fn read(mut file: Source, text: &mut Text) -> Result<(), Stop> {
    let bytes = whole(&mut file, LARGEST_FILE)??;
    let pdf = Pdf::new(bytes).map_err(|error| match error {
        LoadPdfError::Decryption(_) => ErrorCode::PasswordRequired,
        LoadPdfError::Invalid => ErrorCode::Corrupt,
    })?;
    let cache = InterpreterCache::new();
    for (number, page) in (1..).zip(pdf.pages().iter()) {
        text.page(number);
        let mut lines = Lines::default();
        read_page(page, &cache, &pdf, &mut lines);
        for paragraph in lines.paragraphs() {
            text.add(&paragraph)?;
        }
    }
    Ok(())
}

fn read_page<'a>(page: &Page<'a>, cache: &InterpreterCache<'a>, pdf: &'a Pdf, lines: &mut Lines) {
    let settings = InterpreterSettings {
        render_content: RenderContent::all(),
        ..Default::default()
    };
    let (width, height) = page.render_dimensions();
    // Upright and with y pointing down, also for pages that are shown rotated.
    let transform = Affine::new(page.initial_transform(true).as_coeffs());
    let area = Rect::new(0.0, 0.0, width.into(), height.into());
    let mut context = Context::new(transform, area, cache, pdf.xref(), settings);
    interpret_page(page, &mut context, lines);
}

/// A line of text and where it lies.
struct Line {
    text: String,
    start: Point,
    end: Point,
    /// Height of an em on the page.
    size: f64,
    /// Direction in which the text runs, of length one.
    along: Vec2,
}

#[derive(Default)]
struct Lines(Vec<Line>);

impl Lines {
    fn add(&mut self, c: &str, start: Point, end: Point, size: f64, along: Vec2) {
        if let Some(line) = self.0.last_mut()
            && line.continues(start, size, along)
        {
            // A gap without a space character, as most programs write it.
            let gap = (start - line.end).dot(line.along);
            if gap > 0.2 * size
                && !line.text.ends_with(' ')
                && !(wide_end(&line.text) && gap < size)
            {
                line.text.push(' ');
            }
            line.text.push_str(c);
            line.end = end;
            line.size = line.size.max(size);
            return;
        }
        self.0.push(Line {
            text: c.to_owned(),
            start,
            end,
            size,
            along,
        });
    }

    fn paragraphs(self) -> Vec<String> {
        let mut paragraphs: Vec<String> = Vec::new();
        let mut last: Option<Line> = None;
        for line in self.0 {
            if line.text.trim().is_empty() {
                continue;
            }
            match (paragraphs.last_mut(), &last) {
                (Some(paragraph), Some(last)) if last.goes_on_with(&line) => {
                    join(paragraph, &line.text);
                }
                _ => paragraphs.push(line.text.clone()),
            }
            last = Some(line);
        }
        paragraphs
    }
}

impl Line {
    fn continues(&self, start: Point, size: f64, along: Vec2) -> bool {
        let step = start - self.end;
        // Raised and lowered characters stay in the line.
        self.along.dot(along) > 0.99
            && step.cross(self.along).abs() < 0.5 * self.size.max(size)
            && (-0.5 * size..3.0 * size).contains(&step.dot(self.along))
    }

    /// Whether the next line belongs to the same paragraph: directly below, of the same size,
    /// and not after a line that ends early.
    fn goes_on_with(&self, next: &Self) -> bool {
        let below = Vec2::new(-self.along.y, self.along.x);
        let step = next.start - self.start;
        let distance = step.dot(below);
        let length = (self.end - self.start).dot(self.along);
        let next_length = (next.end - next.start).dot(next.along);
        self.along.dot(next.along) > 0.99
            && (0.85..1.18).contains(&(next.size / self.size))
            && distance > 0.5 * self.size
            && distance < 2.0 * self.size
            // An indented line begins a paragraph; the first line itself is indented.
            && (-3.0 * self.size..0.8 * self.size).contains(&step.dot(self.along))
            && length > 0.75 * next_length
    }
}

/// Chinese and Japanese are written without spaces.
fn is_wide(c: char) -> bool {
    matches!(c, '\u{2E80}'..='\u{A4CF}' | '\u{F900}'..='\u{FAFF}' | '\u{FE30}'..='\u{FE4F}'
        | '\u{FF00}'..='\u{FF60}' | '\u{20000}'..='\u{3FFFF}' | '\u{2014}' | '\u{2018}'..='\u{201D}')
}

fn wide_end(text: &str) -> bool {
    text.chars().next_back().is_some_and(is_wide)
}

fn join(paragraph: &mut String, line: &str) {
    let line = line.trim_start();
    let next = line.chars().next().unwrap_or(' ');
    paragraph.truncate(paragraph.trim_end().len());
    let mut end = paragraph.chars().rev();
    match (end.next(), end.next()) {
        // A word divided at the end of the line.
        (Some('-' | '\u{AD}'), Some(before)) if before.is_alphabetic() && next.is_lowercase() => {
            paragraph.pop();
        }
        (Some(last), _) if is_wide(last) || is_wide(next) => {}
        _ => paragraph.push(' '),
    }
    paragraph.push_str(line);
}

impl<'a> Device<'a> for Lines {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        use hayro_interpret::font::Glyph;
        for glyph in run.glyphs() {
            let Some(unicode) = glyph.as_unicode() else {
                continue;
            };
            let advance = match &**glyph {
                Glyph::Outline(outline) => outline.advance_width(),
                Glyph::Type3(shape) => shape.advance_width(),
            };
            // Glyphs are 1000 units high.
            let place = props.transform * glyph.transform();
            let start = place * Point::ZERO;
            let vertical = run.writing_mode() == hayro_interpret::hayro_cmap::WritingMode::Vertical;
            let advance = f64::from(advance.unwrap_or(500.0));
            let end = place
                * match vertical {
                    true => Point::new(0.0, -1000.0),
                    false => Point::new(advance, 0.0),
                };
            let along = end - start;
            let along = match along.hypot() {
                length if length > 1e-6 && length.is_finite() => along / length,
                _ => continue,
            };
            let size = ((place * Point::new(0.0, 1000.0)) - start).hypot();
            let mut buffer = [0; 4];
            let characters = match &unicode {
                hayro_interpret::hayro_cmap::BfString::Char(c) => &*c.encode_utf8(&mut buffer),
                hayro_interpret::hayro_cmap::BfString::String(text) => text,
            };
            if size > 0.0 && size.is_finite() {
                self.add(characters, start, end, size, along);
            }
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
