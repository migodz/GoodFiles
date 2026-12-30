//! OpenDocument texts and presentations.

use super::word::length;
use super::{Spans, Tables, Writer, number, picture, web_link};
use crate::text::Stop;
use crate::text::office::Skip;
use crate::text::zipped::{Archive, attribute, characters, events, part, unquote};
use gf_contracts::ErrorCode;
use gf_contracts::media::{Block, Span};
use quick_xml::events::{BytesStart, Event};
use std::collections::{HashMap, HashSet};

/// Styles are based on others; damaged files make that a circle.
const DEEPEST_STYLE: usize = 20;
const DEEPEST_LIST: usize = 9;

/// `slides` says that pages are the drawing pages of a presentation.
pub fn read(archive: &mut Archive, slides: bool, writer: &mut Writer) -> Result<(), Stop> {
    let contents = part(archive, "content.xml")?.ok_or(ErrorCode::Corrupt)?;
    let shared = part(archive, "styles.xml")?.unwrap_or_default();
    let mut styles = Styles::default();
    styles.read(&shared)?;
    styles.read(&contents)?;
    // Says that the program noted where pages began when it saved.
    let paged = !slides && contents.contains("use-soft-page-breaks=\"true\"");
    let mut reader = Reader {
        styles,
        slides,
        paged,
        page: u32::from(paged),
        ..Reader::default()
    };
    let mut skip = Skip::default();
    events(&contents, |event| {
        let unwanted = [
            "tracked-changes",
            "page-number",
            "notes",
            "note",
            "annotation",
            "automatic-styles",
        ];
        if skip.covers(event, &unwanted) {
            return Ok(());
        }
        match event {
            Event::Start(element) => reader.start(element, writer)?,
            Event::End(element) => reader.end(element.name().as_ref(), writer)?,
            event => reader.write(event),
        }
        Ok(())
    })?;
    reader.end_slide(writer)
}

#[derive(Default)]
struct Style {
    name: String,
    parent: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    begins_page: bool,
}

#[derive(Clone, Default)]
struct Level {
    /// Empty for a bullet.
    format: String,
    before: String,
    after: String,
    start: u32,
    /// How many levels the number shows.
    shown: usize,
}

#[derive(Default)]
struct Styles {
    /// By family and name, because paragraphs and text may use the same names.
    styles: HashMap<(String, String), Style>,
    lists: HashMap<String, Vec<Level>>,
}

impl Styles {
    fn read(&mut self, xml: &str) -> Result<(), Stop> {
        let mut style: Option<((String, String), Style)> = None;
        let mut list: Option<String> = None;
        events(xml, |event| {
            let element = match event {
                Event::Start(element) => element,
                Event::End(element) => {
                    match element.name().as_ref() {
                        "style:style" => self.styles.extend(style.take()),
                        "text:list-style" => list = None,
                        _ => {}
                    }
                    return Ok(());
                }
                _ => return Ok(()),
            };
            let value = |name| attribute(element, name).filter(|value| !value.is_empty());
            let name = element.name();
            match (name.as_ref(), &mut style) {
                ("style:style", _) => {
                    let id = value("name").unwrap_or_default();
                    let shown = value("display-name").unwrap_or_else(|| id.clone());
                    let family = value("family").unwrap_or_default();
                    let new = Style {
                        name: shown,
                        parent: value("parent-style-name"),
                        begins_page: value("master-page-name").is_some(),
                        ..Style::default()
                    };
                    style = Some(((family, id), new));
                }
                ("style:paragraph-properties" | "style:table-properties", Some((_, style)))
                    if value("break-before").as_deref() == Some("page") =>
                {
                    style.begins_page = true;
                }
                ("style:text-properties", Some((_, style))) => {
                    let on = |name| value(name).map(|value| value != "none");
                    style.bold = value("font-weight").map(|weight| {
                        weight == "bold" || weight.parse().is_ok_and(|weight: u32| weight >= 600)
                    });
                    style.italic = value("font-style").map(|style| style != "normal");
                    style.underline = on("text-underline-style");
                    style.strike = on("text-line-through-style");
                }
                ("text:list-style", _) => list = value("name"),
                ("text:list-level-style-number" | "text:list-level-style-bullet", _) => {
                    let level = value("level").and_then(|level| level.parse::<usize>().ok());
                    let level = level.filter(|level| (1..=DEEPEST_LIST).contains(level));
                    if let (Some(list), Some(level)) = (&list, level) {
                        let levels = self.lists.entry(list.clone()).or_default();
                        levels.resize(levels.len().max(level), Level::default());
                        let parse = |name| value(name).and_then(|text| text.parse().ok());
                        levels[level - 1] = Level {
                            format: value("num-format").unwrap_or_default(),
                            before: value("num-prefix").unwrap_or_default(),
                            after: value("num-suffix").unwrap_or_default(),
                            start: parse("start-value").unwrap_or(1),
                            shown: parse("display-levels").unwrap_or(1) as usize,
                        };
                    }
                }
                _ => {}
            }
            Ok(())
        })
    }

