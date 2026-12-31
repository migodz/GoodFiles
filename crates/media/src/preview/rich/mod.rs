//! Documents as text with its structure.

pub mod book;
pub mod markdown;
pub mod open;
pub mod slides;
pub mod word;

use crate::text::zipped::{Archive, Link};
use crate::text::{Full, Stop, Text, office};
use gf_contracts::media::{Block, Heading, RichText, Span, VisualInfo};
use std::collections::HashMap;

/// Of a whole document.
const MOST_BLOCKS: usize = 500_000;
/// Of a whole document in JSON, roughly.
const MOST_BYTES: usize = 64 << 20;
/// What a span without text needs in JSON.
const SPAN: usize = 110;
/// Longer paragraphs are cut.
const LONGEST_PARAGRAPH: usize = 4 << 20;
/// Longer blocks are divided, so that no part of a document is much longer than others.
const LONGEST_BLOCK: usize = 64 << 10;
/// Blocks that are shown at once, and their size in JSON.
const PART_BLOCKS: usize = 200;
const PART_BYTES: usize = 256 << 10;
const MOST_HEADINGS: usize = 1000;
const LONGEST_HEADING: usize = 200;
/// Pixels; larger numbers in a file are nonsense.
const LARGEST_PICTURE: f64 = 20_000.0;

/// A document that has been read.
pub struct Document {
    blocks: Vec<Block>,
    bytes: usize,
    pub cover: Option<VisualInfo>,
}

impl Document {
    /// The blocks from a position on, as many as are shown at once. At least one, if there is
    /// one.
    pub fn part(&self, from: u32) -> RichText {
        let from = (from as usize).min(self.blocks.len());
        let rest = &self.blocks[from..];
        let mut bytes = 0;
        let fitting = rest.iter().take(PART_BLOCKS).take_while(|block| {
            let first = bytes == 0;
            bytes += block_size(block);
            first || bytes <= PART_BYTES
        });
        let end = from + fitting.count();
        RichText {
            blocks: self.blocks[from..end].to_vec(),
            next: (end < self.blocks.len()).then_some(end as u32),
        }
    }

    /// The headings of the whole document. Many documents begin at the second level.
    pub fn outline(&self) -> Vec<Heading> {
        let has_pages = |block: &Block| matches!(block, Block::Page { .. });
        // The first page may begin without a mark, when it is not the only one.
        let mut page = self.blocks.iter().any(has_pages).then_some(1);
        let headings = self.blocks.iter().zip(0..).filter_map(|(block, position)| {
            let (level, text) = match block {
                Block::Heading { level, text } => (level, text),
                Block::Page { number } => {
                    page = Some(*number);
                    return None;
                }
                _ => return None,
            };
            let title = text.iter().flat_map(|span| span.text.chars());
            let title = title.map(|c| if c.is_control() { ' ' } else { c });
            Some(Heading {
                title: title.take(LONGEST_HEADING).collect(),
                level: *level,
                block: position,
                page,
            })
        });
        let mut headings: Vec<_> = headings.take(MOST_HEADINGS).collect();
        let highest = headings.iter().map(|heading| heading.level).min();
        for heading in &mut headings {
            heading.level -= highest.unwrap_or(0);
        }
        headings
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// All pictures, also the cover.
    pub fn pictures(&mut self) -> impl Iterator<Item = &mut VisualInfo> {
        let pictures = self.blocks.iter_mut().filter_map(|block| match block {
            Block::Picture { visual, .. } => Some(visual),
            _ => None,
        });
        pictures.chain(&mut self.cover)
    }

    /// In memory, roughly.
    pub fn size(&self) -> usize {
        self.bytes
    }
}

/// Collects blocks in reading order.
pub struct Writer<'a> {
    blocks: Vec<Block>,
    bytes: usize,
    pub alive: &'a dyn Fn(),
}

impl<'a> Writer<'a> {
    pub fn new(alive: &'a dyn Fn()) -> Self {
        Self {
            blocks: vec![],
            bytes: 0,
            alive,
        }
    }

    pub fn add(&mut self, block: Block) -> Result<(), Full> {
        if self.blocks.len().is_multiple_of(256) {
            (self.alive)();
        }
        if block_size(&block) <= LONGEST_BLOCK {
            return self.push(block);
        }
        for part in divide(block) {
            self.push(part)?;
        }
        Ok(())
    }

