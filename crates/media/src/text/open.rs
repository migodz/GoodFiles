//! OpenDocument: texts, presentations and spreadsheets, in an archive or in one XML file.

use super::office::Skip;
use super::sheets::Row;
use super::zipped::{Archive, attribute, characters, part, part_for, resolve, visit};
use super::{Stop, Text};
use gf_contracts::ErrorCode;
use quick_xml::events::{BytesStart, Event};
use std::collections::{HashMap, HashSet};

/// Columns and rows of a sheet in every program.
const MOST_COLUMNS: usize = 16 << 10;
const MOST_ROWS: usize = 1 << 20;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Slides,
    Sheets,
}

/// Who wrote a note and when, notes marks, deleted text, numbers of pages and slides, how
/// characters are read, and pictures.
const UNWANTED: &[&str] = &[
    "tracked-changes",
    "page-number",
    "dc:creator",
    "dc:date",
    "creator-initials",
    "date-string",
    "note-citation",
    "ruby-text",
    "binary-data",
];

fn is_unwanted(skip: &mut Skip, event: &Event) -> bool {
    if skip.covers(event, UNWANTED) {
        return true;
    }
    // The numbers of a chart that stands within the document.
    let numbers = matches!(event, Event::Start(element) if element.name().as_ref() == "table:table"
        && attribute(element, "name").as_deref() == Some("local-table"));
    if numbers {
        skip.begin();
    }
    numbers
}

pub fn read(archive: &mut Archive, kind: Kind, text: &mut Text) -> Result<(), Stop> {
    let contents = part_for(text, archive, "content.xml")?.ok_or(ErrorCode::Corrupt)?;
    let objects = objects(archive, kind != Kind::Sheets, text)?;
    if kind == Kind::Sheets {
        return sheets(&contents, &objects, text);
    }
    let styles = part_for(text, archive, "styles.xml")?.unwrap_or_default();
    let pages = part(archive, "meta.xml")?.and_then(|meta| page_count(&meta));
    flow(&contents, &styles, pages, kind, &objects, text)?;
    if kind == Kind::Text {
        text.page(0)?;
        margins(&styles, text)?;
    }
    Ok(())
}

/// A document in one XML file, such as `.fodt`.
pub fn read_flat(xml: &str, text: &mut Text) -> Result<(), Stop> {
    let head = &xml[..xml.floor_char_boundary(4096)];
    let objects = Objects::new();
    if head.contains("opendocument.spreadsheet") {
        return sheets(xml, &objects, text);
    }
    let kind = match head.contains("opendocument.presentation") {
        true => Kind::Slides,
        false => Kind::Text,
    };
    flow(xml, "", page_count(xml), kind, &objects, text)?;
    if kind == Kind::Text {
        text.page(0)?;
        margins(xml, text)?;
    }
    Ok(())
}

/// How many pages the program counted when it saved.
fn page_count(meta: &str) -> Option<u32> {
    let (_, rest) = meta.split_once("meta:page-count=\"")?;
    rest.split('"').next()?.parse().ok()
}

/// Text of the embedded formulas and charts, by the folder of each.
type Objects = HashMap<String, Vec<String>>;

/// Names of the categories and series of a chart are left out without `all`, for a sheet that
/// has them in its cells.
fn objects(archive: &mut Archive, all: bool, text: &mut Text) -> Result<Objects, Stop> {
    let names = archive.file_names().flatten();
    let folders: Vec<String> = names
        .filter_map(|name| name.strip_suffix("/content.xml").map(str::to_owned))
        .collect();
    let mut objects = Objects::new();
    for folder in folders {
        let Some(xml) = part_for(text, archive, &format!("{folder}/content.xml"))? else {
            continue;
        };
        let mut found = Vec::new();
        let mut contents = String::new();
        let mut skip = Skip::default();
        let mut titles = 0_usize;
        let mut is_name = false;
        let mut seen = HashSet::new();
        // Elements that are open and hold text.
        let mut within = 0_usize;
        visit(&xml, text, |event, _| {
            // The source of a formula, which repeats it.
            if skip.covers(event, &["annotation"]) {
                return Ok(());
            }
            match event {
                Event::Start(element) => match element.local_name().as_ref() {
                    "title" => titles += 1,
                    "p" | "mi" | "mo" | "mn" | "mtext" | "ms" => within += 1,
                    "table-cell" => {
                        let kind = attribute(element, "value-type");
                        is_name = all && kind.as_deref() == Some("string");
                    }
                    _ => {}
                },
                Event::End(element) => match element.local_name().as_ref() {
                    "title" => {
                        titles = titles.saturating_sub(1);
                        found.push(std::mem::take(&mut contents));
                    }
                    "table-cell" => {
                        if is_name && seen.insert(contents.clone()) {
                            found.push(std::mem::take(&mut contents));
                        }
                        contents.clear();
                    }
                    "math" => found.push(std::mem::take(&mut contents)),
                    "p" | "mi" | "mo" | "mn" | "mtext" | "ms" => {
                        within = within.saturating_sub(1);
                    }
                    _ => {}
                },
                event if within > 0 => characters(event, &mut contents),
                _ => {}
            }
            Ok(())
        })?;
        objects.insert(folder, found);
    }
    Ok(objects)
}

