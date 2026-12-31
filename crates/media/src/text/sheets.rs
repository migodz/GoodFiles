//! Workbooks of every version of Excel, and OpenDocument spreadsheets. Cells are read one by
//! one: a sheet with one value in the first and one in the last cell is common and has 17
//! billion cells between them.

use super::look::{Look, write_number, write_time};
use super::office;
use super::zipped::{
    Archive, Link, attribute, characters, check, cut, events, main_part, open_part, part, reopen,
    visit,
};
use super::{Stop, Text};
use calamine::{
    DataRef, Error, OdsError, Reader, Style, XlsError, Xlsb, XlsbError, Xlsx, XlsxError,
};
use gf_contracts::ErrorCode;
use quick_xml::events::Event;
use std::collections::HashMap;

/// The strings of a longer workbook would not fit in memory.
const LARGEST_FILE: u64 = 256 << 20;
/// A part of a workbook that stays in memory, once unpacked.
const LARGEST_KEPT: u64 = 256 << 20;

/// Collects the cells of a row, which becomes a paragraph.
#[derive(Default)]
pub struct Row {
    number: u32,
    pub cells: String,
}

impl Row {
    /// The cells that follow are in this row.
    pub fn begin(&mut self, number: u32, text: &mut Text) -> Result<(), Stop> {
        if number != self.number {
            self.end(text)?;
            self.number = number;
        }
        Ok(())
    }

    /// Cells after more text than a document may have change nothing.
    pub fn write(&mut self, cell: &str) {
        if self.cells.len() <= super::MOST_TEXT {
            self.cells.push_str(cell);
            self.cells.push(' ');
        }
    }

    pub fn end(&mut self, text: &mut Text) -> Result<(), Stop> {
        self.repeat(1, text)
    }

    /// Ends this many equal rows.
    pub fn repeat(&mut self, count: usize, text: &mut Text) -> Result<(), Stop> {
        if !self.cells.is_empty() {
            for _ in 0..count {
                text.add(&self.cells)?;
            }
            self.cells.clear();
        }
        Ok(())
    }
}

/// Rows become paragraphs and sheets pages. What stands beside the cells of a sheet, such as
/// comments, follows them.
pub fn read(mut archive: Archive, text: &mut Text) -> Result<(), Stop> {
    let main = main_part(&mut archive)?.ok_or(ErrorCode::Corrupt)?;
    // The library that reads the cells opens the archive by itself, so this comes first.
    let mut others = text.beside();
    match beside(&mut archive, &main, &mut others) {
        Err(Stop::Full) => {}
        result => result?,
    }
    text.truncated |= others.truncated;
    text.damaged |= others.damaged;
    check_size(&mut archive, LARGEST_KEPT)?;
    let file = reopen(archive)?;
    if file.len() > LARGEST_FILE {
        return Err(ErrorCode::TooLarge.into());
    }
    if main.ends_with(".bin") {
        let mut book = Xlsb::new(file).map_err(|error| stop(Error::Xlsb(error)))?;
        for (number, name) in (1..).zip(book.sheet_names()) {
            text.page(number)?;
            text.add(&name)?;
            if let Ok(mut cells) = book.worksheet_cells_reader(&name) {
                rows(text, || {
                    let cell = cells.next_cell().map_err(|_| Damage::Ends)?;
                    Ok(
                        cell.map(|cell| {
                            (cell.get_position(), cell.get_value().clone(), Look::Date)
                        }),
                    )
                })?;
            }
            add_beside(&others, number, text)?;
        }
        return Ok(());
    }
    let mut book = Xlsx::new(file).map_err(|error| stop(Error::Xlsx(error)))?;
    for (number, name) in (1..).zip(book.sheet_names()) {
        text.page(number)?;
        text.add(&name)?;
        match book.worksheet_cells_reader(&name) {
            Ok(mut cells) => {
                let looks: Vec<Look> = cells.styles().iter().map(look_of).collect();
                rows(text, || match cells.next_cell_with_style_id() {
                    Ok(Some((cell, style))) => {
                        let look = looks.get(style).copied().unwrap_or_default();
                        Ok(Some((cell.get_position(), cell.get_value().clone(), look)))
                    }
                    Ok(None) => Ok(None),
                    Err(XlsxError::Xml(_) | XlsxError::XmlEof(_)) => Err(Damage::Ends),
                    Err(_) => Err(Damage::Cell),
                })?;
            }
            // A chart, which has no cells.
            Err(XlsxError::NotAWorksheet(_)) => {}
            Err(_) => text.damaged = true,
        }
        add_beside(&others, number, text)?;
    }
    Ok(())
}

