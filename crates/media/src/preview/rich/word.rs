//! Word documents.

use super::{Spans, Tables, Writer, links, number, picture, web_link};
use crate::text::Stop;
use crate::text::office::Skip;
use crate::text::zipped::{Archive, Link, attribute, characters, events, part};
use gf_contracts::ErrorCode;
use gf_contracts::media::{Block, Span};
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;

/// Of drawings, in one pixel at 96 dots per inch.
pub const EMU: f64 = 9525.0;
const LEVELS: usize = 9;
/// Styles are based on others; damaged files make that a circle.
const DEEPEST_STYLE: usize = 20;

pub fn read(archive: &mut Archive, main: &str, writer: &mut Writer) -> Result<(), Stop> {
    let body = part(archive, main)?.ok_or(ErrorCode::Corrupt)?;
    let links = links(archive, main)?;
    let beside = |archive: &mut Archive, kind: &str| {
        let link = links.values().find(|link| link.kind.ends_with(kind));
        let contents = link.map(|link| part(archive, &link.target));
        Ok::<_, Stop>(contents.transpose()?.flatten().unwrap_or_default())
    };
    let styles = styles(&beside(archive, "/styles")?)?;
    let lists = Lists::read(&beside(archive, "/numbering")?)?;
    // Word notes where pages began when it last saved. Without that, nobody knows.
    let paged = body.contains("lastRenderedPageBreak");
    let mut reader = Reader {
        writer,
        styles,
        lists,
        links,
        paragraphs: vec![],
        tables: Tables::default(),
        run: Span::default(),
        link: None,
        fields: vec![],
        place: Place::Outside,
        text: false,
        instruction: false,
        hidden: false,
        page: u32::from(paged),
        shown: 0,
        drawing: Drawing::default(),
    };
    let mut skip = Skip::default();
    events(&body, |event| {
        // Text that was moved away, copies of drawings for old versions, former formatting.
        let unwanted = ["moveFrom", "Fallback", "pPrChange", "rPrChange", "del"];
        if skip.covers(event, &unwanted) {
            return Ok(());
        }
        match event {
            Event::Start(element) => reader.start(element),
            Event::End(element) => return reader.end(element.local_name().as_ref()),
            event => reader.write(event),
        }
        Ok(())
    })
}

/// Formatting that a style or a run sets, or leaves to what lies below.
#[derive(Clone, Copy, Default)]
struct Look {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
}

impl Look {
    fn set(&mut self, element: &BytesStart) {
        let value = || attribute(element, "val");
        let on = || !matches!(value().as_deref(), Some("0" | "false" | "off" | "none"));
        match element.local_name().as_ref() {
            "b" => self.bold = Some(on()),
            "i" => self.italic = Some(on()),
            "u" => self.underline = Some(on()),
            "strike" | "dstrike" => self.strike = Some(on()),
            _ => {}
        }
    }

    fn apply(&self, to: &mut Span) {
        to.bold = self.bold.unwrap_or(to.bold);
        to.italic = self.italic.unwrap_or(to.italic);
        to.underline = self.underline.unwrap_or(to.underline);
        to.strike = self.strike.unwrap_or(to.strike);
    }
}

#[derive(Default)]
struct Style {
    name: String,
    parent: Option<String>,
    look: Look,
    /// Of the outline, from 0; 9 is ordinary text.
    outline: Option<u8>,
    list: Option<String>,
    list_level: Option<usize>,
}

type Styles = HashMap<String, Style>;

