//! Office documents from before 2007, which other programs still write. Formats: [MS-DOC] and
//! [MS-PPT].

use super::{Stop, Text, sheets};
use crate::source::Source;
use cfb::CompoundFile;
use gf_contracts::ErrorCode;
use std::collections::HashMap;
use std::io::{Read, Seek};

const LONGEST_STREAM: u64 = 256 << 20;

type Compound<'a> = CompoundFile<Source<'a>>;

pub fn read(file: Source, text: &mut Text) -> Result<(), Stop> {
    let mut compound = CompoundFile::open(file).map_err(|_| ErrorCode::Corrupt)?;
    // A document of today with a password.
    if compound.is_stream("EncryptedPackage") {
        return Err(ErrorCode::PasswordRequired.into());
    }
    if compound.is_stream("WordDocument") {
        return word(&mut compound, text);
    }
    if compound.is_stream("PowerPoint Document") {
        return slides(&mut compound, text);
    }
    if compound.is_stream("Workbook") || compound.is_stream("Book") {
        let mut file = compound.into_inner();
        file.rewind()?;
        return sheets::read(file, text);
    }
    Err(ErrorCode::Unsupported.into())
}

fn stream(compound: &mut Compound, name: &str) -> Result<Vec<u8>, Stop> {
    let mut bytes = Vec::new();
    let stream = compound.open_stream(name)?;
    stream.take(LONGEST_STREAM).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, ErrorCode> {
    let found = bytes.get(at..).and_then(|rest| rest.first_chunk());
    found
        .map(|&found| u16::from_le_bytes(found))
        .ok_or(ErrorCode::Corrupt)
}

fn u32_at(bytes: &[u8], at: usize) -> Result<usize, ErrorCode> {
    let found = bytes.get(at..).and_then(|rest| rest.first_chunk());
    found
        .map(|&found| u32::from_le_bytes(found) as usize)
        .ok_or(ErrorCode::Corrupt)
}

fn part(bytes: &[u8], at: usize, length: usize) -> Result<&[u8], ErrorCode> {
    let end = at.checked_add(length).ok_or(ErrorCode::Corrupt)?;
    bytes.get(at..end).ok_or(ErrorCode::Corrupt)
}

/// The text lies in pieces, listed in the piece table of the table stream.
fn word(compound: &mut Compound, text: &mut Text) -> Result<(), Stop> {
    const FIRST_VERSION: u16 = 0x00C1; // Word 97
    const ENCRYPTED: u16 = 0x0100;
    const SECOND_TABLE: u16 = 0x0200;
    const COMPRESSED: usize = 1 << 30;

    let document = stream(compound, "WordDocument")?;
    let flags = u16_at(&document, 0x0A)?;
    if flags & ENCRYPTED != 0 {
        return Err(ErrorCode::PasswordRequired.into());
    }
    if u16_at(&document, 2)? < FIRST_VERSION {
        return Err(ErrorCode::Unsupported.into());
    }
    let table = match flags & SECOND_TABLE {
        0 => "0Table",
        _ => "1Table",
    };
    let table = stream(compound, table)?;
    let mut list = part(
        &table,
        u32_at(&document, 0x01A2)?,
        u32_at(&document, 0x01A6)?,
    )?;
    // Formatting before the table.
    while list.first() == Some(&1) {
        let length = usize::from(u16_at(list, 1)?);
        list = list.get(3 + length..).ok_or(ErrorCode::Corrupt)?;
    }
    if list.first() != Some(&2) {
        return Err(ErrorCode::Corrupt.into());
    }
    let list = part(list, 5, u32_at(list, 1)?)?;
    let count = list.len().saturating_sub(4) / 12;
    let mut writer = WordText::default();
    for piece in 0..count {
        let start = u32_at(list, piece * 4)?;
        let length = u32_at(list, piece * 4 + 4)?
            .checked_sub(start)
            .ok_or(ErrorCode::Corrupt)?;
        let place = u32_at(list, (count + 1) * 4 + piece * 8 + 2)?;
        if place & COMPRESSED != 0 {
            let bytes = part(&document, (place & !COMPRESSED) / 2, length)?;
            let (decoded, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes);
            writer.add(decoded.chars(), text)?;
        } else {
            let bytes = part(&document, place, length.saturating_mul(2))?;
            writer.add(utf16(bytes), text)?;
        }
    }
    Ok(text.add(&writer.paragraph)?)
}

fn utf16(bytes: &[u8]) -> impl Iterator<Item = char> {
    let units = bytes.as_chunks().0.iter();
    char::decode_utf16(units.map(|&unit| u16::from_le_bytes(unit)))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
}

#[derive(Default)]
struct WordText {
    paragraph: String,
    /// For each open field, whether its instruction is being read, such as `HYPERLINK "…"`.
    fields: Vec<bool>,
}

impl WordText {
    fn add(&mut self, characters: impl Iterator<Item = char>, text: &mut Text) -> Result<(), Stop> {
        for c in characters {
            match c {
                '\u{13}' => self.fields.push(true),
                '\u{14}' => {
                    if let Some(field) = self.fields.last_mut() {
                        *field = false;
                    }
                }
                '\u{15}' => {
                    self.fields.pop();
                }
                _ if self.fields.contains(&true) => {}
                // End of a paragraph or page, or of a cell.
                '\r' | '\u{0C}' | '\u{07}' => {
                    text.add(&self.paragraph)?;
                    self.paragraph.clear();
                }
                // Places of pictures and notes.
                '\u{01}'..='\u{08}' => {}
                // Hyphens with a special role.
                '\u{1E}' => self.paragraph.push('-'),
                '\u{1F}' => {}
                _ => self.paragraph.push(c),
            }
        }
        Ok(())
    }
}

/// A presentation is a tree of records. Saving adds changed ones at the end, so the valid
/// ones are found through lists of where each object lies.
fn slides(compound: &mut Compound, text: &mut Text) -> Result<(), Stop> {
    const ENCRYPTED: usize = 0xF3D1_C4DF;
    const LIST_WITH_TEXT: u16 = 0x0FF0;
    const SLIDE: u16 = 0x03F3;

    let user = stream(compound, "Current User")?;
    if u32_at(&user, 12)? == ENCRYPTED {
        return Err(ErrorCode::PasswordRequired.into());
    }
    let document = stream(compound, "PowerPoint Document")?;
    let (places, main) = objects(&document, u32_at(&user, 16)?)?;
    let main = places.get(&main).ok_or(ErrorCode::Corrupt)?;
    let main = Record::at(&document, *main)?;
    let mut number = 0;
    for list in main.children() {
        // The other lists hold the text of masters and notes.
        if list.kind != LIST_WITH_TEXT || list.instance != 0 {
            continue;
        }
        let mut shapes = None;
        for record in list.children() {
            if record.kind == SLIDE {
                add_shapes(shapes.take(), text)?;
                number += 1;
                text.page(number);
                let slide = places.get(&u32_at(record.contents, 0)?);
                shapes = slide.and_then(|&place| Record::at(&document, place).ok());
            }
            add_atom(&record, text)?;
        }
        add_shapes(shapes, text)?;
    }
    Ok(())
}

/// Places of all objects by number, and the number of the document itself.
fn objects(document: &[u8], mut edit: usize) -> Result<(HashMap<usize, usize>, usize), ErrorCode> {
    let mut places = HashMap::new();
    let mut main = None;
    // From the last change to the first; each lies before the one that follows it.
    loop {
        let change = Record::at(document, edit)?.contents;
        main.get_or_insert(u32_at(change, 16)?);
        let mut list = Record::at(document, u32_at(change, 12)?)?.contents;
        while !list.is_empty() {
            let head = u32_at(list, 0)?;
            let (first, count) = (head & 0xF_FFFF, head >> 20);
            for index in 0..count {
                let place = u32_at(list, 4 + index * 4)?;
                places.entry(first + index).or_insert(place);
            }
            list = list.get(4 + count * 4..).ok_or(ErrorCode::Corrupt)?;
        }
        let previous = u32_at(change, 8)?;
        if previous == 0 {
            return Ok((places, main.unwrap_or(0)));
        }
        if previous >= edit {
            return Err(ErrorCode::Corrupt);
        }
        edit = previous;
    }
}

struct Record<'a> {
    kind: u16,
    instance: u16,
    container: bool,
    contents: &'a [u8],
}

