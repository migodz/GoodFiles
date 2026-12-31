//! What documents say about themselves.

use super::sheets::count_sheets;
use crate::source::Source;
use crate::text::Stop;
use crate::text::zipped::{
    Archive, Book, Container, attribute, characters, events, identify, part,
};
use cfb::CompoundFile;
use gf_contracts::media::{Property, PropertyKey, PropertyValue};
use quick_xml::events::Event;
use std::io::Read;

const LONGEST_TEXT: usize = 500;

/// Properties in the order in which they are shown, each once.
#[derive(Default)]
pub struct Facts(Vec<Property>);

impl Facts {
    pub fn text(&mut self, key: PropertyKey, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            let text = text.chars().take(LONGEST_TEXT).collect();
            self.add(key, PropertyValue::Text(text));
        }
    }

    /// Programs write 0 for what they did not count.
    pub fn count(&mut self, key: PropertyKey, count: u32) {
        if count > 0 {
            self.add(key, PropertyValue::Number(count.into()));
        }
    }

    fn add(&mut self, key: PropertyKey, value: PropertyValue) {
        if !self.0.iter().any(|known| known.key == key) {
            self.0.push(Property { key, value });
        }
    }

    pub fn finish(self) -> Vec<Property> {
        self.0
    }
}

/// Calls `found` with the local name of every element and its text.
fn elements(xml: &str, mut found: impl FnMut(&str, &str)) -> Result<(), Stop> {
    let mut text = String::new();
    events(xml, |event| {
        match event {
            Event::Start(_) => text.clear(),
            Event::End(element) => {
                found(element.local_name().as_ref(), &text);
                text.clear();
            }
            event if text.len() < LONGEST_TEXT * 4 => characters(event, &mut text),
            _ => {}
        }
        Ok(())
    })
}

pub fn of_archive(archive: &mut Archive, facts: &mut Facts) -> Result<(), Stop> {
    match identify(archive)? {
        Container::Word(_) => office(archive, facts),
        Container::Slides(_) => office(archive, facts),
        Container::Workbook => {
            office(archive, facts)?;
            let workbook = part(archive, "xl/workbook.xml")?.unwrap_or_default();
            let mut sheets = 0;
            events(&workbook, |event| {
                if let Event::Start(element) = event {
                    sheets += u32::from(element.local_name().as_ref() == "sheet");
                }
                Ok(())
            })?;
            facts.count(PropertyKey::Sheets, sheets);
            Ok(())
        }
        Container::OpenText => open(archive, PropertyKey::Pages, facts),
        Container::OpenSlides => open(archive, PropertyKey::Slides, facts),
        Container::OpenWorkbook => open(archive, PropertyKey::Sheets, facts),
        Container::Book => {
            let book = Book::open(archive)?;
            let package = part(archive, &book.package)?.unwrap_or_default();
            elements(&package, |name, text| match name {
                "title" => facts.text(PropertyKey::Title, text),
                "creator" => facts.text(PropertyKey::Author, text),
                _ => {}
            })
        }
        Container::Other => Ok(()),
    }
}

fn office(archive: &mut Archive, facts: &mut Facts) -> Result<(), Stop> {
    let core = part(archive, "docProps/core.xml")?.unwrap_or_default();
    elements(&core, |name, text| match name {
        "title" => facts.text(PropertyKey::Title, text),
        "creator" => facts.text(PropertyKey::Author, text),
        _ => {}
    })?;
    let program = part(archive, "docProps/app.xml")?.unwrap_or_default();
    elements(&program, |name, text| {
        let count = text.trim().parse().unwrap_or(0);
        match name {
            "Pages" => facts.count(PropertyKey::Pages, count),
            "Slides" => facts.count(PropertyKey::Slides, count),
            "Words" => facts.count(PropertyKey::Words, count),
            _ => {}
        }
    })
}