    fn push(&mut self, block: Block) -> Result<(), Full> {
        self.bytes += block_size(&block);
        if self.blocks.len() >= MOST_BLOCKS || self.bytes > MOST_BYTES {
            return Err(Full);
        }
        self.blocks.push(block);
        Ok(())
    }

    /// Adds a paragraph, unless it is empty.
    pub fn paragraph(&mut self, text: Vec<Span>) -> Result<(), Full> {
        match text.is_empty() {
            true => Ok(()),
            false => self.add(Block::Paragraph { text }),
        }
    }

    pub fn finish(self, cover: Option<VisualInfo>) -> Document {
        Document {
            blocks: self.blocks,
            bytes: self.bytes,
            cover,
        }
    }
}

fn size(spans: &[Span]) -> usize {
    let long = |span: &Span| SPAN + span.text.len() + span.link.as_ref().map_or(0, String::len);
    spans.iter().map(long).sum()
}

fn block_size(block: &Block) -> usize {
    64 + match block {
        Block::Heading { text, .. }
        | Block::Paragraph { text }
        | Block::ListItem { text, .. }
        | Block::Quote { text } => size(text),
        Block::Code { text, .. } => text.len(),
        Block::TableRow { cells, .. } => cells.iter().map(|cell| 4 + size(cell)).sum(),
        Block::Picture { description, .. } => SPAN + description.len(),
        Block::Rule | Block::Page { .. } => 0,
    }
}

/// Makes several blocks of a long one. Only the first has the mark of a list or a heading.
fn divide(block: Block) -> Vec<Block> {
    match block {
        Block::Code { text, language } => pieces(&text)
            .map(|text| Block::Code {
                text: text.to_owned(),
                language: language.clone(),
            })
            .collect(),
        Block::Quote { text } => {
            let quote = |text| Block::Quote { text };
            divide_spans(text).into_iter().map(quote).collect()
        }
        Block::Heading { .. } | Block::Paragraph { .. } | Block::ListItem { .. } => {
            let mut first = block;
            let (Block::Heading { text, .. }
            | Block::Paragraph { text }
            | Block::ListItem { text, .. }) = &mut first
            else {
                return vec![];
            };
            let mut parts = divide_spans(std::mem::take(text)).into_iter();
            *text = parts.next().unwrap_or_default();
            let rest = parts.map(|text| Block::Paragraph { text });
            std::iter::once(first).chain(rest).collect()
        }
        Block::TableRow {
            first,
            header,
            mut cells,
        } => {
            // A row stays whole; what does not fit is left out of its cells.
            let most = LONGEST_BLOCK / cells.len().max(1);
            for cell in &mut cells {
                if 4 + size(cell) > most {
                    let mut room = most;
                    cell.retain_mut(|span| {
                        room = room.saturating_sub(SPAN);
                        let length = span.text.floor_char_boundary(room);
                        span.text.truncate(length);
                        room -= length;
                        length > 0
                    });
                }
            }
            vec![Block::TableRow {
                first,
                header,
                cells,
            }]
        }
        block => vec![block],
    }
}

fn divide_spans(spans: Vec<Span>) -> Vec<Vec<Span>> {
    let mut parts = vec![vec![]];
    let mut used = 0;
    for span in spans {
        for text in pieces(&span.text) {
            let size = SPAN + text.len();
            if used + size > LONGEST_BLOCK && used > 0 {
                parts.push(vec![]);
                used = 0;
            }
            used += size;
            if let Some(part) = parts.last_mut() {
                part.push(Span {
                    text: text.to_owned(),
                    ..span.clone()
                });
            }
        }
    }
    parts
}

/// Parts of a long text, divided at line ends or spaces where there are some.
fn pieces(mut text: &str) -> impl Iterator<Item = &str> {
    const LONGEST: usize = LONGEST_BLOCK / 2;
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let mut end = text.floor_char_boundary(LONGEST);
        if end < text.len() {
            let half = &text[..end];
            let good = half.rfind('\n').or_else(|| half.rfind(' '));
            end = good.filter(|at| *at > LONGEST / 2).map_or(end, |at| at + 1);
        }
        let (piece, rest) = text.split_at(end);
        text = rest;
        Some(piece)
    })
}