impl<'a> Record<'a> {
    fn at(bytes: &'a [u8], at: usize) -> Result<Self, ErrorCode> {
        let head = u16_at(bytes, at)?;
        Ok(Self {
            kind: u16_at(bytes, at + 2)?,
            instance: head >> 4,
            container: head & 0xF == 0xF,
            contents: part(bytes, at + 8, u32_at(bytes, at + 4)?)?,
        })
    }

    fn children(&self) -> impl Iterator<Item = Record<'a>> + use<'a> {
        let mut rest = if self.container { self.contents } else { &[] };
        std::iter::from_fn(move || {
            let record = Record::at(rest, 0).ok()?;
            rest = &rest[8 + record.contents.len()..];
            Some(record)
        })
    }
}

/// Text of the shapes that the outline does not hold.
fn add_shapes(slide: Option<Record>, text: &mut Text) -> Result<(), Stop> {
    let mut open: Vec<Record> = slide.into_iter().collect();
    while let Some(record) = open.pop() {
        add_atom(&record, text)?;
        let from = open.len();
        open.extend(record.children());
        open[from..].reverse();
    }
    Ok(())
}

fn add_atom(record: &Record, text: &mut Text) -> Result<(), Stop> {
    const WIDE: u16 = 0x0FA0;
    const NARROW: u16 = 0x0FA8;
    let contents: String = match record.kind {
        WIDE => utf16(record.contents).collect(),
        NARROW => record
            .contents
            .iter()
            .map(|&byte| char::from(byte))
            .collect(),
        _ => return Ok(()),
    };
    for paragraph in contents.split('\r') {
        text.add(paragraph)?;
    }
    Ok(())
}
