//! Pages of a PDF: their pictures, and the text that lies on them.

use super::system_fonts::Fonts;
use crate::source::Source;
use crate::text::Stop;
use crate::text::pdf::script::{is_wide, wide_end};
use crate::text::pdf::{Line, lines_of, open};
use gf_contracts::ErrorCode;
use gf_contracts::media::{Area, Matches, OutlineItem, PageMatch, PageText, Preview, TextLine};
use hayro::hayro_interpret::{InterpreterCache, InterpreterSettings, TransformExt};
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, ObjRef, Object, ObjectIdentifier, String as PdfString,
};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, Vec2};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{
    Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit, peniko::ImageAlphaType,
};
use hayro::{RenderCache, RenderSettings, render_into};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Pages and bookmarks that are shown.
const MOST_PAGES: usize = 10_000;
const MOST_OUTLINE: usize = 1000;
const DEEPEST_OUTLINE: usize = 10;
/// Pixels of the picture of a page.
const WIDEST: u32 = 8192;
const HIGHEST: f32 = 16_384.0;
const MOST_PIXELS: f32 = 48e6;
const MOST_LINES: usize = 20_000;
/// Text of a page, in bytes.
const LONGEST_PAGE: usize = 4 << 20;
/// Matches that are shown at once.
const MOST_SHOWN: usize = 200;
/// Matches that are counted.
const MOST_MATCHES: usize = 1_000_000;
/// Characters that are looked for.
const LONGEST_SEARCH: usize = 1000;
/// Lines that are kept for the next search, in bytes.
const MOST_KEPT: usize = 64 << 20;

pub struct Document {
    pdf: Pdf,
    fonts: Arc<Fonts>,
    /// Lines of the pages that were read, because people type what they look for letter by
    /// letter.
    lines: RefCell<HashMap<usize, Rc<Vec<Line>>>>,
    kept: Cell<usize>,
    /// The last search, because its further matches are asked for.
    search: RefCell<Option<Search>>,
    /// Of the file.
    length: usize,
}

struct Search {
    wanted: String,
    /// Index of the page, and where the match begins in its searchable text.
    found: Vec<(u32, u32)>,
}

/// Picture of a page: its size in pixels, and four bytes for each of them (RGBA, opaque).
pub struct Drawn {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Document {
    pub fn read(mut file: Source, fonts: Arc<Fonts>) -> Result<Self, Stop> {
        let length = file.len() as usize;
        let pdf = open(&mut file)?;
        match pdf.pages().is_empty() {
            true => Err(ErrorCode::Corrupt.into()),
            false => Ok(Self {
                pdf,
                fonts,
                lines: RefCell::default(),
                kept: Cell::new(0),
                search: RefCell::default(),
                length,
            }),
        }
    }

    /// The address is left empty; the application knows it.
    pub fn show(&self) -> Preview {
        let pages = self.pdf.pages();
        Preview::Pages {
            url: String::new(),
            sizes: pages.iter().take(MOST_PAGES).map(size_of).collect(),
            outline: outline(&self.pdf),
        }
    }

    pub fn pages(&self) -> usize {
        self.pdf.pages().len()
    }

    /// Title and author, if the document names them.
    pub fn facts(&self) -> [Option<String>; 2] {
        let facts = self.pdf.metadata();
        [&facts.title, &facts.author].map(|fact| {
            let text = text_of(fact.as_ref()?);
            Some(text.trim().to_owned()).filter(|text| !text.is_empty())
        })
    }

    /// `page` counts from 1.
    fn page(&self, page: u32) -> Result<(usize, &Page<'_>), ErrorCode> {
        let index = (page as usize).wrapping_sub(1);
        let page = self.pdf.pages().get(index).ok_or(ErrorCode::NotFound)?;
        Ok((index, page))
    }

    fn settings(&self) -> InterpreterSettings {
        let fonts = self.fonts.clone();
        InterpreterSettings {
            font_resolver: Arc::new(move |query| fonts.find(query)),
            ..InterpreterSettings::default()
        }
    }

