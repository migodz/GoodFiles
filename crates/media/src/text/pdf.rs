//! PDF: a page is drawn, and what stands where is noted instead of painted.

mod lines;
pub mod script;

pub use lines::Line;

use super::{Stop, Text};
use crate::source::{Source, whole};
use encoding_rs::Encoding;
use gf_contracts::ErrorCode;
use hayro_interpret::font::{Glyph, GlyphRun};
use hayro_interpret::hayro_cmap::{BfString, WritingMode};
use hayro_interpret::hayro_syntax::object::{Dict, String as PdfString};
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::hayro_syntax::{LoadPdfError, Pdf};
use hayro_interpret::kurbo::{Affine, BezPath, Point, Rect, Vec2};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, RenderContent, SoftMask, interpret_page,
};
use lines::Sign;
use unicode_normalization::UnicodeNormalization;

/// The reader needs the whole file in memory.
const LARGEST_FILE: u64 = 1 << 30;
/// Unpacked contents of pages that stay in memory. Those of an ordinary page have a few KB, and
/// those of a drawing several MB.
const MOST_KEPT: usize = 64 << 20;

pub fn open(file: &mut Source) -> Result<Pdf, Stop> {
    let bytes = whole(file, LARGEST_FILE)??;
    Ok(Pdf::new(bytes).map_err(|error| match error {
        LoadPdfError::Decryption(_) => ErrorCode::PasswordRequired,
        LoadPdfError::Invalid => ErrorCode::Corrupt,
    })?)
}

pub fn read(mut file: Source, text: &mut Text) -> Result<(), Stop> {
    let pdf = open(&mut file)?;
    read_pages(pdf, MOST_KEPT, text)
}

/// The library keeps the unpacked contents of every page that was read. When they are longer
/// than `most`, the document is opened again, which needs no second copy of the file.
fn read_pages(mut pdf: Pdf, most: usize, text: &mut Text) -> Result<(), Stop> {
    let mut done = 0;
    loop {
        done += read_some(&pdf, done, most, text)?;
        if done >= pdf.pages().len() {
            return Ok(());
        }
        pdf = Pdf::new(pdf.data().clone()).map_err(|_| ErrorCode::Corrupt)?;
    }
}

/// Reads at least one of the pages after those that are done. Returns how many it read.
fn read_some(pdf: &Pdf, done: usize, most: usize, text: &mut Text) -> Result<usize, Stop> {
    let cache = InterpreterCache::new();
    let (mut count, mut kept) = (0, 0);
    for (number, page) in (1..).zip(pdf.pages().iter()).skip(done) {
        text.page(number)?;
        for paragraph in lines::paragraphs(&lines_of(page, &cache, pdf)) {
            text.add(&paragraph)?;
        }
        count += 1;
        kept += page.page_stream().map_or(0, <[u8]>::len);
        if kept > most {
            break;
        }
    }
    Ok(count)
}

fn read_page<'a>(page: &Page<'a>, cache: &InterpreterCache<'a>, pdf: &'a Pdf, reader: &mut Reader) {
    let settings = InterpreterSettings {
        render_content: RenderContent::all(),
        ..Default::default()
    };
    let (width, height) = page.render_dimensions();
    // Upright and with y pointing down, also for pages that are shown rotated.
    let transform = Affine::new(page.initial_transform(true).as_coeffs());
    let area = Rect::new(0.0, 0.0, width.into(), height.into());
    let mut context = Context::new(transform, area, cache, pdf.xref(), settings);
    interpret_page(page, &mut context, reader);
}

/// The lines of a page, in the order in which they were written.
pub fn lines_of<'a>(page: &Page<'a>, cache: &InterpreterCache<'a>, pdf: &'a Pdf) -> Vec<Line> {
    let mut reader = Reader::default();
    read_page(page, cache, pdf, &mut reader);
    reader.end_group();
    reader.signs.lines()
}

/// Collects what is drawn on a page.
#[derive(Default)]
struct Reader {
    signs: lines::Page,
    /// For each marked part of the page that is open, whether it began the group.
    marks: Vec<bool>,
    group: Option<Group>,
}

/// Glyphs whose text stands beside them, because a glyph stands for several characters or has
/// the name of another one. They count as one sign as large as all of them.
struct Group {
    text: String,
    /// Which way the text runs.
    along: Option<(Vec2, bool)>,
    glyphs: Vec<(Point, Point, f64)>,
}

impl Reader {
    fn end_group(&mut self) {
        let Some(group) = self.group.take() else {
            return;
        };
        let Some((along, vertical)) = group.along else {
            return;
        };
        let length = |glyph: &(Point, Point, f64)| (glyph.1 - glyph.0).dot(along);
        // Marks stand higher or lower than the character.
        let base = group.glyphs.iter().copied();
        let Some(base) = base.reduce(|a, b| if length(&b) > length(&a) { b } else { a }) else {
            return;
        };
        let (mut from, mut to) = (0.0_f64, length(&base));
        for glyph in &group.glyphs {
            let step = glyph.0 - base.0;
            // What the text says on another line has no place of its own.
            if step.cross(along).abs() < base.2 {
                from = from.min(step.dot(along));
                to = to.max(step.dot(along) + length(glyph));
            }
        }
        self.signs.add(&Sign {
            text: &group.text,
            start: base.0 + along * from,
            end: base.0 + along * to,
            size: base.2,
            along,
            vertical,
            given: true,
        });
    }
}

/// Text of a PDF string, with accents as parts of their letters.
fn string_of(bytes: &[u8]) -> String {
    match Encoding::for_bom(bytes) {
        Some((encoding, _)) => encoding.decode(bytes).0.nfc().collect(),
        None => bytes.iter().map(|byte| simple(*byte)).nfc().collect(),
    }
}

/// A character in the encoding that PDF has for its own strings. It is Latin-1 apart from these.
fn simple(byte: u8) -> char {
    const ACCENTS: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const SIGNS: [char; 33] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', '\u{FFFD}', '€',
    ];
    let other = match byte {
        0x18..=0x1F => ACCENTS.get(usize::from(byte - 0x18)),
        0x80..=0xA0 => SIGNS.get(usize::from(byte - 0x80)),
        _ => None,
    };
    other.copied().unwrap_or(char::from(byte))
}

impl<'a> Device<'a> for Reader {
    fn begin_marked_content(&mut self, _: &[u8], properties: Option<&Dict<'_>>) {
        let text = match self.group {
            // The outer text stands for everything within it.
            Some(_) => None,
            None => properties.and_then(|given| given.get::<PdfString>("ActualText")),
        };
        self.marks.push(text.is_some());
        if let Some(text) = text {
            self.group = Some(Group {
                text: string_of(text.as_bytes()),
                along: None,
                glyphs: vec![],
            });
        }
    }

    fn end_marked_content(&mut self) {
        if self.marks.pop() == Some(true) {
            self.end_group();
        }
    }

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        let vertical = run.writing_mode() == WritingMode::Vertical;
        for glyph in run.glyphs() {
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
            let (start, end, along) = (place * start, place * end, along / length);
            if let Some(group) = &mut self.group {
                group.along.get_or_insert((along, vertical));
                group.glyphs.push((start, end, size));
                continue;
            }
            let Some(unicode) = glyph.as_unicode() else {
                continue;
            };
            let mut buffer = [0; 4];
            self.signs.add(&Sign {
                text: match &unicode {
                    BfString::Char(c) => c.encode_utf8(&mut buffer),
                    BfString::String(text) => text,
                },
                start,
                end,
                size,
                along,
                vertical,
                given: false,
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
