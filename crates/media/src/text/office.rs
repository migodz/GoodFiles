//! Word and PowerPoint documents, and what drawings in them and in workbooks say.

use super::zipped::{
    Archive, LONGEST_PART, attribute, characters, cut, events, folder_of, links_of, open_part,
    part, part_for, visit,
};
use super::{Stop, Text};
use gf_contracts::ErrorCode;
use quick_xml::events::Event;
use std::collections::{HashMap, HashSet};

/// Leaves out elements whose contents do not count.
#[derive(Default)]
pub struct Skip(usize);

impl Skip {
    /// Leaves out the element that has just begun.
    pub fn begin(&mut self) {
        self.0 += 1;
    }

    /// Whether the event lies in one of these elements, given by local name, or with the prefix
    /// where the local name alone would mean others as well.
    pub fn covers(&mut self, event: &Event, unwanted: &[&str]) -> bool {
        match event {
            Event::Start(element) => {
                let (name, local) = (element.name(), element.local_name());
                let found = |unwanted: &&str| {
                    AsRef::<str>::as_ref(&local) == *unwanted
                        || AsRef::<str>::as_ref(&name) == *unwanted
                };
                if self.0 > 0 || unwanted.iter().any(found) {
                    self.0 += 1;
                }
            }
            Event::End(_) if self.0 > 0 => {
                self.0 -= 1;
                return true;
            }
            _ => {}
        }
        self.0 > 0
    }
}

/// Paragraphs can lie within others, in text boxes and notes. The inner one is added first.
#[derive(Default)]
struct Open {
    paragraphs: Vec<(String, Option<u32>)>,
}

impl Open {
    fn begin(&mut self) {
        self.paragraphs.push((String::new(), None));
    }

    fn write(&mut self, contents: &str, page: u32) {
        if let Some((paragraph, first)) = self.paragraphs.last_mut() {
            paragraph.push_str(contents);
            // Where the paragraph begins; it may end on a later page.
            first.get_or_insert(page);
        }
    }

    fn end(&mut self, text: &mut Text) -> Result<(), Stop> {
        if let Some((paragraph, page)) = self.paragraphs.pop() {
            let current = text.page;
            text.page = page.unwrap_or(current);
            let added = text.add(&paragraph);
            text.page = current;
            added?;
        }
        Ok(())
    }
}

pub fn word(archive: &mut Archive, main: &str, text: &mut Text) -> Result<(), Stop> {
    let body = part_for(text, archive, main)?.ok_or(ErrorCode::Corrupt)?;
    // Word notes where pages began when it last saved. Without that, nobody knows.
    let paged = body.contains("lastRenderedPageBreak");
    text.page(u32::from(paged))?;
    office_text(&body, text)?;
    drop(body);
    text.page(0)?;
    drawn(archive, main, true, text)?;
    let folder = folder_of(main).to_owned();
    let mut others: Vec<String> = archive
        .file_names()
        .flatten()
        .filter(|name| {
            let name = name.strip_prefix(&folder).unwrap_or("");
            let name = name.trim_start_matches('/');
            ["header", "footer", "footnotes", "endnotes", "comments."]
                .iter()
                .any(|kind| name.starts_with(kind))
                && name.ends_with(".xml")
        })
        .map(|name| name.into_owned())
        .collect();
    others.sort();
    for name in others {
        if let Some(contents) = part_for(text, archive, &name)? {
            office_text(&contents, text)?;
        }
    }
    Ok(())
}

/// Text of the diagrams and charts of a part. Categories and names of the series of a chart
/// are left out without `all`, for a sheet that has them in its cells.
fn drawn(archive: &mut Archive, of: &str, all: bool, text: &mut Text) -> Result<(), Stop> {
    for link in links(archive, of)? {
        let kind = link.kind.rsplit('/').next().unwrap_or("");
        let is_chart = matches!(kind, "chart" | "chartEx");
        if !is_chart && kind != "diagramData" {
            continue;
        }
        let Some(contents) = part_for(text, archive, &link.target)? else {
            continue;
        };
        office_text(&contents, text)?;
        if is_chart && all {
            chart_names(&contents, text)?;
        }
    }
    Ok(())
}

/// Comments and drawings that belong to a slide or a sheet.
pub fn beside(archive: &mut Archive, of: &str, all: bool, text: &mut Text) -> Result<(), Stop> {
    for link in links(archive, of)? {
        let kind = link.kind.rsplit('/').next().unwrap_or("");
        if !matches!(kind, "comments" | "threadedComment" | "drawing") {
            continue;
        }
        if link.target.ends_with(".bin") {
            let part = open_part(archive, &link.target)?.ok_or(ErrorCode::Corrupt)?;
            let (contents, _) = cut(part, LONGEST_PART)?;
            super::sheets::binary_comments(&contents, text)?;
            continue;
        }
        let Some(contents) = part_for(text, archive, &link.target)? else {
            continue;
        };
        match kind {
            "drawing" => {
                office_text(&contents, text)?;
                drawn(archive, &link.target, all, text)?;
            }
            _ if contents.contains("txBody") => office_text(&contents, text)?,
            _ => comments(&contents, text)?,
        }
    }
    drawn(archive, of, all, text)
}