/// Text in several styles. A `Span` without text stands for a style.
#[derive(Default)]
pub struct Spans {
    spans: Vec<Span>,
    length: usize,
}

impl Spans {
    pub fn push(&mut self, text: &str, style: &Span) {
        let room = LONGEST_PARAGRAPH.saturating_sub(self.length);
        let text = &text[..text.floor_char_boundary(room)];
        if text.is_empty() {
            return;
        }
        self.length += text.len();
        let alike = |last: &&mut Span| {
            let style = Span {
                text: String::new(),
                ..style.clone()
            };
            let last = Span {
                text: String::new(),
                ..(**last).clone()
            };
            last == style
        };
        let clean = text
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .filter(|c| !c.is_control() || *c == '\n');
        match self.spans.last_mut().filter(alike) {
            Some(last) => last.text.extend(clean),
            None => self.spans.push(Span {
                text: clean.collect(),
                ..style.clone()
            }),
        }
    }

    /// Like [`Spans::push`], with every run of white space as one space, as in web pages.
    pub fn push_flowing(&mut self, text: &str, style: &Span) {
        let mut flowing = String::with_capacity(text.len());
        let mut space = self.ends_with_space();
        for c in text.chars() {
            let blank = c.is_whitespace() && c != '\u{A0}' && c != '\u{3000}';
            if !(blank && space) {
                flowing.push(if blank { ' ' } else { c });
            }
            space = blank;
        }
        self.push(&flowing, style);
    }

    /// Also at the very beginning, where a space is not wanted either.
    fn ends_with_space(&self) -> bool {
        let last = self.spans.last();
        last.is_none_or(|span| span.text.ends_with([' ', '\n']))
    }

    /// The text of the last style.
    pub fn last(&self) -> &str {
        self.spans.last().map_or("", |span| &span.text)
    }

    pub fn is_blank(&self) -> bool {
        self.spans.iter().all(|span| span.text.trim().is_empty())
    }

    pub fn append(&mut self, spans: Vec<Span>) {
        for span in spans {
            let style = Span {
                text: String::new(),
                ..span
            };
            self.push(&span.text, &style);
        }
    }

    pub fn take(&mut self) -> Self {
        std::mem::take(self)
    }

    /// Without white space around the text; none at all when there is nothing else.
    pub fn finish(mut self) -> Vec<Span> {
        while let Some(first) = self.spans.first_mut() {
            first
                .text
                .drain(..first.text.len() - first.text.trim_start().len());
            if !first.text.is_empty() {
                break;
            }
            self.spans.remove(0);
        }
        while let Some(last) = self.spans.last_mut() {
            last.text.truncate(last.text.trim_end().len());
            if !last.text.is_empty() {
                break;
            }
            self.spans.pop();
        }
        self.spans
    }
}

/// The address, when it is one that a click in a preview may open.
pub fn web_link(address: &str) -> Option<String> {
    const MOST: usize = 4096;
    let address = address.trim();
    let (scheme, _) = address.split_once(':')?;
    let known = ["http", "https", "mailto"]
        .iter()
        .any(|known| scheme.eq_ignore_ascii_case(known));
    let clean = address.len() <= MOST && !address.contains(|c: char| c.is_control());
    (known && clean).then(|| address.to_owned())
}

/// A picture that the document contains. The address is the name of its part until the
/// application replaces it. `None` for vector formats of Windows, which nothing draws.
pub fn picture(part: Option<String>, width: f64, height: f64, description: &str) -> Block {
    let shown = |part: &String| {
        let extension = part.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        !matches!(extension.as_str(), "emf" | "wmf" | "emz" | "wmz" | "svm")
    };
    let pixels = |length: f64| length.clamp(0.0, LARGEST_PICTURE).round() as u32;
    Block::Picture {
        visual: VisualInfo {
            url: part.filter(shown),
            width: pixels(width),
            height: pixels(height),
            duration_ms: None,
            approximate: false,
        },
        description: description.trim().chars().take(1000).collect(),
    }
}

/// Relationships of a part by number.
fn links(archive: &mut Archive, of: &str) -> Result<HashMap<String, Link>, Stop> {
    let links = office::links(archive, of)?;
    Ok(links
        .into_iter()
        .map(|link| (link.id.clone(), link))
        .collect())
}