/// What a style says about the page on which its paragraph begins.
#[derive(Default)]
struct Style {
    parent: Option<String>,
    /// A new page before it, one after it, and one with another layout.
    before: Option<bool>,
    after: Option<bool>,
    layout: Option<bool>,
}

/// By their family, such as `paragraph` or `table`, and their name.
#[derive(Default)]
struct Styles {
    all: HashMap<(String, String), Style>,
    /// The style whose properties are being read.
    open: Option<(String, String)>,
}

impl Styles {
    fn start(&mut self, element: &BytesStart) {
        match element.name().as_ref() {
            "style:style" | "style:default-style" => {
                let value = |name| attribute(element, name);
                let family = value("family").unwrap_or_default();
                let key = (family, value("name").unwrap_or_default());
                let style = Style {
                    parent: value("parent-style-name"),
                    layout: value("master-page-name").map(|name| !name.is_empty()),
                    ..Style::default()
                };
                self.all.insert(key.clone(), style);
                self.open = Some(key);
            }
            "style:paragraph-properties" | "style:table-properties" => {
                let style = self.open.as_ref().and_then(|key| self.all.get_mut(key));
                if let Some(style) = style {
                    let is_page = |name| attribute(element, name).map(|value| value == "page");
                    style.before = is_page("break-before");
                    style.after = is_page("break-after");
                }
            }
            _ => {}
        }
    }

    /// Whether a page begins before and after a paragraph or table of this style. What the
    /// style leaves open its parents tell.
    fn breaks(&self, family: &str, name: &str) -> (bool, bool) {
        const DEEPEST: usize = 32;
        let mut found = Style::default();
        let mut next = Some(name);
        for _ in 0..DEEPEST {
            let Some(name) = next else {
                break;
            };
            let Some(style) = self.all.get(&(family.to_owned(), name.to_owned())) else {
                break;
            };
            found.before = found.before.or(style.before);
            found.after = found.after.or(style.after);
            found.layout = found.layout.or(style.layout);
            next = style.parent.as_deref();
        }
        let is = |value: Option<bool>| value == Some(true);
        (is(found.before) || is(found.layout), is(found.after))
    }
}

/// Paragraphs that are open. What stands within one, such as a note, a comment or a text box,
/// follows the outermost one instead of dividing its words.
#[derive(Default)]
struct Flow {
    /// `None` for elements whose own contents are only space between others.
    open: Vec<Option<(String, u32)>>,
    waiting: Vec<(String, u32)>,
}

impl Flow {
    fn write(&mut self, event: &Event) {
        if let Some(Some((paragraph, _))) = self.open.last_mut() {
            characters(event, paragraph);
        }
    }

    fn space(&mut self) {
        if let Some(Some((paragraph, _))) = self.open.last_mut() {
            paragraph.push(' ');
        }
    }

    fn close(&mut self, text: &mut Text) -> Result<(), Stop> {
        let closed = self.open.pop().flatten();
        if !self.open.is_empty() {
            self.waiting.extend(closed);
            return Ok(());
        }
        let page = text.page;
        for (paragraph, on) in closed.into_iter().chain(self.waiting.drain(..)) {
            text.page = on;
            text.add(&paragraph)?;
        }
        text.page = page;
        Ok(())
    }
}

fn is_paragraph(name: &str) -> bool {
    matches!(name, "text:p" | "text:h" | "svg:title" | "svg:desc")
}