    /// Draws a page on white. It has the width that is asked for, unless that would make it
    /// larger than any screen.
    pub fn draw(&self, page: u32, width: u32) -> Result<Drawn, Stop> {
        let (_, page) = self.page(page)?;
        let (points_wide, points_high) = size_of(page);
        let ratio = points_high / points_wide;
        let widest = (HIGHEST / ratio).min((MOST_PIXELS / ratio).sqrt());
        let width = (width.clamp(1, WIDEST) as f32).min(widest).max(1.0) as u16;
        let height = (f32::from(width) * ratio).round().clamp(1.0, HIGHEST) as u16;
        // Fills the picture to the last pixel, although the height was rounded.
        let scale = Affine::scale_non_uniform(
            f64::from(width) / f64::from(points_wide),
            f64::from(height) / f64::from(points_high),
        );
        let mut context = RenderContext::new(width, height);
        render_into(
            page,
            &RenderCache::new(),
            &self.settings(),
            &RenderSettings::default(),
            &mut context,
            scale * page.initial_transform(true).to_kurbo(),
        );
        context.flush();
        let mut picture = Pixmap::new(width, height);
        let settings = RasterizerSettings {
            target_init: TargetInit::Clear(WHITE),
            ..RasterizerSettings::default()
        };
        context.render_with(&mut picture, &mut Resources::default(), settings);
        Ok(Drawn {
            width: width.into(),
            height: height.into(),
            pixels: picture.take_rgba8(ImageAlphaType::AlphaPremultiplied),
        })
    }

    fn lines(&self, index: usize) -> Rc<Vec<Line>> {
        if let Some(lines) = self.lines.borrow().get(&index) {
            return lines.clone();
        }
        let page = self.pdf.pages().get(index);
        let lines = page.map(|page| lines_of(page, &InterpreterCache::new(), &self.pdf));
        let lines = Rc::new(lines.unwrap_or_default());
        let size: usize = lines.iter().map(|line| 64 + line.text.len() * 4).sum();
        let kept = self.kept.get() + size;
        if kept <= MOST_KEPT {
            self.kept.set(kept);
            self.lines.borrow_mut().insert(index, lines.clone());
        }
        lines
    }

    pub fn text(&self, page: u32) -> Result<PageText, Stop> {
        let (index, page) = self.page(page)?;
        let size = size_of(page);
        let mut length = 0;
        let lines = self.lines(index);
        let lines = lines.iter().take(MOST_LINES).take_while(|line| {
            length += line.text.len();
            length <= LONGEST_PAGE
        });
        let place = |line: &Line| {
            let (area, angle) = place(line, size)?;
            Some(TextLine {
                text: line.text.trim_end().to_owned(),
                area,
                angle,
            })
        };
        Ok(PageText {
            lines: lines.filter_map(place).collect(),
        })
    }

    /// Matches after the first `offset` ones.
    pub fn find(&self, text: &str, offset: u32, alive: &dyn Fn()) -> Matches {
        let wanted = Searchable::of(text.chars().take(LONGEST_SEARCH));
        let mut search = self.search.borrow_mut();
        let known = search.take().filter(|search| search.wanted == wanted);
        let search = search.insert(known.unwrap_or_else(|| self.search(wanted, alive)));
        let mut items = Vec::new();
        let mut open: Option<(u32, Rc<Vec<Line>>, Searchable)> = None;
        for &(index, start) in search.found.iter().skip(offset as usize).take(MOST_SHOWN) {
            let (_, lines, searchable) = match open.take().filter(|(page, ..)| *page == index) {
                Some(known) => open.insert(known),
                None => {
                    let lines = self.lines(index as usize);
                    let searchable = Searchable::read(&lines);
                    open.insert((index, lines, searchable))
                }
            };
            let start = start as usize;
            let size = self
                .pdf
                .pages()
                .get(index as usize)
                .map_or((1.0, 1.0), size_of);
            items.push(PageMatch {
                page: index + 1,
                areas: searchable.areas(start, start + search.wanted.len(), lines, size),
            });
        }
        Matches {
            items,
            total: search.found.len() as u32,
        }
    }

    fn search(&self, wanted: String, alive: &dyn Fn()) -> Search {
        let mut found = Vec::new();
        for index in 0..self.pdf.pages().len() {
            if wanted.is_empty() || found.len() >= MOST_MATCHES {
                break;
            }
            alive();
            let searchable = Searchable::read(&self.lines(index));
            let matches = searchable.text.match_indices(&wanted);
            found.extend(matches.map(|(start, _)| (index as u32, start as u32)));
        }
        found.truncate(MOST_MATCHES);
        Search { wanted, found }
    }