    /// A style and those that it is based on, the nearest first.
    fn chain<'a>(&'a self, family: &'a str, id: &str) -> impl Iterator<Item = &'a Style> + 'a {
        let find = move |id: &str| self.styles.get(&(family.to_owned(), id.to_owned()));
        std::iter::successors(find(id), move |style| find(style.parent.as_ref()?))
            .take(DEEPEST_STYLE)
    }

    fn apply(&self, family: &str, id: &str, to: &mut Span) {
        let mut styles: Vec<_> = self.chain(family, id).collect();
        styles.reverse();
        for style in styles {
            to.bold = style.bold.unwrap_or(to.bold);
            to.italic = style.italic.unwrap_or(to.italic);
            to.underline = style.underline.unwrap_or(to.underline);
            to.strike = style.strike.unwrap_or(to.strike);
        }
    }
}

/// Role of a frame on a slide.
#[derive(Clone, Copy, Default, PartialEq)]
enum Role {
    #[default]
    None,
    Title,
    Unwanted,
}

#[derive(Default)]
struct Paragraph {
    spans: Spans,
    before: Vec<Block>,
    after: Vec<Block>,
    heading: Option<u8>,
    page: Option<u32>,
    /// Styles of the text spans that are open, with the look of the paragraph at the bottom.
    looks: Vec<Span>,
}

struct List {
    style: String,
    /// An item has begun whose first paragraph has not come yet.
    item: bool,
}

#[derive(Default)]
struct Reader {
    styles: Styles,
    slides: bool,
    paged: bool,
    page: u32,
    shown: u32,
    /// Whether the page has a paragraph. A table and its first paragraph can both ask for one.
    begun: bool,
    slide: u32,
    /// The title of a slide is read first, wherever it lies in the file.
    titles: Vec<Block>,
    blocks: Vec<Block>,
    paragraphs: Vec<Paragraph>,
    tables: Tables,
    lists: Vec<List>,
    /// How far each list style was counted at each level.
    counts: HashMap<String, [Option<u32>; DEEPEST_LIST]>,
    /// Lists that have been counted, for those that continue one.
    named: HashSet<String>,
    role: Role,
    link: Option<String>,
    size: (f64, f64),
    /// Part of the picture whose frame is open.
    image: Option<String>,
    /// The frame shows a table, and its picture is one of the same table.
    has_table: bool,
    description: String,
    /// The text that is read is a description, not text of the paragraph around it.
    describes: bool,
}