fn open(archive: &mut Archive, pages: PropertyKey, facts: &mut Facts) -> Result<(), Stop> {
    let meta = part(archive, "meta.xml")?.unwrap_or_default();
    // The one who began the document, before the one who changed it last.
    let mut last = String::new();
    elements(&meta, |name, text| match name {
        "title" => facts.text(PropertyKey::Title, text),
        "initial-creator" => facts.text(PropertyKey::Author, text),
        "creator" => text.clone_into(&mut last),
        _ => {}
    })?;
    facts.text(PropertyKey::Author, &last);
    events(&meta, |event| {
        if let Event::Start(element) = event
            && element.local_name().as_ref() == "document-statistic"
        {
            let count = |name| attribute(element, name)?.parse::<u32>().ok();
            let name = match pages {
                PropertyKey::Sheets => "table-count",
                _ => "page-count",
            };
            facts.count(pages, count(name).unwrap_or(0));
            facts.count(PropertyKey::Words, count("word-count").unwrap_or(0));
        }
        Ok(())
    })?;
    if pages == PropertyKey::Slides {
        // Programs do not count slides there.
        let contents = part(archive, "content.xml")?.unwrap_or_default();
        let slides = contents.matches("<draw:page ").count();
        facts.count(pages, u32::try_from(slides).unwrap_or(0));
    }
    Ok(())
}

/// Office documents from before 2007. Format: [MS-OLEPS].
pub fn of_old(file: Source, facts: &mut Facts) -> Result<(), Stop> {
    const LONGEST: u64 = 1 << 20;
    let mut compound = CompoundFile::open(file)?;
    let sheets = count_sheets(&mut compound);
    let mut stream = |name: &str| {
        let mut bytes = Vec::new();
        let read = compound
            .open_stream(name)
            .and_then(|stream| stream.take(LONGEST).read_to_end(&mut bytes));
        read.map(|_| bytes).unwrap_or_default()
    };
    let summary = stream("\u{5}SummaryInformation");
    if let Some(set) = Set::read(&summary) {
        for (key, number) in [(PropertyKey::Title, 2), (PropertyKey::Author, 4)] {
            facts.text(key, &set.text(number).unwrap_or_default());
        }
        for (key, number) in [(PropertyKey::Pages, 14), (PropertyKey::Words, 15)] {
            facts.count(key, set.number(number).unwrap_or(0));
        }
    }
    if let Some(set) = Set::read(&stream("\u{5}DocumentSummaryInformation")) {
        facts.count(PropertyKey::Slides, set.number(7).unwrap_or(0));
    }
    facts.count(PropertyKey::Sheets, sheets.unwrap_or(0));
    Ok(())
}

/// The first set of properties in a stream.
struct Set<'a>(&'a [u8]);

impl<'a> Set<'a> {
    fn read(stream: &'a [u8]) -> Option<Self> {
        let start = u32_at(stream, 44)? as usize;
        Some(Self(stream.get(start..)?))
    }

    /// Kind and contents of a property.
    fn find(&self, wanted: u32) -> Option<(u32, &'a [u8])> {
        let count = u32_at(self.0, 4)?.min(1000) as usize;
        let place = (0..count).find_map(|index| {
            let entry = 8 + index * 8;
            (u32_at(self.0, entry)? == wanted).then(|| u32_at(self.0, entry + 4))?
        })?;
        let value = self.0.get(place as usize..)?;
        Some((u32_at(value, 0)? & 0xFFFF, value.get(4..)?))
    }

    fn number(&self, wanted: u32) -> Option<u32> {
        const SHORT: u32 = 2;
        const LONG: u32 = 3;
        match self.find(wanted)? {
            (LONG, value) => u32_at(value, 0),
            (SHORT, value) => Some(u16::from_le_bytes(*value.first_chunk()?).into()),
            _ => None,
        }
    }

    fn text(&self, wanted: u32) -> Option<String> {
        const NARROW: u32 = 30;
        const WIDE: u32 = 31;
        const ENCODING: u32 = 1;
        let (kind, value) = self.find(wanted)?;
        let length = u32_at(value, 0)? as usize;
        let text = value.get(4..)?;
        let decoded = match kind {
            NARROW => {
                let text = text.get(..length)?;
                let page = self.find(ENCODING).and_then(|(_, page)| page.first_chunk());
                let page = page.map_or(1252, |page| u16::from_le_bytes(*page));
                let encoding = crate::text::rtf::code_page(page.into());
                let encoding = encoding.unwrap_or(encoding_rs::WINDOWS_1252);
                encoding.decode_without_bom_handling(text).0.into_owned()
            }
            WIDE => {
                let text = text.get(..length.checked_mul(2)?)?;
                encoding_rs::UTF_16LE
                    .decode_without_bom_handling(text)
                    .0
                    .into_owned()
            }
            _ => return None,
        };
        Some(decoded.trim_end_matches('\0').to_owned())
    }
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}