fn comments(xml: &str, text: &mut Text) -> Result<(), Stop> {
    let mut contents = String::new();
    let mut authors: Vec<String> = Vec::new();
    let mut is_copy = false;
    visit(xml, text, |event, text| {
        match event {
            Event::Start(element) => {
                if matches!(element.local_name().as_ref(), "author" | "text") {
                    contents.clear();
                }
                if let Some(author) = attribute(element, "authorId") {
                    let author = author.parse().ok().and_then(|id: usize| authors.get(id));
                    // Comments with answers are in a part of their own.
                    is_copy = author.is_some_and(|author| author.starts_with("tc="));
                }
            }
            Event::End(element) => match element.local_name().as_ref() {
                "author" => authors.push(std::mem::take(&mut contents)),
                "text" if !is_copy => text.add(&std::mem::take(&mut contents))?,
                _ => {}
            },
            event => characters(event, &mut contents),
        }
        Ok(())
    })
    .map(drop)
}

/// Names of the categories and series of a chart.
fn chart_names(xml: &str, text: &mut Text) -> Result<(), Stop> {
    let mut contents = String::new();
    let mut is_name = false;
    // Every series repeats the categories.
    let mut seen = HashSet::new();
    visit(xml, text, |event, text| {
        match event {
            Event::Start(element) => {
                is_name |= element.local_name().as_ref() == "strCache";
                contents.clear();
            }
            Event::End(element) => match element.local_name().as_ref() {
                "strCache" => is_name = false,
                "v" if is_name && !seen.contains(&contents) => {
                    text.add(&contents)?;
                    seen.insert(std::mem::take(&mut contents));
                }
                _ => {}
            },
            event => characters(event, &mut contents),
        }
        Ok(())
    })
    .map(drop)
}

/// Parts with the slides, in the order in which they are shown.
pub fn slide_parts(archive: &mut Archive, main: &str) -> Result<Vec<String>, Stop> {
    let presentation = part(archive, main)?.ok_or(ErrorCode::Corrupt)?;
    let links: HashMap<String, String> = links(archive, main)?
        .into_iter()
        .map(|link| (link.id, link.target))
        .collect();
    let mut order = Vec::new();
    events(&presentation, |event| {
        if let Event::Start(element) = event
            && element.local_name().as_ref() == "sldId"
        {
            // `id` is a number of its own; the relationship is `r:id`.
            let mut attributes = element.html_attributes();
            let link = attributes.with_checks(false).flatten().find(|attribute| {
                let key: &str = attribute.key.as_ref();
                key.ends_with(":id")
            });
            let slide = link.and_then(|link| links.get(AsRef::<str>::as_ref(&link.value)));
            order.extend(slide.cloned());
        }
        Ok(())
    })?;
    Ok(order)
}

pub fn slides(archive: &mut Archive, main: &str, text: &mut Text) -> Result<(), Stop> {
    for (number, slide) in (1..).zip(slide_parts(archive, main)?) {
        text.page(number)?;
        match part_for(text, archive, &slide)? {
            Some(contents) => office_text(&contents, text)?,
            None => text.damaged = true,
        }
        beside(archive, &slide, true, text)?;
        for link in links(archive, &slide)? {
            if link.kind.ends_with("/notesSlide")
                && let Some(contents) = part_for(text, archive, &link.target)?
            {
                office_text(&contents, text)?;
            }
        }
    }
    Ok(())
}

/// Relationships of a part.
pub fn links(archive: &mut Archive, of: &str) -> Result<Vec<super::zipped::Link>, Stop> {
    let folder = folder_of(of);
    let name = of.rsplit('/').next().unwrap_or(of);
    let links = part(archive, &format!("{folder}/_rels/{name}.rels"))?;
    Ok(links.map_or_else(Vec::new, |xml| links_of(&xml, folder)))
}

/// WordprocessingML and DrawingML use the same local names for paragraphs and text.
pub fn office_text(xml: &str, text: &mut Text) -> Result<(), Stop> {
    let mut open = Open::default();
    let mut skip = Skip::default();
    let mut within = false;
    let mut contents = String::new();
    let whole = visit(xml, text, |event, text| {
        // Text that was deleted or moved away, copies of text boxes for old versions, slide
        // numbers, and how characters are read.
        if skip.covers(event, &["del", "moveFrom", "Fallback", "fld", "w:rt"]) {
            return Ok(());
        }
        match event {
            Event::Start(element) => match element.local_name().as_ref() {
                "p" => open.begin(),
                "t" => within = true,
                "tab" | "br" | "cr" => open.write(" ", text.page),
                "noBreakHyphen" => open.write("-", text.page),
                "lastRenderedPageBreak" => {
                    next_page(text)?;
                }
                _ => {}
            },
            Event::End(element) => match element.local_name().as_ref() {
                "p" => open.end(text)?,
                "t" => within = false,
                _ => {}
            },
            event if within => {
                contents.clear();
                characters(event, &mut contents);
                open.write(&contents, text.page);
            }
            _ => {}
        }
        Ok(())
    })?;
    text.damaged |= !whole;
    // What stands before the damage.
    while !open.paragraphs.is_empty() {
        open.end(text)?;
    }
    Ok(())
}

fn next_page(text: &mut Text) -> Result<(), Stop> {
    Ok(text.page(text.page + 1)?)
}