impl Reader {
    fn start(&mut self, element: &BytesStart, writer: &mut Writer) -> Result<(), Stop> {
        let value = |name| attribute(element, name).filter(|value| !value.is_empty());
        let name = element.name();
        match name.as_ref() {
            "text:p" | "text:h" | "table:table" => {
                let family = match name.as_ref() {
                    "table:table" => "table",
                    _ => "paragraph",
                };
                let style = value("style-name").unwrap_or_default();
                // Only the style itself; those below it concern other paragraphs.
                let own = self.styles.chain(family, &style).next();
                if self.paged && self.begun && own.is_some_and(|style| style.begins_page) {
                    self.page += 1;
                    self.begun = false;
                }
                if family == "table" {
                    self.tables.begin(false);
                    return Ok(());
                }
                self.begun = true;
                let level = value("outline-level").and_then(|level| level.parse::<u8>().ok());
                let heading = name.as_ref() == "text:h";
                let titled = self
                    .styles
                    .chain(family, &style)
                    .any(|style| style.name == "Title");
                let heading = match heading {
                    true => Some(level.unwrap_or(1).clamp(1, 6)),
                    false => titled.then_some(1),
                };
                let mut look = Span::default();
                // The interface gives headings a look of their own.
                if heading.is_none() && !self.slides {
                    self.styles.apply(family, &style, &mut look);
                }
                self.paragraphs.push(Paragraph {
                    heading,
                    looks: vec![look],
                    ..Paragraph::default()
                });
            }
            "text:span" => {
                if let Some(paragraph) = self.paragraphs.last_mut() {
                    let mut look = paragraph.looks.last().cloned().unwrap_or_default();
                    if let Some(style) = value("style-name") {
                        self.styles.apply("text", &style, &mut look);
                    }
                    paragraph.looks.push(look);
                }
            }
            "text:a" => self.link = value("href").and_then(|address| web_link(&address)),
            "text:s" => {
                let count = value("c").and_then(|count| count.parse().ok()).unwrap_or(1);
                self.push(&" ".repeat(count.min(100_usize)));
            }
            "text:tab" => self.push(" "),
            "text:line-break" => self.push("\n"),
            "text:soft-page-break" if self.paged => {
                self.page += 1;
                self.begun = !self.paragraphs.is_empty();
            }
            "text:list" => {
                let outer = self.lists.last().map(|list| list.style.clone());
                let style = value("style-name").or(outer).unwrap_or_default();
                let continues = value("continue-numbering").as_deref() == Some("true")
                    || value("continue-list").is_some_and(|list| self.named.contains(&list));
                if self.lists.is_empty() && !continues {
                    self.counts.remove(&style);
                }
                self.named.extend(value("id"));
                self.lists.push(List { style, item: false });
            }
            "text:list-item" => {
                if let Some(list) = self.lists.last_mut() {
                    list.item = true;
                }
            }
            "table:table-header-rows" => {
                if let Some(table) = self.tables.current() {
                    table.header = true;
                }
            }
            "table:table-row" => {
                if let Some(table) = self.tables.current() {
                    table.row();
                }
            }
            "table:table-cell" => {
                let repeated = value("number-columns-repeated").and_then(|n| n.parse().ok());
                if let Some(table) = self.tables.current() {
                    table.wider = repeated.unwrap_or(1_usize).saturating_sub(1);
                }
            }
            "draw:page" => {
                self.end_slide(writer)?;
                self.slide += 1;
                writer.add(Block::Page { number: self.slide })?;
            }
            "draw:frame" => {
                self.role = match value("class").as_deref() {
                    Some("title") => Role::Title,
                    Some("header" | "footer" | "date-time" | "page-number") => Role::Unwanted,
                    _ => Role::None,
                };
                let size = |name| value(name).map_or(0.0, |text| length(&text));
                self.size = (size("width"), size("height"));
                self.image = None;
                self.has_table = false;
                self.description.clear();
            }
            "draw:image" if self.image.is_none() && !self.has_table => {
                let address = value("href").filter(|address| !address.contains(':'));
                self.image = address.map(|address| unquote(address.trim_start_matches("./")));
            }
            "svg:title" | "svg:desc" => {
                self.describes = true;
                self.description.clear();
            }
            _ => {}
        }
        Ok(())
    }

    fn end(&mut self, name: &str, writer: &mut Writer) -> Result<(), Stop> {
        match name {
            "text:p" | "text:h" => {
                if let Some(paragraph) = self.paragraphs.pop() {
                    self.finish(paragraph, writer)?;
                }
            }
            "text:span" => {
                if let Some(paragraph) = self.paragraphs.last_mut() {
                    paragraph.looks.pop();
                }
            }
            "text:a" => self.link = None,
            "text:list" => {
                self.lists.pop();
            }
            "table:table-cell" | "table:covered-table-cell" => {
                if let Some(table) = self.tables.current() {
                    table.end_cell();
                }
            }
            "table:table" => {
                self.has_table = true;
                if self.slides {
                    let mut table = Writer::new(writer.alive);
                    let added = self.tables.end(&mut table);
                    self.blocks.append(&mut table.contents.blocks);
                    writer.contents.truncated |= added.is_err();
                } else {
                    self.tables.end(writer)?;
                }
            }
            "draw:frame" => {
                if let Some(part) = self.image.take() {
                    let (width, height) = self.size;
                    let block = picture(Some(part), width, height, &self.description);
                    match self.paragraphs.last_mut() {
                        Some(paragraph) => {
                            paragraph.page.get_or_insert(self.page);
                            match paragraph.spans.is_blank() {
                                true => paragraph.before.push(block),
                                false => paragraph.after.push(block),
                            }
                        }
                        None if self.slides => self.blocks.push(block),
                        None => writer.add(block)?,
                    }
                }
                self.role = Role::None;
            }
            "svg:title" | "svg:desc" => self.describes = false,
            _ => {}
        }
        Ok(())
    }