/// What stands beside the cells of every sheet, each on the page of its sheet.
fn beside(archive: &mut Archive, main: &str, others: &mut Text) -> Result<(), Stop> {
    for (number, sheet) in (1..).zip(sheet_parts(archive, main)?) {
        others.page(number)?;
        if let Err(stop) = office::beside(archive, &sheet, false, others) {
            // Comments that cannot be read do not hide the cells.
            others.damaged_by(stop)?;
        }
    }
    Ok(())
}

/// The library keeps the strings and formats of the whole workbook in memory. A small file can
/// unpack to thousands of times its size. The library also opens parts by itself, so that all of
/// them are checked here.
fn check_size(archive: &mut Archive, limit: u64) -> Result<(), Stop> {
    let kept = ["sharedstrings.", "styles.", "workbook.", "theme"];
    for index in 0..archive.len() {
        let part = archive.by_index_data(index)?;
        check(&part)?;
        let name = part.name()?.to_ascii_lowercase();
        let name = name.rsplit(['/', '\\']).next().unwrap_or("");
        // Unpacking fails when there is more than the file says.
        if part.size() > limit && kept.iter().any(|kept| name.starts_with(kept)) {
            return Err(ErrorCode::TooLarge.into());
        }
    }
    Ok(())
}

/// The XML format of Excel 2003, which business systems export.
pub fn read_flat(xml: &str, text: &mut Text) -> Result<(), Stop> {
    let mut number = 0;
    let mut row = Row::default();
    let mut contents = None;
    let whole = visit(xml, text, |event, text| {
        match event {
            Event::Start(element) => match element.local_name().as_ref() {
                "Worksheet" => {
                    number += 1;
                    text.page(number)?;
                    text.add(&attribute(element, "Name").unwrap_or_default())?;
                }
                "Data" => contents = Some(String::new()),
                _ => {}
            },
            Event::End(element) => match element.local_name().as_ref() {
                "Data" => {
                    let contents = contents.take().unwrap_or_default();
                    // Days have a time that is not shown.
                    row.write(contents.trim_end_matches("T00:00:00.000"));
                }
                "Row" => row.end(text)?,
                _ => {}
            },
            event => {
                if let Some(contents) = &mut contents {
                    characters(event, contents);
                }
            }
        }
        Ok(())
    })?;
    text.damaged |= !whole;
    row.end(text)
}

/// What is wrong in a sheet.
enum Damage {
    /// Nothing can be read after it.
    Ends,
    /// Only one cell.
    Cell,
}

fn look_of(style: &Style) -> Look {
    let Some(format) = &style.number_format else {
        return Look::Plain;
    };
    let number = format
        .format_id
        .and_then(|number| u16::try_from(number).ok());
    // The library has a code for each format of the file, and for most built-in ones.
    match Look::of(&format.format_code) {
        Look::Plain => number.map_or(Look::Plain, Look::built_in),
        look => look,
    }
}

type Cell<'a> = ((u32, u32), DataRef<'a>, Look);

