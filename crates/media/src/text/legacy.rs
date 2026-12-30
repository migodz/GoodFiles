//! Office documents from before 2007, which other programs still write. Formats: [MS-DOC] and
//! [MS-PPT].

use super::rtf::ruby_base;
use super::zipped::cut;
use super::{Stop, Text, biff};
use crate::source::Source;
use cfb::CompoundFile;
use gf_contracts::ErrorCode;
use std::collections::HashMap;
use std::io::{Read, Seek};

const LOCKED: &str = "EncryptedPackage";
const LONGEST_STREAM: u64 = 256 << 20;

type Compound<'a> = CompoundFile<Source<'a>>;

/// Whether this is a document of today with a password.
#[expect(dead_code, reason = "the previews need it")]
pub fn is_locked<F: Read + Seek>(file: F) -> bool {
    CompoundFile::open(file).is_ok_and(|compound| compound.is_stream(LOCKED))
}

pub fn read(file: Source, text: &mut Text) -> Result<(), Stop> {
    let mut compound = CompoundFile::open(file).map_err(|_| ErrorCode::Corrupt)?;
    if compound.is_stream(LOCKED) {
        return Err(ErrorCode::PasswordRequired.into());
    }
    if compound.is_stream("WordDocument") {
        return word(&mut compound, text);
    }
    if compound.is_stream("PowerPoint Document") {
        return slides(&mut compound, text);
    }
    // Some programs write both, the second for Excel 95.
    for name in ["Workbook", "Book"] {
        if compound.is_stream(name) {
            let workbook = stream(&mut compound, name, text)?;
            return biff::read(&workbook, text);
        }
    }
    Err(ErrorCode::Unsupported.into())
}

fn stream(compound: &mut Compound, name: &str, text: &mut Text) -> Result<Vec<u8>, Stop> {
    text.go_on()?;
    let (bytes, more) = cut(compound.open_stream(name)?, LONGEST_STREAM)?;
    text.truncated |= more;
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

    let document = stream(compound, "WordDocument", text)?;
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
    let table = stream(compound, table, text)?;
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
    let deleted = deleted(&document, &table)?;
    let mut writer = WordText::default();
    for piece in 0..count {
        let start = u32_at(list, piece * 4)?;
        let length = u32_at(list, piece * 4 + 4)?
            .checked_sub(start)
            .ok_or(ErrorCode::Corrupt)?;
        let place = u32_at(list, (count + 1) * 4 + piece * 8 + 2)?;
        let is_compressed = place & COMPRESSED != 0;
        let (place, length) = match is_compressed {
            true => ((place & !COMPRESSED) / 2, length),
            false => (place, length.saturating_mul(2)),
        };
        part(&document, place, length)?;
        for (start, end) in without(place, place + length, &deleted) {
            let bytes = part(&document, start, end - start)?;
            if is_compressed {
                let (decoded, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes);
                writer.add(decoded.chars(), text)?;
            } else {
                writer.add(utf16(bytes), text)?;
            }
        }
    }
    Ok(text.add(&writer.paragraph)?)
}