/// A table that is being read. Tables within its cells become text of the cell.
#[derive(Default)]
pub struct Table {
    rows: Vec<Vec<Vec<Span>>>,
    cell: Spans,
    pub header: bool,
    /// Its style may give the first row another look.
    pub styled: bool,
    /// Empty cells that follow the current one, because it is wider.
    pub wider: usize,
}

/// More columns than this are not shown.
const MOST_COLUMNS: usize = 50;

impl Table {
    pub fn row(&mut self) {
        self.rows.push(vec![]);
    }

    /// Adds a paragraph to the current cell.
    pub fn write(&mut self, text: Vec<Span>) {
        if !self.cell.is_blank() {
            self.cell.push("\n", &Span::default());
        }
        self.cell.append(text);
    }

    pub fn end_cell(&mut self) {
        let cell = self.cell.take().finish();
        let wider = std::mem::take(&mut self.wider);
        if let Some(row) = self.rows.last_mut() {
            let room = MOST_COLUMNS.saturating_sub(row.len());
            let empty = std::iter::repeat_n(vec![], wider);
            row.extend(std::iter::once(cell).chain(empty).take(room));
        }
    }

    /// Without empty rows and columns at the end.
    fn finish(mut self) -> impl Iterator<Item = Block> {
        let used = |row: &Vec<Vec<Span>>| {
            let last = row.iter().rposition(|cell| !cell.is_empty());
            last.map_or(0, |last| last + 1)
        };
        let width = self.rows.iter().map(used).max().unwrap_or(0);
        let last = self.rows.iter().rposition(|row| used(row) > 0);
        self.rows.truncate(last.map_or(0, |last| last + 1));
        let header = self.header && self.rows.len() > 1;
        let rows = self.rows.into_iter().enumerate();
        rows.map(move |(index, mut cells)| {
            cells.resize(width, vec![]);
            Block::TableRow {
                first: index == 0,
                header: header && index == 0,
                cells,
            }
        })
    }

    /// The table as text, for the cell of another one.
    fn into_text(self) -> Vec<Vec<Span>> {
        self.rows
            .into_iter()
            .flatten()
            .filter(|cell| !cell.is_empty())
            .collect()
    }
}

/// The tables that are open, the innermost last, and where finished blocks go.
#[derive(Default)]
pub struct Tables(Vec<Table>);

impl Tables {
    pub fn begin(&mut self, header: bool) {
        // Deeper ones only fill the same cell.
        self.0.push(Table {
            header,
            ..Table::default()
        });
    }

    pub fn current(&mut self) -> Option<&mut Table> {
        self.0.last_mut()
    }

    /// Ends the innermost table and returns its rows, or none when it lies in another one.
    pub fn finish(&mut self) -> Vec<Block> {
        let Some(table) = self.0.pop() else {
            return vec![];
        };
        let Some(outer) = self.0.last_mut() else {
            return table.finish().collect();
        };
        for text in table.into_text() {
            outer.write(text);
        }
        vec![]
    }

    pub fn end(&mut self, writer: &mut Writer) -> Result<(), Full> {
        self.finish()
            .into_iter()
            .try_for_each(|row| writer.add(row))
    }
}

/// Formats that only give their text: the old ones of Office, and RTF.
pub fn plain(text: &Text, writer: &mut Writer) -> Result<(), Full> {
    let mut shown = 0;
    for (paragraph, page) in text.paragraphs() {
        if page > shown {
            shown = page;
            writer.add(Block::Page { number: page })?;
        }
        let mut spans = Spans::default();
        spans.push(paragraph, &Span::default());
        writer.paragraph(spans.finish())?;
    }
    Ok(())
}

/// Numbers of list items as text, in the notations of Word. The names are those of
/// `ST_NumberFormat`.
pub fn number(value: u32, format: &str) -> String {
    match format {
        "decimalZero" => format!("{value:02}"),
        "lowerLetter" => letters(value).to_ascii_lowercase(),
        "upperLetter" => letters(value),
        "lowerRoman" => roman(value).to_ascii_lowercase(),
        "upperRoman" => roman(value),
        "chineseCounting"
        | "chineseCountingThousand"
        | "ideographDigital"
        | "japaneseCounting"
        | "taiwaneseCounting"
        | "taiwaneseCountingThousand"
        | "japaneseDigitalTenThousand" => chinese(value),
        "decimalEnclosedCircle" | "decimalEnclosedCircleChinese" if (1..=20).contains(&value) => {
            char::from_u32(0x245F + value).map_or_else(String::new, String::from)
        }
        _ => value.to_string(),
    }
}

