//! Word and PowerPoint documents, and their OpenDocument counterparts.

use super::zipped::{Archive, attribute, characters, events, folder_of, links_of, part};
use super::{Stop, Text};
use gf_contracts::ErrorCode;
use quick_xml::events::Event;
use std::collections::{HashMap, HashSet};

/// Paragraphs can lie within others, in text boxes and notes. The inner one is added first.
#[derive(Default)]
struct Open {
    paragraphs: Vec<(String, Option<u32>)>,
    /// Elements that are open below one whose contents do not count.
    skipped: usize,
}

impl Open {
    /// Whether the event lies in contents that do not count.
    fn skips(&mut self, event: &Event, unwanted: &[&str]) -> bool {
        match event {
            Event::Start(element) => {
                let name = element.local_name();
                if self.skipped > 0 || unwanted.contains(&name.as_ref()) {
                    self.skipped += 1;
                }
            }
            Event::End(_) if self.skipped > 0 => {
                self.skipped -= 1;
                return true;
            }
            _ => {}
        }
        self.skipped > 0
    }

    fn begin(&mut self) {
        self.paragraphs.push((String::new(), None));
    }

    fn space(&mut self) {
        if let Some((paragraph, _)) = self.paragraphs.last_mut() {
            paragraph.push(' ');
        }
    }

    fn write(&mut self, event: &Event, page: u32) {
        if let Some((paragraph, first)) = self.paragraphs.last_mut() {
            characters(event, paragraph);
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
    let body = part(archive, main)?.ok_or(ErrorCode::Corrupt)?;
    // Word notes where pages began when it last saved. Without that, nobody knows.
    let paged = body.contains("lastRenderedPageBreak");
    text.page(u32::from(paged));
    office_text(&body, text)?;
    drop(body);
    text.page(0);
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
        if let Some(contents) = part(archive, &name)? {
            office_text(&contents, text)?;
        }
    }
    Ok(())
}

pub fn slides(archive: &mut Archive, main: &str, text: &mut Text) -> Result<(), Stop> {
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
            order.extend(link.and_then(|link| links.get(AsRef::<str>::as_ref(&link.value))));
        }
        Ok(())
    })?;
    for (number, slide) in (1..).zip(order) {
        text.page(number);
        if let Some(contents) = part(archive, slide)? {
            office_text(&contents, text)?;
        }
        for link in self::links(archive, slide)? {
            if link.kind.ends_with("/notesSlide")
                && let Some(contents) = part(archive, &link.target)?
            {
                office_text(&contents, text)?;
            }
        }
    }
    Ok(())
}

fn links(archive: &mut Archive, of: &str) -> Result<Vec<super::zipped::Link>, Stop> {
    let folder = folder_of(of);
    let name = of.rsplit('/').next().unwrap_or(of);
    let links = part(archive, &format!("{folder}/_rels/{name}.rels"))?;
    Ok(links.map_or_else(Vec::new, |xml| links_of(&xml, folder)))
}

/// WordprocessingML and DrawingML use the same local names for paragraphs and text.
fn office_text(xml: &str, text: &mut Text) -> Result<(), Stop> {
    let mut open = Open::default();
    let mut within = false;
    events(xml, |event| {
        // Text that was moved away, copies of text boxes for old versions, slide numbers.
        if open.skips(event, &["moveFrom", "Fallback", "fld"]) {
            return Ok(());
        }
        match event {
            Event::Start(element) => match element.local_name().as_ref() {
                "p" => open.begin(),
                "t" => within = true,
                "tab" | "br" | "cr" => open.space(),
                "lastRenderedPageBreak" => {
                    next_page(text);
                }
                _ => {}
            },
            Event::End(element) => match element.local_name().as_ref() {
                "p" => open.end(text)?,
                "t" => within = false,
                _ => {}
            },
            event if within => open.write(event, text.page),
            _ => {}
        }
        Ok(())
    })
}

/// `slides` says that pages are the drawing pages of a presentation.
pub fn open_document(xml: &str, slides: bool, text: &mut Text) -> Result<(), Stop> {
    // Says that the program noted where pages began when it saved. Without that, nobody knows.
    let paged = !slides && xml.contains("use-soft-page-breaks=\"true\"");
    text.page(u32::from(paged));
    let mut open = Open::default();
    let mut style = None;
    // Styles whose paragraphs or tables begin a page.
    let mut breaks = HashSet::new();
    // Whether the page has a paragraph. A table and its first paragraph can both ask for one.
    let mut begun = false;
    events(xml, |event| {
        if open.skips(event, &["tracked-changes", "page-number"]) {
            return Ok(());
        }
        match event {
            Event::Start(element) => {
                match element.name().as_ref() {
                    "style:style" => {
                        style = attribute(element, "name");
                        if attribute(element, "master-page-name").is_some_and(|n| !n.is_empty()) {
                            breaks.extend(style.clone());
                        }
                    }
                    "style:paragraph-properties" | "style:table-properties"
                        if attribute(element, "break-before").as_deref() == Some("page") =>
                    {
                        breaks.extend(style.clone());
                    }
                    "text:p" | "text:h" | "table:table"
                        if paged
                            && begun
                            && attribute(element, "style-name")
                                .is_some_and(|name| breaks.contains(&name)) =>
                    {
                        next_page(text);
                        begun = false;
                    }
                    "text:soft-page-break" if paged => {
                        next_page(text);
                        begun = !open.paragraphs.is_empty();
                    }
                    "draw:page" if slides => next_page(text),
                    "text:s" | "text:tab" | "text:line-break" => open.space(),
                    _ => {}
                }
                if matches!(element.name().as_ref(), "text:p" | "text:h") {
                    begun = true;
                    open.begin();
                }
            }
            Event::End(element) => {
                if matches!(element.name().as_ref(), "text:p" | "text:h") {
                    open.end(text)?;
                }
            }
            event => open.write(event, text.page),
        }
        Ok(())
    })
}

fn next_page(text: &mut Text) {
    text.page(text.page + 1);
}
