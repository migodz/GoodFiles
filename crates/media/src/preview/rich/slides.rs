//! PowerPoint presentations.

use super::word::EMU;
use super::{Spans, Tables, Writer, links, number, picture, web_link};
use crate::text::Stop;
use crate::text::office::{Skip, slide_parts};
use crate::text::zipped::{Archive, Link, attribute, characters, events, part};
use gf_contracts::media::{Block, Span};
use quick_xml::events::{BytesStart, Event};
use std::collections::HashMap;

pub fn read(archive: &mut Archive, main: &str, writer: &mut Writer) -> Result<(), Stop> {
    for (number, slide) in (1..).zip(slide_parts(archive, main)?) {
        (writer.alive)();
        writer.add(Block::Page { number })?;
        let Some(contents) = part(archive, &slide)? else {
            continue;
        };
        let mut reader = Reader {
            links: links(archive, &slide)?,
            ..Reader::default()
        };
        let mut skip = Skip::default();
        events(&contents, |event| {
            if skip.covers(event, &["Fallback"]) {
                return Ok(());
            }
            match event {
                Event::Start(element) => reader.start(element),
                Event::End(element) => return reader.end(element.local_name().as_ref(), writer),
                event if reader.text => {
                    let mut text = String::new();
                    characters(event, &mut text);
                    reader.push(&text);
                }
                _ => {}
            }
            Ok(())
        })?;
        // People read the title first, wherever it lies in the file.
        for block in reader.titles.into_iter().chain(reader.blocks) {
            writer.add(block)?;
        }
    }
    Ok(())
}

/// Role of a shape in the layout of the slide.
#[derive(Default, Clone, Copy, PartialEq)]
enum Role {
    #[default]
    None,
    Title,
    /// Its paragraphs have bullets unless they say otherwise.
    Body,
    /// Date, footer and slide number.
    Unwanted,
}

#[derive(Default)]
struct Paragraph {
    spans: Spans,
    level: u8,
    /// Whether it says that it has a sign, or none.
    bullet: Option<bool>,
    /// Notation such as `arabicPeriod`, and the first number.
    numbered: Option<(String, u32)>,
}

#[derive(Default)]
struct Reader {
    links: HashMap<String, Link>,
    titles: Vec<Block>,
    blocks: Vec<Block>,
    role: Role,
    paragraph: Option<Paragraph>,
    /// How far the numbered items of the shape were counted at each level.
    counts: [Option<u32>; 9],
    tables: Tables,
    run: Span,
    text: bool,
    in_run: bool,
    description: String,
    /// The picture of the shape and its size, which follows it.
    image: Option<String>,
    size: (f64, f64),
}

impl Reader {
    fn start(&mut self, element: &BytesStart) {
        let on = |name| matches!(attribute(element, name).as_deref(), Some("1" | "true"));
        match element.local_name().as_ref() {
            "sp" | "pic" | "graphicFrame" => {
                self.role = Role::None;
                self.counts = [None; 9];
                self.image = None;
                self.size = (0.0, 0.0);
            }
            "cNvPr" => {
                self.description = attribute(element, "descr").unwrap_or_default();
            }
            "ph" => {
                self.role = match attribute(element, "type").as_deref() {
                    Some("title" | "ctrTitle") => Role::Title,
                    None | Some("body" | "obj") => Role::Body,
                    Some("dt" | "ftr" | "sldNum" | "hdr") => Role::Unwanted,
                    _ => Role::None,
                };
            }
            "blip" => {
                let link = attribute(element, "embed").and_then(|id| self.links.get(&id));
                let link = link.filter(|link| link.external.is_none());
                self.image = link.map(|link| link.target.clone());
            }
            "ext" => {
                let size = |name| attribute(element, name)?.parse::<f64>().ok();
                if let (Some(width), Some(height)) = (size("cx"), size("cy")) {
                    self.size = (width / EMU, height / EMU);
                }
            }
            "tbl" => self.tables.begin(false),
            "tblPr" => {
                if let Some(table) = self.tables.current() {
                    table.header = on("firstRow");
                }
            }
            "tr" => {
                if let Some(table) = self.tables.current() {
                    table.row();
                }
            }
            "p" => self.paragraph = Some(Paragraph::default()),
            "pPr" => {
                if let Some(paragraph) = &mut self.paragraph {
                    let level = attribute(element, "lvl").and_then(|level| level.parse().ok());
                    paragraph.level = level.unwrap_or(0_u8).min(8);
                }
            }
            "buNone" => self.bullet(false),
            "buChar" | "buBlip" => self.bullet(true),
            "buAutoNum" => {
                self.bullet(true);
                let kind = attribute(element, "type").unwrap_or_default();
                let start = attribute(element, "startAt").and_then(|start| start.parse().ok());
                if let Some(paragraph) = &mut self.paragraph {
                    paragraph.numbered = Some((kind, start.unwrap_or(1)));
                }
            }
            "r" | "fld" => {
                self.run = Span::default();
                self.in_run = true;
            }
            "rPr" if self.in_run => {
                let set = |name| attribute(element, name).is_some_and(|value| value != "none");
                self.run.bold = on("b");
                self.run.italic = on("i");
                self.run.underline = set("u");
                self.run.strike = attribute(element, "strike").is_some_and(|v| v != "noStrike");
            }
            "hlinkClick" if self.in_run => {
                let link = attribute(element, "id").and_then(|id| self.links.get(&id));
                let link = link.and_then(|link| link.external.as_deref());
                self.run.link = link.and_then(web_link);
            }
            "t" => self.text = true,
            "br" => {
                self.run = Span::default();
                self.push("\n");
            }
            _ => {}
        }
    }