/// Elements within a paragraph whose text does not belong to it.
fn is_aside(name: &str) -> bool {
    matches!(name, "text:note" | "office:annotation")
        || name.starts_with("draw:") && name != "draw:a"
}

fn flow(
    xml: &str,
    named: &str,
    counted: Option<u32>,
    kind: Kind,
    objects: &Objects,
    text: &mut Text,
) -> Result<(), Stop> {
    let mut styles = Styles::default();
    visit(named, text, |event, _| {
        if let Event::Start(element) = event {
            styles.start(element);
        }
        Ok(())
    })?;
    let slides = kind == Kind::Slides;
    text.page(u32::from(!slides))?;
    let begin = text.paragraphs.len();
    let mut flow = Flow::default();
    let mut skip = Skip::default();
    // Whether the page has a paragraph. A table and its first paragraph can both ask for one.
    let mut begun = false;
    // The last paragraph asked for a new page after it.
    let mut ended = false;
    let mut in_body = false;
    // Text that was deleted while changes were being recorded can still stand in its place.
    let mut change = None;
    let mut deletions = HashSet::new();
    let mut deleted = false;
    let result = visit(xml, text, |event, text| {
        if let Event::Start(element) = event {
            match element.name().as_ref() {
                "text:changed-region" => change = attribute(element, "id"),
                "text:deletion" => deletions.extend(change.take()),
                _ => {}
            }
        }
        if is_unwanted(&mut skip, event) {
            return Ok(());
        }
        match event {
            Event::Start(element) => {
                let name = element.name();
                let name: &str = name.as_ref();
                in_body |= name == "office:body";
                if !in_body {
                    styles.start(element);
                    return Ok(());
                }
                match name {
                    "text:p" | "text:h" | "table:table" if !slides && flow.open.is_empty() => {
                        let family = match name {
                            "table:table" => "table",
                            _ => "paragraph",
                        };
                        let style = attribute(element, "style-name").unwrap_or_default();
                        let (before, after) = styles.breaks(family, &style);
                        if ended || before && begun {
                            text.page(text.page + 1)?;
                            begun = false;
                        }
                        ended = after;
                        begun |= name != "table:table";
                    }
                    "text:soft-page-break" if !slides => {
                        text.page(text.page + 1)?;
                        begun = !flow.open.is_empty();
                    }
                    "draw:page" if slides => text.page(text.page + 1)?,
                    "draw:object" => {
                        let address = attribute(element, "href").unwrap_or_default();
                        let found = objects.get(&resolve("", &address));
                        for contents in found.into_iter().flatten() {
                            flow.waiting.push((contents.clone(), text.page));
                        }
                    }
                    "text:s" | "text:tab" | "text:line-break" => flow.space(),
                    "text:change-start" => {
                        let id = attribute(element, "change-id");
                        deleted |= id.is_some_and(|id| deletions.contains(&id));
                    }
                    "text:change-end" => deleted = false,
                    _ => {}
                }
                if is_paragraph(name) {
                    flow.open.push(Some((String::new(), text.page)));
                } else if is_aside(name) && name != "draw:page" {
                    flow.open.push(None);
                }
            }
            Event::End(element) => {
                let name = element.name();
                let name: &str = name.as_ref();
                if is_paragraph(name) || is_aside(name) && name != "draw:page" {
                    flow.close(text)?;
                }
            }
            event if !deleted => flow.write(event),
            _ => {}
        }
        Ok(())
    });
    // The program noted where pages began, and may count one more for the endnotes. Without
    // that, only a count that is the same as what the styles tell shows that it is right, and
    // only when all of the text was seen.
    let noted = xml.contains("use-soft-page-breaks=\"true\"");
    let known = match counted {
        Some(counted) if matches!(result, Ok(true)) => {
            counted == text.page || noted && counted > text.page
        }
        _ => noted,
    };
    if !slides && !known {
        let added = text.paragraphs.iter_mut().skip(begin).map(|(_, page)| page);
        // What stands before the damage may still be open.
        let open = flow.open.iter_mut().flatten().chain(&mut flow.waiting);
        for page in added.chain(open.map(|(_, page)| page)) {
            *page = 0;
        }
    }
    text.damaged |= !result?;
    while !flow.open.is_empty() {
        flow.close(text)?;
    }
    Ok(())
}