    /// In memory, roughly: the file, and the lines that were or will be read.
    pub fn size(&self) -> usize {
        self.length + MOST_KEPT / 4
    }
}

/// Width and height in points, as the page is shown.
fn size_of(page: &Page) -> (f32, f32) {
    const LARGEST: f32 = 1e6;
    let clean = |length: f32| {
        if length.is_finite() {
            length.clamp(1.0, LARGEST)
        } else {
            1.0
        }
    };
    let (width, height) = page.render_dimensions();
    (clean(width), clean(height))
}

/// The part of a line between two distances from its start: its corner at the top left, as
/// seen by someone who reads the line, and its height.
fn corner_of(line: &Line, from: f64) -> (Vec2, f64) {
    /// How far most characters reach above the line on which they stand.
    const ABOVE: f64 = 0.85;
    const HEIGHT: f64 = 1.15;
    let above = if line.vertical { HEIGHT / 2.0 } else { ABOVE };
    let up = Vec2::new(line.along.y, -line.along.x);
    let corner = line.start.to_vec2() + line.along * from + up * (above * line.size);
    (corner, HEIGHT * line.size)
}

/// An area relative to the page. `None` when numbers in the file are nonsense, because JSON
/// has no other numbers and nobody sees text that lies far outside.
fn area_of(corner: Vec2, width: f64, height: f64, page: (f32, f32)) -> Option<Area> {
    let (wide, high) = (f64::from(page.0), f64::from(page.1));
    let area = [
        corner.x / wide,
        corner.y / high,
        width / wide,
        height / high,
    ];
    let usual = |value: &f64| value.is_finite() && value.abs() < 100.0;
    if !area.iter().all(usual) {
        return None;
    }
    let [x, y, width, height] = area.map(|value| value as f32);
    Some(Area {
        x,
        y,
        width,
        height,
    })
}

/// The area of a line, and the angle by which it is turned around its corner.
fn place(line: &Line, page: (f32, f32)) -> Option<(Area, f32)> {
    let (corner, height) = corner_of(line, 0.0);
    let area = area_of(corner, line.length().max(0.0), height, page)?;
    let degrees = line.along.y.atan2(line.along.x).to_degrees() as f32;
    // Differences that nobody sees are not worth a transformation.
    let angle = if degrees.abs() < 0.05 { 0.0 } else { degrees };
    Some((area, angle))
}

/// The upright area around a part of a line, because matches have no angle.
fn area_around(line: &Line, from: f64, to: f64, page: (f32, f32)) -> Option<Area> {
    let (corner, height) = corner_of(line, from);
    let along = line.along * (to - from).max(0.0);
    let down = Vec2::new(-line.along.y, line.along.x) * height;
    let start = Vec2::new(
        along.x.min(0.0) + down.x.min(0.0),
        along.y.min(0.0) + down.y.min(0.0),
    );
    let width = along.x.abs() + down.x.abs();
    let height = along.y.abs() + down.y.abs();
    area_of(corner + start, width, height, page)
}

/// Text of a page in the form in which it is compared: small letters, and wide ones as narrow
/// ones.
#[derive(Default)]
struct Searchable {
    text: String,
    /// For each character where it begins in `text`, its line, and where it ends in that line,
    /// in bytes. Line ends that became a space belong to no line.
    places: Vec<(usize, usize, u32)>,
}

impl Searchable {
    fn of(text: impl Iterator<Item = char>) -> String {
        let mut clean = String::new();
        for c in text {
            fold(c, &mut clean);
        }
        clean.trim().to_owned()
    }

    fn read(lines: &[Line]) -> Self {
        let mut searchable = Self::default();
        for (index, line) in lines.iter().enumerate() {
            let before = index.checked_sub(1).and_then(|before| lines.get(before));
            if let Some(before) = before {
                searchable.join(before, line);
            }
            for (at, c) in line.text.char_indices() {
                let start = searchable.text.len();
                fold(c, &mut searchable.text);
                let end = (at + c.len_utf8()) as u32;
                if searchable.text.len() > start {
                    searchable.places.push((start, index, end));
                } else if matches!(c, VOICED | HALF_VOICED)
                    && let Some(last) = searchable.places.last_mut()
                {
                    // The mark belongs to the character before it.
                    last.2 = end;
                }
            }
        }
        searchable
    }

    /// A match may go on in the next line of the same paragraph.
    fn join(&mut self, before: &Line, line: &Line) {
        let text = before.text.trim_end();
        let next = line.text.trim_start();
        if !before.goes_on_with(line) {
            // Nobody can type this, so no match reaches beyond.
            self.text.push('\0');
        } else if text.ends_with('-') && next.starts_with(char::is_lowercase) {
            // A word divided at the end of the line.
            while self.text.ends_with([' ', '-']) {
                self.text.pop();
                self.places.pop();
            }
        } else if !(wide_end(text) || next.starts_with(is_wide) || self.text.ends_with(' ')) {
            self.text.push(' ');
        }
    }