    fn bullet(&mut self, bullet: bool) {
        if let Some(paragraph) = &mut self.paragraph {
            paragraph.bullet = Some(bullet);
        }
    }

    fn push(&mut self, text: &str) {
        if let Some(paragraph) = &mut self.paragraph {
            paragraph.spans.push(text, &self.run);
        }
    }

    fn end(&mut self, name: &str, writer: &mut Writer) -> Result<(), Stop> {
        match name {
            "t" => self.text = false,
            "r" | "fld" => self.in_run = false,
            "p" => {
                if let Some(paragraph) = self.paragraph.take() {
                    self.finish(paragraph);
                }
            }
            "tc" => {
                if let Some(table) = self.tables.current() {
                    table.end_cell();
                }
            }
            "tbl" => {
                // Collected like the other blocks, because the title may still follow.
                let mut table = Writer::new(writer.alive);
                let added = self.tables.end(&mut table);
                self.blocks.append(&mut table.contents.blocks);
                writer.contents.truncated |= added.is_err();
            }
            "pic" => {
                if let Some(part) = self.image.take() {
                    let (width, height) = self.size;
                    let block = picture(Some(part), width, height, &self.description);
                    self.blocks.push(block);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(&mut self, paragraph: Paragraph) {
        let text = paragraph.spans.finish();
        if let Some(table) = self.tables.current() {
            table.write(text);
            return;
        }
        if text.is_empty() || self.role == Role::Unwanted {
            return;
        }
        let level = paragraph.level;
        if self.role == Role::Title {
            self.titles.push(Block::Heading { level: 1, text });
            return;
        }
        let index = usize::from(level);
        self.counts[index + 1..].fill(None);
        if !paragraph.bullet.unwrap_or(self.role == Role::Body) {
            self.counts[index] = None;
            self.blocks.push(Block::Paragraph { text });
            return;
        }
        let number = paragraph.numbered.map(|(kind, start)| {
            let count = self.counts[index].map_or(start, |count| count.saturating_add(1));
            self.counts[index] = Some(count);
            numbered(count, &kind)
        });
        if number.is_none() {
            self.counts[index] = None;
        }
        self.blocks.push(Block::ListItem {
            level,
            number,
            done: None,
            text,
        });
    }
}

/// `kind` is one of `ST_TextAutonumberScheme`, such as `alphaLcParenR` for `a)`.
fn numbered(value: u32, kind: &str) -> String {
    const NOTATIONS: [(&str, &str); 10] = [
        ("alphaLc", "lowerLetter"),
        ("alphaUc", "upperLetter"),
        ("romanLc", "lowerRoman"),
        ("romanUc", "upperRoman"),
        ("circleNum", "decimalEnclosedCircle"),
        ("ea1Chs", "chineseCounting"),
        ("ea1Cht", "chineseCounting"),
        ("ea1Jpn", "chineseCounting"),
        ("arabicDb", "decimal"),
        ("arabic", "decimal"),
    ];
    let found = NOTATIONS.iter().find(|(start, _)| kind.starts_with(start));
    let text = number(value, found.map_or("decimal", |found| found.1));
    if kind.ends_with("ParenBoth") {
        format!("({text})")
    } else if kind.ends_with("ParenR") {
        format!("{text})")
    } else if kind.ends_with("Period") {
        format!("{text}.")
    } else {
        text
    }
}