/// Adds the rows of a sheet.
fn rows<'a>(
    text: &mut Text,
    mut next: impl FnMut() -> Result<Option<Cell<'a>>, Damage>,
) -> Result<(), Stop> {
    const MOST_DAMAGED: u32 = 10_000;
    let mut row = Row::default();
    let mut damaged = 0;
    let mut count = 0_u32;
    loop {
        // Sheets can have millions of empty cells, which add nothing.
        count = count.wrapping_add(1);
        if count.is_multiple_of(4096) {
            text.go_on()?;
        }
        match next() {
            Ok(Some(((number, _), cell, look))) => {
                row.begin(number, text)?;
                write_cell(&cell, look, &mut row);
            }
            Ok(None) => return row.end(text),
            Err(damage) => {
                text.damaged = true;
                damaged += 1;
                if matches!(damage, Damage::Ends) || damaged > MOST_DAMAGED {
                    return row.end(text);
                }
            }
        }
    }
}

fn add_beside(others: &Text, page: u32, text: &mut Text) -> Result<(), Stop> {
    let others = others.paragraphs().filter(|(_, on)| *on == page);
    for (paragraph, _) in others {
        text.add(paragraph)?;
    }
    Ok(())
}

/// Parts with the sheets, in the order of their tabs.
fn sheet_parts(archive: &mut Archive, main: &str) -> Result<Vec<String>, Stop> {
    if main.ends_with(".bin") {
        return binary_sheet_parts(archive, main);
    }
    let workbook = part(archive, main)?.ok_or(ErrorCode::Corrupt)?;
    let links = office::links(archive, main)?;
    let links: HashMap<&str, &Link> = links.iter().map(|link| (&*link.id, link)).collect();
    let mut parts = Vec::new();
    events(&workbook, |event| {
        if let Event::Start(element) = event
            && element.local_name().as_ref() == "sheet"
        {
            // `sheetId` is a number of its own; the relationship is `r:id`.
            let id = attribute(element, "id");
            let link = id.and_then(|id| links.get(&*id));
            parts.push(link.map_or_else(String::new, |link| link.target.clone()));
        }
        Ok(())
    })?;
    Ok(parts)
}

/// Records of a part of a binary workbook. Format: [MS-XLSB].
fn records(mut bytes: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let number = move |bytes: &mut &[u8], most: u32| {
        let mut found = 0;
        for place in 0..most {
            let (&byte, rest) = bytes.split_first()?;
            *bytes = rest;
            found |= u32::from(byte & 0x7F) << (7 * place);
            if byte & 0x80 == 0 {
                break;
            }
        }
        Some(found)
    };
    std::iter::from_fn(move || {
        let kind = number(&mut bytes, 2)?;
        let length = number(&mut bytes, 4)?;
        let (contents, rest) = bytes.split_at_checked(length as usize)?;
        bytes = rest;
        Some((kind, contents))
    })
}

/// A string after its length.
fn wide_string(bytes: &[u8]) -> Option<String> {
    let (length, bytes) = bytes.split_first_chunk()?;
    let length = u32::from_le_bytes(*length) as usize;
    let bytes = bytes.get(..length.checked_mul(2)?)?;
    Some(
        encoding_rs::UTF_16LE
            .decode_without_bom_handling(bytes)
            .0
            .into_owned(),
    )
}

fn binary_sheet_parts(archive: &mut Archive, main: &str) -> Result<Vec<String>, Stop> {
    const SHEET: u32 = 156;
    let links = office::links(archive, main)?;
    let workbook = open_part(archive, main)?.ok_or(ErrorCode::Corrupt)?;
    let (workbook, _) = cut(workbook, LARGEST_FILE)?;
    let sheets = records(&workbook).filter(|(kind, _)| *kind == SHEET);
    let part = |(_, sheet): (u32, &[u8])| {
        // Whether it is visible and its number come first.
        let id = sheet.get(8..).and_then(wide_string);
        let link = links.iter().find(|link| Some(&link.id) == id.as_ref());
        link.map_or_else(String::new, |link| link.target.clone())
    };
    Ok(sheets.map(part).collect())
}