    /// One area for each line that the match touches.
    fn areas(&self, start: usize, end: usize, lines: &[Line], page: (f32, f32)) -> Vec<Area> {
        let first = self.places.partition_point(|(at, ..)| *at < start);
        let mut areas = Vec::new();
        let mut open: Option<(usize, f64, f64)> = None;
        let mut close = |open: &mut Option<(usize, f64, f64)>| {
            if let Some((line, from, to)) = open.take()
                && let Some(line) = lines.get(line)
                && let Some(area) = area_around(line, from, to, page)
            {
                areas.push(area);
            }
        };
        for &(at, index, byte) in self.places.get(first..).unwrap_or(&[]) {
            if at >= end {
                break;
            }
            let Some(line) = lines.get(index) else {
                break;
            };
            // The character that ends here or later: a sign can stand for several letters.
            let sign = line.ends.partition_point(|(end, _)| *end < byte);
            let reach = |sign: usize| line.ends.get(sign).map(|(_, reach)| f64::from(*reach));
            let to = reach(sign).unwrap_or(line.length());
            let from = sign.checked_sub(1).and_then(reach).unwrap_or(0.0);
            match &mut open {
                Some((open, _, end)) if *open == index => *end = to,
                _ => {
                    close(&mut open);
                    open = Some((index, from, to));
                }
            }
        }
        close(&mut open);
        areas
    }
}

/// Marks that follow a narrow katakana, where wide ones are one character with their mark.
const VOICED: char = '\u{FF9E}';
const HALF_VOICED: char = '\u{FF9F}';

/// Wide forms of the characters from U+FF61 on.
const KATAKANA: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソ\
    タチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン";

/// Adds a character in the form in which it is compared. White space becomes one space.
fn fold(c: char, to: &mut String) {
    let c = match c {
        // Wide forms of ASCII, which Chinese and Japanese texts use.
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '\u{FF61}'..='\u{FF9D}' => KATAKANA.chars().nth(c as usize - 0xFF61).unwrap_or(c),
        VOICED | HALF_VOICED => {
            let marked = to.chars().next_back().and_then(|last| with_mark(last, c));
            if let Some(marked) = marked {
                to.pop();
                to.push(marked);
            }
            return;
        }
        '\u{AD}' => return,
        c if c.is_whitespace() => {
            if !to.ends_with(' ') {
                to.push(' ');
            }
            return;
        }
        c => c,
    };
    to.extend(c.to_lowercase().filter(|c| *c != '\0'));
}

/// Unicode places the marked forms directly after the character.
fn with_mark(katakana: char, mark: char) -> Option<char> {
    let after = match (katakana, mark) {
        ('ハ' | 'ヒ' | 'フ' | 'ヘ' | 'ホ', HALF_VOICED) => 2,
        ('ウ', VOICED) => return Some('ヴ'),
        ('カ'..='ト' | 'ハ'..='ホ', VOICED) => 1,
        _ => return None,
    };
    char::from_u32(katakana as u32 + after)
}

/// Text in the document's own dictionaries. The standard allows UTF-16, UTF-8 with a mark and
/// an encoding for western languages; Chinese programs write that of their system.
fn text_of(bytes: &[u8]) -> String {
    let bytes = &bytes[..bytes.len().min(4096)];
    if bytes.starts_with(&[0xFE, 0xFF]) || bytes.starts_with(&[0xFF, 0xFE]) {
        return clean(&encoding_rs::UTF_16BE.decode(bytes).0);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return clean(text.trim_start_matches('\u{FEFF}'));
    }
    let guess = crate::text::plain::encoding_of(bytes, true);
    let encoding = match guess.is_single_byte() {
        true => encoding_rs::WINDOWS_1252,
        false => guess,
    };
    clean(&encoding.decode_without_bom_handling(bytes).0)
}

fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(500)
        .collect()
}