/// Where the text lies that was deleted while changes were being recorded, in ascending order.
fn deleted(document: &[u8], table: &[u8]) -> Result<Vec<(usize, usize)>, ErrorCode> {
    const PAGE: usize = 512;
    let list = part(table, u32_at(document, 0xFA)?, u32_at(document, 0xFE)?)?;
    let count = list.len().saturating_sub(4) / 8;
    let mut found = Vec::new();
    for index in 0..count {
        let number = u32_at(list, (count + 1 + index) * 4)? & 0x3F_FFFF;
        // The text can be read without its formatting.
        let Ok(page) = part(document, number * PAGE, PAGE) else {
            continue;
        };
        let runs = usize::from(page[PAGE - 1]);
        for run in 0..runs {
            let (Ok(start), Ok(end)) = (u32_at(page, run * 4), u32_at(page, run * 4 + 4)) else {
                break;
            };
            let place = page
                .get((runs + 1) * 4 + run)
                .map_or(0, |&half| usize::from(half) * 2);
            let changes = page
                .get(place)
                .and_then(|&length| page.get(place + 1..place + 1 + usize::from(length)));
            if place > 0 && start < end && changes.is_some_and(is_deleted) {
                found.push((start, end));
            }
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// Looks through the changes to the format of characters. Each is a number and a value, whose
/// length is a part of the number.
fn is_deleted(mut changes: &[u8]) -> bool {
    const DELETED: u16 = 0x0800;
    while let Ok(change) = u16_at(changes, 0) {
        let length = match change >> 13 {
            0 | 1 => 1,
            2 | 4 | 5 => 2,
            7 => 3,
            3 => 4,
            _ => 1 + changes.get(2).map_or(0, |&length| usize::from(length)),
        };
        if change == DELETED {
            return changes.get(2) == Some(&1);
        }
        changes = changes.get(2 + length..).unwrap_or_default();
    }
    false
}

/// The parts of a range that lie in none of the others.
fn without(start: usize, end: usize, others: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut kept = Vec::new();
    let mut from = start;
    let first = others.partition_point(|other| other.1 <= start);
    for &(start, end_of_other) in others[first..].iter().take_while(|other| other.0 < end) {
        if start > from {
            kept.push((from, start));
        }
        from = from.max(end_of_other);
    }
    if from < end {
        kept.push((from, end));
    }
    kept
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
    instruction: String,
}

impl WordText {
    fn add(&mut self, characters: impl Iterator<Item = char>, text: &mut Text) -> Result<(), Stop> {
        for c in characters {
            match c {
                '\u{13}' => {
                    self.fields.push(true);
                    self.instruction.clear();
                }
                '\u{14}' => {
                    if let Some(field) = self.fields.last_mut() {
                        *field = false;
                    }
                }
                '\u{15}' => {
                    if self.fields.pop() == Some(true) && !self.fields.contains(&true) {
                        let base = ruby_base(&self.instruction).unwrap_or("");
                        self.paragraph.push_str(base);
                    }
                }
                _ if self.fields.contains(&true) => self.instruction.push(c),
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
    const NOTES: u16 = 2;

    let user = stream(compound, "Current User", text)?;
    if u32_at(&user, 12)? == ENCRYPTED {
        return Err(ErrorCode::PasswordRequired.into());
    }
    let document = stream(compound, "PowerPoint Document", text)?;
    let (places, main) = objects(&document, u32_at(&user, 16)?)?;
    let main = places.get(&main).ok_or(ErrorCode::Corrupt)?;
    let main = Record::at(&document, *main)?;
    let object = |record: &Record| {
        let place = places.get(&u32_at(record.contents, 0).ok()?)?;
        Record::at(&document, *place).ok()
    };
    // Notes by the slide to which they belong.
    let mut notes = HashMap::new();
    for list in main.children() {
        if list.kind == LIST_WITH_TEXT && list.instance == NOTES {
            let all = list.children().filter_map(|record| object(&record));
            notes.extend(all.filter_map(|notes| Some((notes.slide()?, notes))));
        }
    }
    let mut number = 0;
    for list in main.children() {
        // Another list holds the text of masters.
        if list.kind != LIST_WITH_TEXT || list.instance != 0 {
            continue;
        }
        let mut shapes = None;
        let mut own_notes = None;
        for record in list.children() {
            if record.kind == SLIDE {
                add_shapes(shapes.take(), text)?;
                add_shapes(own_notes.take(), text)?;
                number += 1;
                text.page(number)?;
                let id = u32_at(record.contents, 12).ok();
                own_notes = id.and_then(|id| notes.remove(&id));
                shapes = object(&record);
            }
            add_atom(&record, text)?;
        }
        add_shapes(shapes, text)?;
        add_shapes(own_notes, text)?;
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

    /// The slide to which notes belong.
    fn slide(&self) -> Option<usize> {
        const ABOUT: u16 = 0x03F1;
        let about = self.children().find(|record| record.kind == ABOUT)?;
        u32_at(about.contents, 0).ok()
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
    // The place of the number of the slide.
    if contents == "*" {
        return Ok(());
    }
    for paragraph in contents.split('\r') {
        text.add(paragraph)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleted_ranges_are_left_out() {
        let deleted = [(0, 5), (10, 20), (30, 40)];
        assert_eq!(without(5, 10, &deleted), [(5, 10)]);
        assert_eq!(without(0, 45, &deleted), [(5, 10), (20, 30), (40, 45)]);
        assert_eq!(without(12, 18, &deleted), []);
        assert_eq!(without(15, 35, &deleted), [(20, 30)]);
        assert_eq!(without(7, 7, &deleted), []);
    }

    #[test]
    fn changes_of_every_length_are_passed_over() {
        assert!(is_deleted(&[0x00, 0x08, 1]));
        assert!(!is_deleted(&[0x00, 0x08, 0]));
        // Bold, a size, a color, and one that gives its length.
        let others = [
            0x35, 0x08, 1, 0x43, 0x4A, 24, 0, 0x70, 0x68, 1, 2, 3, 4, 0x47, 0xCA, 1, 9,
        ];
        assert!(!is_deleted(&others));
        assert!(is_deleted(&[&others[..], &[0x00, 0x08, 1]].concat()));
        assert!(!is_deleted(&[0x47, 0xCA]));
    }
}
