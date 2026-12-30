//! Documents as text with its structure.

pub mod book;
pub mod markdown;
pub mod open;
pub mod slides;
pub mod word;

use crate::text::zipped::{Archive, Link};
use crate::text::{Full, Stop, Text, office};
use gf_contracts::media::{Block, RichText, Span, VisualInfo};
use std::collections::HashMap;

const MOST_BLOCKS: usize = 3000;
/// Of the JSON text, roughly. Enough for the blocks of any ordinary document.
const MOST_BYTES: usize = 4 << 20;
/// What a span without text needs in JSON.
const SPAN: usize = 110;
/// A paragraph is cut here.
const LONGEST_PARAGRAPH: usize = 256 << 10;
/// Pixels; larger numbers in a file are nonsense.
const LARGEST_PICTURE: f64 = 20_000.0;

/// Collects blocks in reading order.
pub struct Writer<'a> {
    pub contents: RichText,
    bytes: usize,
    pub alive: &'a dyn Fn(),
}

impl<'a> Writer<'a> {
    pub fn new(alive: &'a dyn Fn()) -> Self {
        Self {
            contents: RichText::default(),
            bytes: 0,
            alive,
        }
    }

    pub fn add(&mut self, mut block: Block) -> Result<(), Full> {
        if self.contents.blocks.len().is_multiple_of(256) {
            (self.alive)();
        }
        let room = MOST_BYTES.saturating_sub(self.bytes);
        let mut full = self.contents.blocks.len() >= MOST_BLOCKS;
        if let Block::Table { rows, .. } = &mut block {
            let mut used = 0;
            let fitting = rows.iter().take_while(|row| {
                used += row.iter().map(|cell| 4 + size(cell)).sum::<usize>();
                used <= room
            });
            let fitting = fitting.count();
            if !full && fitting < rows.len() {
                rows.truncate(fitting);
                self.contents.blocks.push(block);
                self.contents.truncated = true;
                return Err(Full);
            }
        }
        let size = block_size(&block);
        full |= size > room;
        if full {
            self.contents.truncated = true;
            return Err(Full);
        }
        self.bytes += size;
        self.contents.blocks.push(block);
        Ok(())
    }

    /// Adds a paragraph, unless it is empty.
    pub fn paragraph(&mut self, text: Vec<Span>) -> Result<(), Full> {
        match text.is_empty() {
            true => Ok(()),
            false => self.add(Block::Paragraph { text }),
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
        Block::Table { rows, .. } => rows.iter().flatten().map(|cell| 4 + size(cell)).sum(),
        Block::Picture { description, .. } => SPAN + description.len(),
        Block::Rule | Block::Page { .. } => 0,
    }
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
const MOST_COLUMNS: usize = 200;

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

    /// Without empty rows and columns at the end; `None` when nothing is left.
    pub fn finish(mut self) -> Option<Block> {
        let width = self.rows.iter().map(|row| {
            let last = row.iter().rposition(|cell| !cell.is_empty());
            last.map_or(0, |last| last + 1)
        });
        let width = width.max().unwrap_or(0);
        for row in &mut self.rows {
            row.resize(width, vec![]);
        }
        let last = self
            .rows
            .iter()
            .rposition(|row| row.iter().any(|cell| !cell.is_empty()));
        self.rows.truncate(last? + 1);
        Some(Block::Table {
            header: self.header && self.rows.len() > 1,
            rows: self.rows,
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

    pub fn end(&mut self, writer: &mut Writer) -> Result<(), Full> {
        let Some(table) = self.0.pop() else {
            return Ok(());
        };
        match self.0.last_mut() {
            Some(outer) => {
                for text in table.into_text() {
                    outer.write(text);
                }
                Ok(())
            }
            None => table.finish().map_or(Ok(()), |table| writer.add(table)),
        }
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
    writer.contents.truncated |= text.truncated();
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
                Block::Table { header, rows } => {
                    let rows = rows.iter().map(|row| {
                        let cells: Vec<_> = row.iter().map(|cell| spans(cell)).collect();
                        cells.join(" | ")
                    });
                    let rows: Vec<_> = rows.collect();
                    format!(
                        "table{} {}",
                        if *header { "!" } else { "" },
                        rows.join(" / ")
                    )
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

    #[test]
    fn contents_stay_below_the_limits() {
        let paragraph = |text: &str| {
            let mut spans = Spans::default();
            spans.push(text, &Span::default());
            spans.finish()
        };
        let mut writer = Writer::new(&|| {});
        let added = (0..5000).take_while(|_| writer.paragraph(paragraph("a")).is_ok());
        assert_eq!(added.count(), MOST_BLOCKS);
        assert!(writer.contents.truncated);

        let mut writer = Writer::new(&|| {});
        let long = paragraph(&"文".repeat(1 << 20));
        assert!(long[0].text.len() <= LONGEST_PARAGRAPH);
        while writer.paragraph(long.clone()).is_ok() {}
        assert!(writer.contents.blocks.len() > 10 && writer.bytes <= MOST_BYTES);

        let mut writer = Writer::new(&|| {});
        let rows = vec![vec![long; 3]; 100];
        let table = Block::Table {
            header: false,
            rows,
        };
        assert!(writer.add(table).is_err());
        let Block::Table { rows, .. } = &writer.contents.blocks[0] else {
            panic!("no table");
        };
        assert_eq!(rows.len(), 5);
    }
}