/// The bookmarks that lead to a page.
fn outline(pdf: &Pdf) -> Vec<OutlineItem> {
    let mut items = Vec::new();
    let xref = pdf.xref();
    let Some(catalog) = xref.get::<Dict<'_>>(xref.root_id()) else {
        return items;
    };
    let Some(root) = catalog.get::<Dict<'_>>("Outlines") else {
        return items;
    };
    let pages: HashMap<ObjectIdentifier, u32> = (1..)
        .zip(pdf.pages().iter())
        .filter_map(|(number, page)| Some((page.raw().obj_id()?, number)))
        .collect();
    let mut names = None;
    let mut seen = HashSet::new();
    // The next item at each level.
    let mut open = vec![next(&root, "First")];
    while let Some(level) = open.last_mut() {
        let Some((id, item)) = level.take() else {
            open.pop();
            continue;
        };
        // Damaged files lead in a circle.
        if !seen.insert(id) || items.len() >= MOST_OUTLINE {
            open.pop();
            continue;
        }
        *level = next(&item, "Next");
        let depth = open.len() - 1;
        let title = item.get::<PdfString<'_>>("Title");
        let title = title.map(|title| text_of(title.as_bytes()).trim().to_owned());
        let target = item.get::<Object<'_>>("Dest").or_else(|| {
            let action = item.get::<Dict<'_>>("A")?;
            let kind = action.get::<Name<'_>>("S")?;
            (kind.as_str() == "GoTo").then(|| action.get::<Object<'_>>("D"))?
        });
        let page = target.and_then(|target| {
            let named = match &target {
                Object::Array(_) => None,
                Object::Name(name) => Some(name.as_ref().to_vec()),
                Object::String(name) => Some(name.as_bytes().to_vec()),
                _ => return None,
            };
            let target = match named {
                None => target.into_array()?,
                Some(name) => {
                    let names = names.get_or_insert_with(|| destinations(&catalog));
                    names.get(&name)?.clone()
                }
            };
            match target.raw_iter().next()? {
                MaybeRef::Ref(page) => pages.get(&page.into()).copied(),
                // Allowed only for other documents, but some programs count from 0 here.
                MaybeRef::NotRef(page) => u32::try_from(page.into_i32()?).ok()?.checked_add(1),
            }
        });
        let last = items.last().map_or(1, |item: &OutlineItem| item.page);
        if let Some(title) = title.filter(|title| !title.is_empty()) {
            items.push(OutlineItem {
                title,
                // One that leads nowhere stands for the chapters below it.
                page: page.unwrap_or(last).clamp(1, pdf.pages().len() as u32),
                level: depth as u8,
            });
        }
        if open.len() < DEEPEST_OUTLINE {
            open.push(next(&item, "First"));
        }
    }
    items
}

type Item<'a> = (ObjectIdentifier, Dict<'a>);

fn next<'a>(item: &Dict<'a>, key: &str) -> Option<Item<'a>> {
    let id: ObjRef = item.get_ref(key)?;
    Some((id.into(), item.get::<Dict<'a>>(key)?))
}

/// Places in the document that have a name.
fn destinations<'a>(catalog: &Dict<'a>) -> HashMap<Vec<u8>, Array<'a>> {
    const MOST: usize = 100_000;
    let array = |object: Object<'a>| match object {
        Object::Array(array) => Some(array),
        Object::Dict(dict) => dict.get::<Array<'a>>("D"),
        _ => None,
    };
    let mut found = HashMap::new();
    // Since version 1.2 in a tree, before that in a dictionary.
    if let Some(old) = catalog.get::<Dict<'a>>("Dests") {
        for key in old.keys().take(MOST) {
            let target = old.get::<Object<'a>>(key.as_ref()).and_then(array);
            found.extend(target.map(|target| (key.as_ref().to_vec(), target)));
        }
    }
    let tree = catalog
        .get::<Dict<'a>>("Names")
        .and_then(|names| names.get::<Dict<'a>>("Dests"));
    let mut open: Vec<Dict<'a>> = tree.into_iter().collect();
    let mut nodes = 0;
    while let Some(node) = open.pop() {
        nodes += 1;
        if nodes + open.len() > MOST || found.len() > MOST {
            break;
        }
        if let Some(names) = node.get::<Array<'a>>("Names") {
            let mut names = names.iter::<Object<'a>>();
            while let (Some(name), Some(target)) = (names.next(), names.next()) {
                if let (Some(name), Some(target)) = (name.into_string(), array(target)) {
                    found.insert(name.as_bytes().to_vec(), target);
                }
            }
        }
        if let Some(kids) = node.get::<Array<'a>>("Kids") {
            open.extend(kids.filter_iter::<Dict<'a>>().take(MOST));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::Searchable;

    #[test]
    fn narrow_and_wide_characters_are_the_same() {
        for (text, folded) in [
            ("ﾌﾟﾛｸﾞﾗﾐﾝｸﾞ", "プログラミング"),
            ("ｳﾞｧｲｵﾘﾝ、ﾊﾞｯｸﾞ", "ヴァイオリン、バッグ"),
            ("Ａｂｃ　１２３", "abc 123"),
            ("ﾞa", "a"),
        ] {
            assert_eq!(Searchable::of(text.chars()), folded);
        }
    }
}