/// A … Z, AA, BB: letters are repeated, not counted on as in the columns of a sheet.
fn letters(value: u32) -> String {
    let Some(index) = value.checked_sub(1) else {
        return value.to_string();
    };
    let letter = char::from(b'A' + (index % 26) as u8);
    let times = (index / 26 + 1).min(20) as usize;
    std::iter::repeat_n(letter, times).collect()
}

fn roman(value: u32) -> String {
    const PARTS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    if !(1..4000).contains(&value) {
        return value.to_string();
    }
    let mut rest = value;
    let mut roman = String::new();
    for (size, part) in PARTS {
        while rest >= size {
            roman.push_str(part);
            rest -= size;
        }
    }
    roman
}

fn chinese(value: u32) -> String {
    const DIGITS: [char; 10] = ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    const UNITS: [(u32, char); 3] = [(1000, '千'), (100, '百'), (10, '十')];
    if !(1..10_000).contains(&value) {
        return value.to_string();
    }
    let mut rest = value;
    let mut text = String::new();
    let mut gap = false;
    for (size, unit) in UNITS {
        let digit = rest / size;
        rest %= size;
        if digit == 0 {
            gap = !text.is_empty();
            continue;
        }
        if gap {
            text.push('零');
            gap = false;
        }
        // 十二, not 一十二.
        if !(size == 10 && digit == 1 && text.is_empty()) {
            text.push(DIGITS[digit as usize]);
        }
        text.push(unit);
    }
    if rest > 0 {
        if gap {
            text.push('零');
        }
        text.push(DIGITS[rest as usize]);
    }
    text
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::fmt::Write;

    /// One line for each block, which is easy to compare: `# title`, `- item`, `**bold**`.
    pub fn outline(contents: &RichText) -> String {
        let mut lines = String::new();
        for block in &contents.blocks {
            let line = match block {
                Block::Heading { level, text } => {
                    format!("{} {}", "#".repeat((*level).into()), spans(text))
                }
                Block::Paragraph { text } => spans(text),
                Block::ListItem {
                    level,
                    number,
                    done,
                    text,
                } => {
                    let mark = match (number, done) {
                        (Some(number), _) => number.as_str(),
                        (None, None) => "-",
                        (None, Some(true)) => "[x]",
                        (None, Some(false)) => "[ ]",
                    };
                    format!("{}{mark} {}", "  ".repeat((*level).into()), spans(text))
                }
                Block::Quote { text } => format!("> {}", spans(text)),
                Block::Code { text, language } => {
                    format!("```{} {text:?}", language.as_deref().unwrap_or(""))
                }
                // The rows of a table share a line.
                Block::TableRow {
                    first,
                    header,
                    cells,
                } => {
                    let cells: Vec<_> = cells.iter().map(|cell| spans(cell)).collect();
                    let cells = cells.join(" | ");
                    match (first, header) {
                        (true, true) => format!("table! {cells}"),
                        (true, false) => format!("table {cells}"),
                        (false, _) => {
                            lines.pop();
                            format!(" / {cells}")
                        }
                    }
                }
                Block::Picture {
                    visual,
                    description,
                } => format!(
                    "picture {} {}x{} {description}",
                    visual.url.as_deref().unwrap_or("none"),
                    visual.width,
                    visual.height
                ),
                Block::Rule => "---".to_owned(),
                Block::Page { number } => format!("page {number}"),
            };
            writeln!(lines, "{}", line.trim_end()).unwrap();
        }
        lines
    }

    fn spans(spans: &[Span]) -> String {
        let mut line = String::new();
        for span in spans {
            let mut marks = String::new();
            for (set, mark) in [
                (span.bold, "**"),
                (span.italic, "_"),
                (span.underline, "+"),
                (span.strike, "~"),
                (span.code, "`"),
            ] {
                marks.push_str(if set { mark } else { "" });
            }
            let back: String = marks.chars().rev().collect();
            let text = format!("{marks}{}{back}", span.text.replace('\n', "⏎"));
            match &span.link {
                Some(link) => write!(line, "[{text}]({link})").unwrap(),
                None => line.push_str(&text),
            }
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_in_word() {
        for (value, format, expected) in [
            (3, "decimal", "3"),
            (3, "decimalZero", "03"),
            (28, "lowerLetter", "bb"),
            (1994, "upperRoman", "MCMXCIV"),
            (10, "chineseCounting", "十"),
            (12, "chineseCountingThousand", "十二"),
            (20, "chineseCounting", "二十"),
            (105, "chineseCounting", "一百零五"),
            (2030, "chineseCounting", "二千零三十"),
            (7, "decimalEnclosedCircle", "⑦"),
            (0, "upperLetter", "0"),
            (u32::MAX, "lowerRoman", "4294967295"),
        ] {
            assert_eq!(number(value, format), expected);
        }
    }

    #[test]
    fn only_addresses_of_the_web_are_links() {
        for (address, allowed) in [
            ("https://example.com/a", true),
            (" HTTP://example.com", true),
            ("mailto:info@example.com", true),
            ("file:///C:/Windows", false),
            ("javascript:alert(1)", false),
            ("ms-settings:display", false),
            ("page.html", false),
            ("https://example.com/\u{1}", false),
        ] {
            assert_eq!(web_link(address).is_some(), allowed, "{address}");
        }
    }

    fn paragraph(text: &str) -> Vec<Span> {
        let mut spans = Spans::default();
        spans.push(text, &Span::default());
        spans.finish()
    }

    fn text_of(block: &Block) -> String {
        match block {
            Block::Paragraph { text } | Block::ListItem { text, .. } => {
                text.iter().map(|span| span.text.as_str()).collect()
            }
            Block::Code { text, .. } => text.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_long_document_is_read_in_parts() {
        let mut writer = Writer::new(&|| {});
        for number in 0..450 {
            let text = paragraph(&number.to_string());
            let block = match number % 100 {
                0 => Block::Heading { level: 2, text },
                1 => Block::Heading { level: 3, text },
                _ => Block::Paragraph { text },
            };
            writer.add(block).unwrap();
        }
        let long = paragraph(&"长文字 ".repeat(5000));
        for _ in 0..20 {
            writer.paragraph(long.clone()).unwrap();
        }
        let document = writer.finish(None);
        let mut from = Some(0);
        let mut lengths = vec![];
        while let Some(start) = from {
            let part = document.part(start);
            lengths.push(part.blocks.len());
            from = part.next;
        }
        assert_eq!(lengths.iter().sum::<usize>(), document.blocks.len());
        assert_eq!(lengths[..2], [200, 200]);
        assert!(lengths[3..].iter().all(|length| (1..10).contains(length)));
        assert_eq!(document.part(90_000).blocks, []);
        let outline = document.outline();
        let outline: Vec<_> = outline.iter().map(|h| (h.level, h.block)).collect();
        assert_eq!(outline[..3], [(0, 0), (1, 1), (0, 100)]);
    }

    #[test]
    fn long_blocks_are_divided_without_loss() {
        let mut writer = Writer::new(&|| {});
        let long = "一些 文字\n".repeat(20_000);
        let item = Block::ListItem {
            level: 0,
            number: Some("1.".into()),
            done: None,
            text: paragraph(&long),
        };
        writer.add(item).unwrap();
        assert!(matches!(writer.blocks[0], Block::ListItem { .. }));
        let all: String = writer.blocks.iter().map(text_of).collect();
        assert_eq!(all, long.trim());
        writer.blocks.clear();
        let code = Block::Code {
            text: long.clone(),
            language: None,
        };
        writer.add(code).unwrap();
        assert!(writer.blocks.iter().all(|b| text_of(b).ends_with('\n')));
        assert_eq!(writer.blocks.iter().map(text_of).collect::<String>(), long);
        writer.blocks.clear();
        let row = Block::TableRow {
            first: true,
            header: false,
            cells: vec![paragraph("a"), paragraph(&long)],
        };
        writer.add(row).unwrap();
        assert!(block_size(&writer.blocks[0]) <= LONGEST_BLOCK);
        // Whatever the file contains, reading comes to an end.
        while writer.paragraph(paragraph(&long)).is_ok() {}
        assert!(writer.bytes < MOST_BYTES + LONGEST_BLOCK * 2);
    }
}