fn styles(xml: &str) -> Result<Styles, Stop> {
    let mut styles = Styles::new();
    let mut current: Option<(String, Style)> = None;
    events(xml, |event| {
        match event {
            Event::Start(element) => {
                let value = || attribute(element, "val");
                match (element.local_name().as_ref(), &mut current) {
                    ("style", _) => {
                        current = attribute(element, "styleId").map(|id| (id, Style::default()));
                    }
                    ("name", Some((_, style))) => {
                        style.name = value().unwrap_or_default().to_ascii_lowercase();
                    }
                    ("basedOn", Some((_, style))) => style.parent = value(),
                    ("outlineLvl", Some((_, style))) => {
                        style.outline = value().and_then(|level| level.parse().ok());
                    }
                    ("numId", Some((_, style))) => style.list = value(),
                    ("ilvl", Some((_, style))) => {
                        style.list_level = value().and_then(|level| level.parse().ok());
                    }
                    (_, Some((_, style))) => style.look.set(element),
                    _ => {}
                }
            }
            Event::End(element) if element.local_name().as_ref() == "style" => {
                styles.extend(current.take());
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(styles)
}

/// A style and those that it is based on, the nearest first.
fn chain<'a>(styles: &'a Styles, id: &str) -> impl Iterator<Item = &'a Style> {
    std::iter::successors(styles.get(id), |style| styles.get(style.parent.as_ref()?))
        .take(DEEPEST_STYLE)
}

#[derive(Clone, Default)]
struct Level {
    format: String,
    /// Such as `%1.%2.`, where the numbers stand for levels from 1.
    text: String,
    start: Option<u32>,
}

/// Numbering definitions and how far each list has been counted.
#[derive(Default)]
struct Lists {
    levels: HashMap<String, Vec<Level>>,
    /// Definition and new starts of each list.
    lists: HashMap<String, (String, HashMap<usize, u32>)>,
    /// The next number of each level, by definition, because lists that share one are counted
    /// on.
    counts: HashMap<String, [Option<u32>; LEVELS]>,
    begun: std::collections::HashSet<String>,
}

impl Lists {
    fn read(xml: &str) -> Result<Self, Stop> {
        let mut lists = Self::default();
        let mut definition = None;
        let mut list: Option<String> = None;
        let mut level = 0;
        events(xml, |event| {
            let Event::Start(element) = event else {
                return Ok(());
            };
            let value = || attribute(element, "val");
            let name = element.local_name();
            match name.as_ref() {
                "abstractNum" => {
                    definition = attribute(element, "abstractNumId");
                    list = None;
                }
                "num" => {
                    list = attribute(element, "numId");
                    definition = None;
                }
                "abstractNumId" => {
                    if let (Some(list), Some(definition)) = (&list, value()) {
                        lists
                            .lists
                            .insert(list.clone(), (definition, HashMap::new()));
                    }
                }
                "lvl" | "lvlOverride" => {
                    let index = attribute(element, "ilvl").and_then(|level| level.parse().ok());
                    level = index.unwrap_or(LEVELS).min(LEVELS);
                }
                "startOverride" => {
                    let start = value().and_then(|start| start.parse().ok());
                    let list = list.as_ref().and_then(|list| lists.lists.get_mut(list));
                    if let (Some((_, starts)), Some(start)) = (list, start) {
                        starts.insert(level, start);
                    }
                }
                "start" | "numFmt" | "lvlText" if level < LEVELS => {
                    let Some(definition) = &definition else {
                        return Ok(());
                    };
                    let levels = lists.levels.entry(definition.clone()).or_default();
                    levels.resize(levels.len().max(level + 1), Level::default());
                    match name.as_ref() {
                        "start" => {
                            levels[level].start = value().and_then(|start| start.parse().ok());
                        }
                        "numFmt" => levels[level].format = value().unwrap_or_default(),
                        _ => levels[level].text = value().unwrap_or_default(),
                    }
                }
                _ => {}
            }
            Ok(())
        })?;
        Ok(lists)
    }

    /// Counts the next item. `None` when the list does not exist, otherwise its number or
    /// `None` for a bullet.
    fn next(&mut self, list: &str, level: usize) -> Option<Option<String>> {
        let (definition, starts) = self.lists.get(list)?;
        let levels = self.levels.get(definition)?;
        let now = levels.get(level)?;
        let counts = self.counts.entry(definition.clone()).or_default();
        if self.begun.insert(list.to_owned()) {
            for (&level, &start) in starts {
                if let Some(next) = counts.get_mut(level) {
                    *next = Some(start);
                }
            }
        }
        let first = |level: &Level| level.start.unwrap_or(1);
        let count = counts[level].unwrap_or(first(now));
        counts[level] = Some(count.saturating_add(1));
        counts[level + 1..].fill(None);
        if now.format == "bullet" {
            return Some(None);
        }
        let mut text = String::new();
        let mut rest = now.text.as_str();
        while let Some((before, after)) = rest.split_once('%') {
            text.push_str(before);
            let digit = after.chars().next().and_then(|digit| digit.to_digit(10));
            let Some(shown) = digit.filter(|digit| (1..=LEVELS as u32).contains(digit)) else {
                text.push('%');
                rest = after;
                continue;
            };
            let index = shown as usize - 1;
            if let Some(shown) = levels.get(index) {
                let count = counts[index].map_or(first(shown), |next| next.saturating_sub(1));
                text.push_str(&number(count, &shown.format));
            }
            rest = &after[1..];
        }
        text.push_str(rest);
        // A level without a sign of its own, or one that only a missing font can show.
        Some(Some(text).filter(|text| !text.trim().is_empty() && now.format != "none"))
    }
}

#[derive(Default)]
struct Paragraph {
    spans: Spans,
    before: Vec<Block>,
    after: Vec<Block>,
    /// Where it begins; it may end on a later page.
    page: Option<u32>,
    style: Option<String>,
    outline: Option<u8>,
    list: Option<String>,
    list_level: Option<usize>,
}

/// What an element with formatting belongs to.
#[derive(PartialEq, Clone, Copy)]
enum Place {
    Outside,
    /// `w:pPr`, whose `w:rPr` is that of the paragraph mark.
    Paragraph,
    Run,
}

/// A field, such as `HYPERLINK "…"`, with the result that Word last showed.
struct Field {
    instruction: String,
    /// Whether the result has begun.
    result: bool,
    link: Option<String>,
}

#[derive(Default)]
struct Drawing {
    width: f64,
    height: f64,
    description: String,
}

struct Reader<'a, 'b> {
    writer: &'a mut Writer<'b>,
    styles: Styles,
    lists: Lists,
    links: HashMap<String, Link>,
    paragraphs: Vec<Paragraph>,
    tables: Tables,
    /// Style of the run that is being read.
    run: Span,
    link: Option<String>,
    fields: Vec<Field>,
    place: Place,
    text: bool,
    instruction: bool,
    hidden: bool,
    page: u32,
    shown: u32,
    drawing: Drawing,
}

impl Reader<'_, '_> {
    fn start(&mut self, element: &BytesStart) {
        let value = || attribute(element, "val");
        let name = element.local_name();
        let name = name.as_ref();
        match (name, self.place) {
            ("p", _) => self.paragraphs.push(Paragraph::default()),
            ("pPr", _) => self.place = Place::Paragraph,
            ("r", _) => self.begin_run(),
            ("rPr", Place::Outside) => self.place = Place::Run,
            ("t", _) => self.text = true,
            ("instrText", _) => self.instruction = true,
            ("tab" | "ptab", Place::Outside) => self.push(" "),
            ("br" | "cr", _) if attribute(element, "type").is_none() => self.push("\n"),
            ("noBreakHyphen", _) => self.push("-"),
            ("lastRenderedPageBreak", _) => self.page += 1,
            ("hyperlink", _) => {
                let link = attribute(element, "id").and_then(|id| self.links.get(&id));
                let link = link.and_then(|link| link.external.as_deref());
                self.link = link.and_then(web_link);
            }
            ("fldSimple", _) => {
                self.link = attribute(element, "instr").and_then(|text| field_link(&text));
            }
            ("fldChar", _) => self.field(attribute(element, "fldCharType").as_deref()),
            ("tbl", _) => self.tables.begin(false),
            ("tr", _) => {
                if let Some(table) = self.tables.current() {
                    table.row();
                }
            }
            ("tblHeader" | "tblStyle" | "tblLook" | "gridSpan", _) => self.table(name, element),
            ("drawing" | "pict" | "object", _) => self.drawing = Drawing::default(),
            ("docPr", _) => {
                let text = attribute(element, "descr").filter(|text| !text.is_empty());
                let text = text.or_else(|| attribute(element, "title"));
                self.drawing.description = text.unwrap_or_default();
            }
            ("extent", _) => {
                let size = |name| attribute(element, name)?.parse::<f64>().ok();
                self.drawing.width = size("cx").unwrap_or(0.0) / EMU;
                self.drawing.height = size("cy").unwrap_or(0.0) / EMU;
            }
            ("shape" | "rect", _) => {
                if let Some(style) = attribute(element, "style") {
                    (self.drawing.width, self.drawing.height) = old_size(&style);
                }
            }
            ("blip", _) => self.picture(attribute(element, "embed")),
            ("imagedata", _) => self.picture(attribute(element, "id")),
            (_, Place::Paragraph) => {
                if let Some(paragraph) = self.paragraphs.last_mut() {
                    match name {
                        "pStyle" => paragraph.style = value(),
                        "outlineLvl" => {
                            paragraph.outline = value().and_then(|level| level.parse().ok());
                        }
                        "numId" => paragraph.list = value(),
                        "ilvl" => {
                            paragraph.list_level = value().and_then(|level| level.parse().ok());
                        }
                        _ => {}
                    }
                }
            }
            ("rStyle", Place::Run) => {
                if let Some(id) = value() {
                    let mut looks: Vec<_> = chain(&self.styles, &id).map(|s| s.look).collect();
                    looks.reverse();
                    for look in looks {
                        look.apply(&mut self.run);
                    }
                }
            }
            ("vanish", Place::Run) => {
                self.hidden = !matches!(value().as_deref(), Some("0" | "false"));
            }
            (_, Place::Run) => {
                let mut look = Look::default();
                look.set(element);
                look.apply(&mut self.run);
            }
            _ => {}
        }
    }

    /// A run begins with the look of the paragraph's style.
    fn begin_run(&mut self) {
        self.run = Span::default();
        self.hidden = false;
        self.place = Place::Outside;
        let paragraph = self.paragraphs.last();
        let Some(style) = paragraph.and_then(|paragraph| paragraph.style.as_ref()) else {
            return;
        };
        let mut looks: Vec<_> = chain(&self.styles, style).collect();
        // The interface gives headings a look of their own.
        if looks.iter().any(|style| heading(style).is_some()) {
            return;
        }
        looks.reverse();
        for style in looks {
            style.look.apply(&mut self.run);
        }
    }

    fn end(&mut self, name: &str) -> Result<(), Stop> {
        match name {
            "p" => {
                self.place = Place::Outside;
                if let Some(paragraph) = self.paragraphs.pop() {
                    self.finish(paragraph)?;
                }
            }
            "pPr" => self.place = Place::Outside,
            "rPr" if self.place == Place::Run => self.place = Place::Outside,
            "t" => self.text = false,
            "instrText" => self.instruction = false,
            "hyperlink" | "fldSimple" => self.link = None,
            "tc" => {
                if let Some(table) = self.tables.current() {
                    table.end_cell();
                }
            }
            "tbl" => self.tables.end(self.writer)?,
            _ => {}
        }
        Ok(())
    }

    fn write(&mut self, event: &Event) {
        if self.instruction {
            if let Some(field) = self.fields.last_mut() {
                characters(event, &mut field.instruction);
            }
        } else if self.text {
            let mut text = String::new();
            characters(event, &mut text);
            self.push(&text);
        }
    }

    fn push(&mut self, text: &str) {
        if self.hidden {
            return;
        }
        let field = self
            .fields
            .iter()
            .rev()
            .find_map(|field| field.link.as_ref());
        let style = Span {
            link: self.link.as_ref().or(field).cloned(),
            ..self.run.clone()
        };
        if let Some(paragraph) = self.paragraphs.last_mut() {
            paragraph.spans.push(text, &style);
            paragraph.page.get_or_insert(self.page);
        }
    }

    fn field(&mut self, kind: Option<&str>) {
        match kind {
            Some("begin") => self.fields.push(Field {
                instruction: String::new(),
                result: false,
                link: None,
            }),
            Some("separate") => {
                if let Some(field) = self.fields.last_mut().filter(|field| !field.result) {
                    field.result = true;
                    field.link = field_link(&field.instruction);
                }
            }
            Some("end") => {
                self.fields.pop();
            }
            _ => {}
        }
    }

    fn table(&mut self, name: &str, element: &BytesStart) {
        let Some(table) = self.tables.current() else {
            return;
        };
        let value = attribute(element, "val");
        match name {
            "tblHeader" => {
                table.header |= !matches!(value.as_deref(), Some("0" | "false"));
            }
            // Only styles with more than lines give the first row another look.
            "tblStyle" => {
                let style = value.and_then(|id| self.styles.get(&id));
                table.styled = style.is_some_and(|style| {
                    !matches!(
                        style.name.as_str(),
                        "normal table" | "table grid" | "table normal"
                    )
                });
            }
            "tblLook" => {
                let first = attribute(element, "firstRow");
                table.header |= table.styled && first.as_deref() == Some("1");
            }
            _ => {
                let width = value.and_then(|width| width.parse::<usize>().ok());
                table.wider = width.unwrap_or(1).saturating_sub(1);
            }
        }
    }

    fn picture(&mut self, link: Option<String>) {
        let link = link.and_then(|id| self.links.get(&id));
        let part = link.filter(|link| link.external.is_none());
        let Some(part) = part else {
            return;
        };
        let drawing = &self.drawing;
        let block = picture(
            Some(part.target.clone()),
            drawing.width,
            drawing.height,
            &drawing.description,
        );
        if let Some(paragraph) = self.paragraphs.last_mut() {
            paragraph.page.get_or_insert(self.page);
            match paragraph.spans.is_blank() {
                true => paragraph.before.push(block),
                false => paragraph.after.push(block),
            }
        }
    }

    fn finish(&mut self, paragraph: Paragraph) -> Result<(), Stop> {
        let id = paragraph.style.as_deref().unwrap_or("");
        let find = |of: fn(&Style) -> Option<String>| chain(&self.styles, id).find_map(of);
        let list = paragraph
            .list
            .clone()
            .or_else(|| find(|style| style.list.clone()));
        let level = paragraph.list_level;
        let level = level.or_else(|| chain(&self.styles, id).find_map(|style| style.list_level));
        let level = level.unwrap_or(0).min(LEVELS - 1);
        // Also counts items without text, as Word does. List 0 means none.
        let item = list
            .filter(|list| list != "0")
            .and_then(|list| self.lists.next(&list, level));
        let heading = match paragraph.outline {
            Some(outline) => (outline < 9).then_some(outline + 1),
            None => chain(&self.styles, id).find_map(heading).flatten(),
        };
        let quote = chain(&self.styles, id).any(|style| style.name.ends_with("quote"));

        if let Some(table) = self.tables.current() {
            let mut text = Spans::default();
            if let Some(number) = item {
                let mark = number.unwrap_or_else(|| "•".to_owned());
                text.push(&format!("{mark} "), &Span::default());
            }
            text.append(paragraph.spans.finish());
            table.write(text.finish());
            return Ok(());
        }
        let page = paragraph.page.unwrap_or(0);
        if page > self.shown {
            self.shown = page;
            self.writer.add(Block::Page { number: page })?;
        }
        for block in paragraph.before {
            self.writer.add(block)?;
        }
        let text = paragraph.spans.finish();
        if !text.is_empty() {
            self.writer.add(match (heading, item) {
                (Some(level), item) => {
                    let mut heading = Spans::default();
                    if let Some(number) = item.flatten() {
                        heading.push(&format!("{number} "), &Span::default());
                    }
                    heading.append(text);
                    Block::Heading {
                        level: level.min(6),
                        text: heading.finish(),
                    }
                }
                (None, Some(number)) => Block::ListItem {
                    level: level as u8,
                    number,
                    done: None,
                    text,
                },
                (None, None) if quote => Block::Quote { text },
                (None, None) => Block::Paragraph { text },
            })?;
        }
        for block in paragraph.after {
            self.writer.add(block)?;
        }
        Ok(())
    }
}

/// `Some(None)` when the style says that it is not a heading.
fn heading(style: &Style) -> Option<Option<u8>> {
    if let Some(outline) = style.outline {
        return Some((outline < 9).then_some(outline + 1));
    }
    // The names stay English in every language of Word.
    match style.name.strip_prefix("heading ") {
        Some(level) => level.parse().ok().map(Some),
        None => (style.name == "title").then_some(Some(1)),
    }
}

/// The address in `HYPERLINK "https://…"`.
fn field_link(instruction: &str) -> Option<String> {
    let rest = instruction.trim_start().strip_prefix("HYPERLINK")?;
    let address = match rest.split_once('"') {
        Some((_, quoted)) => quoted.split('"').next(),
        None => rest.split_whitespace().next(),
    };
    web_link(address?)
}

/// `width:120pt;height:3in` in pixels.
fn old_size(style: &str) -> (f64, f64) {
    let find = |wanted: &str| {
        let value = style.split(';').find_map(|part| {
            let (name, value) = part.split_once(':')?;
            (name.trim() == wanted).then_some(value)
        });
        value.map_or(0.0, length)
    };
    (find("width"), find("height"))
}

/// A length with its unit, such as `2.5cm`, in pixels.
pub fn length(text: &str) -> f64 {
    let text = text.trim();
    let end = text.find(|c: char| c.is_ascii_alphabetic() || c == '%');
    let (number, unit) = text.split_at(end.unwrap_or(text.len()));
    let pixels = match unit {
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "px" | "" => 1.0,
        _ => 0.0,
    };
    number
        .trim()
        .parse::<f64>()
        .map_or(0.0, |number| number * pixels)
}