    fn write(&mut self, event: &Event) {
        if self.describes {
            characters(event, &mut self.description);
            return;
        }
        let mut text = String::new();
        characters(event, &mut text);
        // Line ends in the file are spaces.
        let text = text.replace(['\r', '\n'], " ");
        self.push(&text);
    }

    fn push(&mut self, text: &str) {
        if let Some(paragraph) = self.paragraphs.last_mut() {
            let look = paragraph.looks.last().cloned().unwrap_or_default();
            let style = Span {
                link: self.link.clone(),
                ..look
            };
            if !text.is_empty() {
                paragraph.page.get_or_insert(self.page);
                paragraph.spans.push(text, &style);
            }
        }
    }

    /// Counts a list item and returns its number, `None` for a bullet.
    fn count(&mut self) -> Option<String> {
        let depth = self.lists.len().min(DEEPEST_LIST) - 1;
        let style = &self.lists.last()?.style;
        let levels = self.styles.lists.get(style)?;
        let level = levels.get(depth)?;
        let counts = self.counts.entry(style.clone()).or_default();
        let count = counts[depth].map_or(level.start, |count| count.saturating_add(1));
        counts[depth] = Some(count);
        counts[depth + 1..].fill(None);
        if level.format.is_empty() {
            return None;
        }
        let first = (depth + 1).saturating_sub(level.shown.max(1));
        let numbers: Vec<String> = (first..=depth)
            .filter_map(|at| {
                let level = levels.get(at)?;
                Some(number(
                    counts[at].unwrap_or(level.start),
                    notation(&level.format),
                ))
            })
            .collect();
        Some(format!(
            "{}{}{}",
            level.before,
            numbers.join("."),
            level.after
        ))
    }

    fn finish(&mut self, paragraph: Paragraph, writer: &mut Writer) -> Result<(), Stop> {
        let begins = self
            .lists
            .last_mut()
            .is_some_and(|list| std::mem::take(&mut list.item));
        let item = begins.then(|| self.count());
        let text = paragraph.spans.finish();
        if let Some(table) = self.tables.current() {
            let mut cell = Spans::default();
            if let Some(number) = item {
                let mark = number.unwrap_or_else(|| "•".to_owned());
                cell.push(&format!("{mark} "), &Span::default());
            }
            cell.append(text);
            table.write(cell.finish());
            return Ok(());
        }
        let level = (self.lists.len().clamp(1, DEEPEST_LIST) - 1) as u8;
        let block = match (paragraph.heading, item) {
            _ if text.is_empty() || self.role == Role::Unwanted => None,
            _ if self.role == Role::Title => {
                self.titles.push(Block::Heading { level: 1, text });
                None
            }
            (Some(level), item) => {
                let mut heading = Spans::default();
                if let Some(number) = item.flatten() {
                    heading.push(&format!("{} ", number.trim()), &Span::default());
                }
                heading.append(text);
                Some(Block::Heading {
                    level,
                    text: heading.finish(),
                })
            }
            (None, Some(number)) => Some(Block::ListItem {
                level,
                number: number.map(|number| number.trim().to_owned()),
                done: None,
                text,
            }),
            (None, None) => Some(Block::Paragraph { text }),
        };
        let blocks = paragraph
            .before
            .into_iter()
            .chain(block)
            .chain(paragraph.after);
        if self.slides {
            self.blocks.extend(blocks);
            return Ok(());
        }
        let page = paragraph.page.unwrap_or(0);
        if page > self.shown {
            self.shown = page;
            writer.add(Block::Page { number: page })?;
        }
        for block in blocks {
            writer.add(block)?;
        }
        Ok(())
    }

    fn end_slide(&mut self, writer: &mut Writer) -> Result<(), Stop> {
        (writer.alive)();
        let blocks = self.titles.drain(..).chain(self.blocks.drain(..));
        for block in blocks {
            writer.add(block)?;
        }
        Ok(())
    }
}

/// The name that Word has for a notation, given by its first number.
fn notation(format: &str) -> &'static str {
    match format {
        "a" => "lowerLetter",
        "A" => "upperLetter",
        "i" => "lowerRoman",
        "I" => "upperRoman",
        "①" | "①, ②, ③, ..." => "decimalEnclosedCircle",
        format if format.starts_with(['一', '壹']) => "chineseCounting",
        _ => "decimal",
    }
}