/// Headers and footers of the page layouts, each once.
fn margins(styles: &str, text: &mut Text) -> Result<(), Stop> {
    let mut flow = Flow::default();
    let mut skip = Skip::default();
    let mut within = false;
    let mut seen: Vec<String> = Vec::new();
    visit(styles, text, |event, text| {
        if is_unwanted(&mut skip, event) {
            return Ok(());
        }
        let is_margin =
            |name: &str| name.starts_with("style:header") || name.starts_with("style:footer");
        match event {
            Event::Start(element) => {
                let name = element.name();
                let name: &str = name.as_ref();
                within |= is_margin(name) && !name.ends_with("style");
                match name {
                    "text:s" | "text:tab" | "text:line-break" => flow.space(),
                    _ if within && is_paragraph(name) => {
                        flow.open.push(Some((String::new(), 0)));
                    }
                    _ => {}
                }
            }
            Event::End(element) => {
                let name = element.name();
                let name: &str = name.as_ref();
                within &= !is_margin(name);
                if is_paragraph(name)
                    && let Some(Some((paragraph, _))) = flow.open.pop()
                    && !seen.contains(&paragraph)
                {
                    text.add(&paragraph)?;
                    if seen.len() < 100 {
                        seen.push(paragraph);
                    }
                }
            }
            event => flow.write(event),
        }
        Ok(())
    })
    .map(drop)
}

/// Cells have the text that the program showed.
fn sheets(xml: &str, objects: &Objects, text: &mut Text) -> Result<(), Stop> {
    let mut skip = Skip::default();
    let mut row = Row::default();
    // Those of the row and of the cell, when they are repeated.
    let (mut rows, mut columns, mut width) = (1, 1, 0);
    let mut number = 0;
    // Tables within cells belong to them.
    let mut depth = 0;
    let mut within = 0_usize;
    let mut cell = String::new();
    // Comments, text boxes and charts follow the cells.
    let mut others = Vec::new();
    // Elements that are open within one of these.
    let mut beside = 0_usize;
    let whole = visit(xml, text, |event, text| {
        if is_unwanted(&mut skip, event) {
            return Ok(());
        }
        match event {
            Event::Start(element) => {
                let name = element.name();
                let count = |name| {
                    let count = attribute(element, name).and_then(|count| count.parse().ok());
                    count.unwrap_or(1_usize)
                };
                match name.as_ref() {
                    "table:table" if beside == 0 => {
                        depth += 1;
                        if depth == 1 {
                            number += 1;
                            text.page(number)?;
                            text.add(&attribute(element, "name").unwrap_or_default())?;
                        }
                    }
                    "table:table-row" if depth == 1 => {
                        rows = count("number-rows-repeated").min(MOST_ROWS);
                        width = 0;
                    }
                    "table:table-cell" | "table:covered-table-cell" if depth == 1 => {
                        columns = count("number-columns-repeated");
                    }
                    "draw:object" => {
                        let address = attribute(element, "href").unwrap_or_default();
                        let found = objects.get(&resolve("", &address));
                        others.extend(found.into_iter().flatten().cloned());
                    }
                    "text:s" | "text:tab" | "text:line-break" => cell.push(' '),
                    _ => {}
                }
                let name: &str = name.as_ref();
                within += usize::from(is_paragraph(name));
                if beside > 0 || depth > 0 && is_aside(name) {
                    beside += 1;
                }
            }
            Event::End(element) => {
                let name = element.name();
                let name: &str = name.as_ref();
                within = within.saturating_sub(is_paragraph(name).into());
                match name {
                    _ if beside > 0 => {
                        beside -= 1;
                        if is_paragraph(name) {
                            others.push(std::mem::take(&mut cell));
                        }
                    }
                    "text:p" => cell.push(' '),
                    "table:table-cell" | "table:covered-table-cell" if depth == 1 => {
                        let count = columns.min(MOST_COLUMNS.saturating_sub(width));
                        width += count;
                        if !cell.trim().is_empty() {
                            for _ in 0..count {
                                row.write(cell.trim());
                            }
                        }
                        cell.clear();
                    }
                    "table:table-row" if depth == 1 => row.repeat(rows, text)?,
                    "table:table" => {
                        depth -= 1;
                        if depth == 0 {
                            for other in others.drain(..) {
                                text.add(&other)?;
                            }
                        }
                    }
                    _ => {}
                }
            }
            event if within > 0 && depth > 0 => characters(event, &mut cell),
            _ => {}
        }
        Ok(())
    })?;
    text.damaged |= !whole;
    row.end(text)
}