/// Comments of a sheet of a binary workbook.
pub fn binary_comments(part: &[u8], text: &mut Text) -> Result<(), Stop> {
    const COMMENT: u32 = 637;
    for (kind, contents) in records(part) {
        if kind == COMMENT {
            // Whether it has formatting comes first.
            let comment = contents.get(1..).and_then(wide_string);
            text.add(&comment.unwrap_or_default())?;
        }
    }
    Ok(())
}

pub fn stop(error: Error) -> Stop {
    match error {
        Error::Xls(XlsError::Password)
        | Error::Xlsx(XlsxError::Password)
        | Error::Xlsb(XlsbError::Password)
        | Error::Ods(OdsError::Password) => ErrorCode::PasswordRequired.into(),
        _ => ErrorCode::Corrupt.into(),
    }
}

fn write_cell(cell: &DataRef, look: Look, row: &mut Row) {
    match cell {
        DataRef::Empty | DataRef::Error(_) => {}
        DataRef::String(value) | DataRef::DateTimeIso(value) | DataRef::DurationIso(value) => {
            row.write(value);
        }
        DataRef::SharedString(value) => row.write(value),
        DataRef::Int(value) => write_number(*value as f64, look, false, row),
        DataRef::Float(value) => {
            // The library knows better than the format what is a time.
            let look = if look.is_time() { Look::Plain } else { look };
            write_number(*value, look, false, row);
        }
        DataRef::Bool(value) => row.write(if *value { "TRUE" } else { "FALSE" }),
        DataRef::DateTime(value) => {
            let look = match value.is_duration() {
                true => Look::Duration,
                false => look.of_time(),
            };
            write_time(value, look, &mut row.cells);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::collect;
    use super::*;

    #[test]
    fn strings_that_unpack_to_very_much_are_not_read() {
        use crate::source::{Source, Trouble};
        use std::io::{BufReader, Read, Write};
        const LENGTH: u32 = 1 << 20;
        let mut archive = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("xl/SharedStrings.xml", options).unwrap();
        archive.write_all(&vec![b' '; LENGTH as usize]).unwrap();
        let honest = archive.finish().unwrap().into_inner();
        // Says that it is short.
        let mut lying = honest.clone();
        let said = LENGTH.to_le_bytes();
        while let Some(at) = lying.windows(4).position(|bytes| bytes == said) {
            lying[at..at + 4].copy_from_slice(&9_u32.to_le_bytes());
        }
        for (name, contents) in [("honest", honest), ("lying", lying)] {
            let path = std::env::temp_dir().join(format!("gf-{name}-{}", std::process::id()));
            std::fs::write(&path, contents).unwrap();
            let file = Source::open(&path, &|| {}, Trouble::default()).unwrap();
            let mut archive = Archive::new(BufReader::new(file)).unwrap();
            std::fs::remove_file(&path).unwrap();
            check_size(&mut archive, u64::from(LENGTH)).unwrap();
            let checked = check_size(&mut archive, u64::from(LENGTH) - 1);
            let mut found = vec![];
            let read = archive.by_index(0).unwrap().read_to_end(&mut found);
            if name == "honest" {
                let Err(Stop::Failed(error)) = checked else {
                    panic!("read");
                };
                assert_eq!(error.code, ErrorCode::TooLarge);
                read.unwrap();
            } else {
                read.unwrap_err();
                assert!(found.len() < 100);
            }
        }
    }

    #[test]
    fn comments_of_a_binary_workbook_are_read() {
        // A record of another kind, and the comment, whose number takes two bytes.
        let part = [
            0x01, 2, 9, 9, 0xFD, 0x04, 9, 0, 2, 0, 0, 0, b'o', 0, b'k', 0,
        ];
        let found = collect(|text| binary_comments(&part, text)).unwrap();
        assert_eq!(found, [("ok".to_owned(), 0)]);
        for end in 0..part.len() {
            collect(|text| binary_comments(&part[..end], text)).unwrap();
        }
    }
}
