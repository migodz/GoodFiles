//! Workbooks of Excel 95 to 2003, a sequence of records. Format: [MS-XLS]. The cells go
//! directly into the text, so that a sheet with few cells far apart needs no more memory than
//! others.

use super::look::{Look, write_number};
use super::sheets::Row;
use super::{Stop, Text, rtf};
use encoding_rs::Encoding;
use gf_contracts::ErrorCode;

/// Kinds of records.
mod kind {
    pub const FORMULA: u16 = 0x0006;
    pub const END: u16 = 0x000A;
    pub const NOTE: u16 = 0x001C;
    pub const EPOCH: u16 = 0x0022;
    pub const ENCRYPTED: u16 = 0x002F;
    pub const CONTINUED: u16 = 0x003C;
    pub const CODE_PAGE: u16 = 0x0042;
    pub const SHEET: u16 = 0x0085;
    pub const SMALL_NUMBERS: u16 = 0x00BD;
    pub const RICH_LABEL: u16 = 0x00D6;
    pub const STYLE: u16 = 0x00E0;
    pub const STRINGS: u16 = 0x00FC;
    pub const SHARED_LABEL: u16 = 0x00FD;
    /// Text of a comment or of a text box.
    pub const DRAWN_TEXT: u16 = 0x01B6;
    pub const NUMBER: u16 = 0x0203;
    pub const LABEL: u16 = 0x0204;
    pub const TRUTH: u16 = 0x0205;
    /// Follows the formula that gives it.
    pub const RESULT: u16 = 0x0207;
    pub const SMALL_NUMBER: u16 = 0x027E;
    pub const FORMAT: u16 = 0x041E;
    pub const BEGIN: u16 = 0x0809;
    /// Titles and names in a chart.
    pub const CHART_TEXT: u16 = 0x100D;
}

/// Fails with `corrupt` where a record is shorter than it must be.
#[derive(Clone, Copy)]
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], ErrorCode> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or(ErrorCode::Corrupt)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ErrorCode> {
        let (taken, rest) = self.0.split_first_chunk().ok_or(ErrorCode::Corrupt)?;
        self.0 = rest;
        Ok(*taken)
    }

    fn u8(&mut self) -> Result<u8, ErrorCode> {
        Ok(u8::from_le_bytes(self.array()?))
    }

    fn u16(&mut self) -> Result<u16, ErrorCode> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, ErrorCode> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    /// The next record. `None` at the end.
    fn record(&mut self) -> Result<Option<(u16, Bytes<'a>)>, ErrorCode> {
        // Files may be filled up with zeros.
        if self.0.len() < 4 {
            return Ok(None);
        }
        let kind = self.u16()?;
        let length = self.u16()?;
        Ok(Some((kind, Bytes(self.take(length.into())?))))
    }

    /// The parts in which a long record goes on.
    fn continued(&mut self) -> Vec<Bytes<'a>> {
        let mut parts = Vec::new();
        loop {
            let mut next = *self;
            match next.record() {
                Ok(Some((kind::CONTINUED, part))) => parts.push(part),
                _ => return parts,
            }
            *self = next;
        }
    }
}

/// Characters of one or two bytes each. Those of one byte are the first of Unicode, or in Excel
/// 95 those of an old encoding.
fn characters(bytes: &[u8], wide: bool, old: Option<&'static Encoding>, to: &mut String) {
    if wide {
        let units = bytes
            .as_chunks()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit));
        let decoded = char::decode_utf16(units);
        to.extend(decoded.map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
    } else if let Some(old) = old {
        to.push_str(&old.decode_without_bom_handling(bytes).0);
    } else {
        to.extend(bytes.iter().map(|&byte| char::from(byte)));
    }
}

/// A long record in parts. Where a string goes on in the next part, that part says again how
/// wide its characters are.
struct Parts<'a> {
    now: Bytes<'a>,
    rest: std::vec::IntoIter<Bytes<'a>>,
}

impl<'a> Parts<'a> {
    fn new(first: Bytes<'a>, rest: Vec<Bytes<'a>>) -> Self {
        Self {
            now: first,
            rest: rest.into_iter(),
        }
    }

    /// The part in which something begins, which is never at the very end of one.
    fn here(&mut self) -> Result<&mut Bytes<'a>, ErrorCode> {
        while self.now.0.is_empty() {
            self.now = self.rest.next().ok_or(ErrorCode::Corrupt)?;
        }
        Ok(&mut self.now)
    }

    fn skip(&mut self, mut count: usize) -> Result<(), ErrorCode> {
        while count > 0 {
            let here = self.here()?;
            let some = count.min(here.0.len());
            here.take(some)?;
            count -= some;
        }
        Ok(())
    }

    fn string(&mut self, mut count: usize, mut wide: bool) -> Result<String, ErrorCode> {
        // Decoded at the end, because a character of two units may be divided.
        let mut units: Vec<u16> = Vec::new();
        while count > 0 {
            if self.now.0.is_empty() {
                wide = self.here()?.u8()? & 1 != 0;
            }
            let size = 1 + usize::from(wide);
            let some = count.min(self.now.0.len() / size);
            if some == 0 {
                return Err(ErrorCode::Corrupt);
            }
            let bytes = self.now.take(some * size)?;
            if wide {
                let pairs = bytes.as_chunks().0.iter();
                units.extend(pairs.map(|unit| u16::from_le_bytes(*unit)));
            } else {
                units.extend(bytes.iter().map(|&byte| u16::from(byte)));
            }
            count -= some;
        }
        Ok(String::from_utf16_lossy(&units))
    }

    /// An entry of the list of strings, without its formatting and without how it is read.
    fn entry(&mut self) -> Result<String, ErrorCode> {
        let here = self.here()?;
        let count = here.u16()?;
        let flags = here.u8()?;
        let runs = if flags & 8 != 0 { here.u16()? } else { 0 };
        let reading = if flags & 4 != 0 { here.u32()? } else { 0 };
        let found = self.string(count.into(), flags & 1 != 0)?;
        self.skip(usize::from(runs) * 4 + reading as usize)?;
        Ok(found)
    }
}

#[derive(Default)]
struct Book {
    /// Encoding of the strings of Excel 95.
    old: Option<&'static Encoding>,
    from_1904: bool,
    formats: Vec<(u16, Look)>,
    /// Number of the format of each style.
    styles: Vec<u16>,
    looks: Vec<Look>,
    strings: Vec<String>,
    /// Place and name.
    sheets: Vec<(usize, String)>,
}

pub fn read(stream: &[u8], text: &mut Text) -> Result<(), Stop> {
    let book = Book::read(stream, text)?;
    for (number, (place, name)) in (1..).zip(&book.sheets) {
        text.page(number)?;
        text.add(name)?;
        let records = stream.get(*place..).unwrap_or_default();
        text.damaged |= records.is_empty();
        // The other sheets are still worth finding.
        if let Err(failed) = book.sheet(Bytes(records), text) {
            text.damaged_by(failed)?;
        }
    }
    Ok(())
}

impl Book {
    fn read(stream: &[u8], text: &mut Text) -> Result<Self, Stop> {
        const EXCEL_97: u16 = 0x0600;
        let mut book = Self::default();
        let mut records = Bytes(stream);
        while let Some((kind, mut record)) = records.record()? {
            match kind {
                kind::BEGIN if record.u16()? != EXCEL_97 => {
                    book.old = Some(encoding_rs::WINDOWS_1252);
                }
                kind::ENCRYPTED => return Err(ErrorCode::PasswordRequired.into()),
                kind::CODE_PAGE if book.old.is_some() => {
                    let page = rtf::code_page(record.u16()?.into());
                    book.old = page.or(book.old);
                }
                kind::EPOCH => book.from_1904 = record.u16()? == 1,
                kind::FORMAT => {
                    let number = record.u16()?;
                    let length = match book.old {
                        Some(_) => record.u8()?.into(),
                        None => record.u16()?,
                    };
                    let code = book.string(&mut record, length.into())?;
                    book.formats.push((number, Look::of(&code)));
                }
                kind::STYLE => {
                    record.u16()?;
                    book.styles.push(record.u16()?);
                }
                kind::SHEET => {
                    let place = record.u32()?;
                    record.u16()?;
                    let length = record.u8()?;
                    let name = book.string(&mut record, length.into())?;
                    book.sheets.push((place as usize, name));
                }
                kind::STRINGS => {
                    record.u32()?;
                    let count = record.u32()?;
                    let mut parts = Parts::new(record, records.continued());
                    for index in 0..count {
                        // Some programs count wrongly.
                        let Ok(entry) = parts.entry() else {
                            break;
                        };
                        book.strings.push(entry);
                        if index % 4096 == 0 {
                            text.go_on()?;
                        }
                    }
                }
                kind::END => break,
                _ => {}
            }
        }
        let look = |style: &u16| {
            let own = book.formats.iter().find(|(number, _)| number == style);
            own.map_or_else(|| Look::built_in(*style), |(_, look)| *look)
        };
        book.looks = book.styles.iter().map(look).collect();
        Ok(book)
    }

    /// Characters whose number is known, with the byte before them that Excel 97 writes.
    fn string(&self, record: &mut Bytes, count: usize) -> Result<String, ErrorCode> {
        let wide = self.old.is_none() && record.u8()? & 1 != 0;
        let bytes = record.take(count * (1 + usize::from(wide)))?;
        let mut found = String::new();
        characters(bytes, wide, self.old, &mut found);
        Ok(found)
    }

    fn sheet(&self, mut records: Bytes, text: &mut Text) -> Result<(), Stop> {
        let mut row = Row::default();
        // Comments, text boxes and charts, which follow the cells.
        let mut others = Vec::new();
        // Charts within the sheet begin and end like it.
        let mut depth = 0;
        let mut outer = None;
        let mut count = 0_u32;
        let result = loop {
            let (kind, mut record) = match records.record() {
                Ok(Some(next)) => next,
                Ok(None) => break Ok(()),
                Err(error) => break Err(error),
            };
            count = count.wrapping_add(1);
            if count.is_multiple_of(4096) {
                text.go_on()?;
            }
            match kind {
                kind::BEGIN => {
                    // One that is a sheet of its own has the cells of its numbers, too.
                    let is_chart = matches!(record.0, [_, _, 0x20, 0, ..]);
                    depth += 1 + usize::from(depth == 0 && is_chart);
                    outer.get_or_insert(depth);
                }
                kind::END if Some(depth) <= outer => break Ok(()),
                kind::END => depth = depth.saturating_sub(1),
                // The cells of a chart repeat those of the sheet.
                kind if depth <= 1 && is_cell(kind) => {
                    if let Err(error) = self.cell(kind, &mut record, &mut row, text) {
                        match error {
                            Stop::Failed(_) => break Err(ErrorCode::Corrupt),
                            full => return Err(full),
                        }
                    }
                }
                _ => {
                    let other = self.other(kind, &mut record, &mut records);
                    others.extend(other.ok().flatten());
                }
            }
        };
        row.end(text)?;
        for other in others {
            for paragraph in other.split(['\r', '\n']) {
                text.add(paragraph)?;
            }
        }
        Ok(result?)
    }

    fn cell(
        &self,
        kind: u16,
        record: &mut Bytes,
        row: &mut Row,
        text: &mut Text,
    ) -> Result<(), Stop> {
        if kind == kind::RESULT {
            let length = record.u16()?;
            row.write(&self.string(record, length.into())?);
            return Ok(());
        }
        row.begin(record.u16()?.into(), text)?;
        record.u16()?;
        if kind == kind::SMALL_NUMBERS {
            // The number of the last column follows them.
            while record.0.len() >= 6 {
                let style = record.u16()?;
                self.number(small_number(record.u32()?), style, row);
            }
            return Ok(());
        }
        let style = record.u16()?;
        match kind {
            kind::NUMBER => self.number(f64::from_le_bytes(record.array()?), style, row),
            kind::SMALL_NUMBER => self.number(small_number(record.u32()?), style, row),
            kind::LABEL | kind::RICH_LABEL => {
                let length = record.u16()?;
                row.write(&self.string(record, length.into())?);
            }
            kind::SHARED_LABEL => {
                let string = self.strings.get(record.u32()? as usize);
                row.write(string.map_or("", String::as_str));
            }
            kind::TRUTH => {
                if let [value, 0] = record.array()? {
                    row.write(if value == 0 { "FALSE" } else { "TRUE" });
                }
            }
            _ => match record.array::<8>()? {
                // What is not a number; a string follows in a record of its own.
                [1, _, value, .., 0xFF, 0xFF] => {
                    row.write(if value == 0 { "FALSE" } else { "TRUE" });
                }
                [.., 0xFF, 0xFF] => {}
                number => self.number(f64::from_le_bytes(number), style, row),
            },
        }
        Ok(())
    }

    fn number(&self, number: f64, style: u16, row: &mut Row) {
        let look = self.looks.get(usize::from(style)).copied();
        write_number(number, look.unwrap_or_default(), self.from_1904, row);
    }

    /// Text that is not in a cell.
    fn other(
        &self,
        kind: u16,
        record: &mut Bytes,
        records: &mut Bytes,
    ) -> Result<Option<String>, ErrorCode> {
        Ok(match kind {
            kind::DRAWN_TEXT if self.old.is_none() => {
                record.take(10)?;
                let count = record.u16()?;
                // The text begins in the next part, which also says how wide it is.
                let mut parts = Parts::new(Bytes(&[]), records.continued());
                Some(parts.string(count.into(), false)?)
            }
            // Later versions keep the text of a comment as that of its shape.
            kind::NOTE if self.old.is_some() => {
                record.take(4)?;
                let count = usize::from(record.u16()?).min(record.0.len());
                Some(self.string(record, count)?)
            }
            kind::CHART_TEXT => {
                record.u16()?;
                let length = record.u8()?;
                Some(self.string(record, length.into())?)
            }
            _ => None,
        })
    }
}

fn is_cell(kind: u16) -> bool {
    matches!(
        kind,
        kind::FORMULA
            | kind::SMALL_NUMBERS
            | kind::RICH_LABEL
            | kind::SHARED_LABEL
            | kind::NUMBER
            | kind::LABEL
            | kind::TRUTH
            | kind::RESULT
            | kind::SMALL_NUMBER
    )
}

/// Four bytes that hold an integer or the upper half of a number, perhaps times 100.
fn small_number(bits: u32) -> f64 {
    let number = match bits & 2 {
        0 => f64::from_bits(u64::from(bits & !3) << 32),
        _ => f64::from(bits.cast_signed() >> 2),
    };
    match bits & 1 {
        0 => number,
        _ => number / 100.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part ends in the middle of a string, and the next has wider characters.
    #[test]
    fn strings_go_on_in_the_next_part() {
        let first = [4, 0, 0, b'a', b'b'];
        let second = [1, 0x2D, 0x4E, b'c', 0, 1, 0, 0, b'd'];
        let mut parts = Parts::new(Bytes(&first), vec![Bytes(&second)]);
        assert_eq!(parts.entry().unwrap(), "ab中c");
        assert_eq!(parts.entry().unwrap(), "d");
        assert!(parts.entry().is_err());
    }

    /// Excel divides a string wherever a part is full.
    #[test]
    fn characters_of_four_bytes_may_be_divided() {
        let units: Vec<u8> = "a😀".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let first = [&[3, 0, 1], &units[..4]].concat();
        let second = [&[1], &units[4..]].concat();
        let mut parts = Parts::new(Bytes(&first), vec![Bytes(&second)]);
        assert_eq!(parts.entry().unwrap(), "a😀");
    }

    fn record(kind: u16, contents: &[u8]) -> Vec<u8> {
        let length = u16::try_from(contents.len()).unwrap().to_le_bytes();
        [&kind.to_le_bytes()[..], &length, contents].concat()
    }

    /// A workbook with one sheet that begins at this place.
    fn workbook(place: u32) -> Vec<u8> {
        let name = [&place.to_le_bytes()[..], &[0, 0, 1, 0, b'A']].concat();
        [
            record(kind::BEGIN, &[0, 6, 5, 0]),
            record(kind::SHEET, &name),
            record(kind::END, &[]),
        ]
        .concat()
    }

    #[test]
    fn a_sheet_that_is_not_there_is_damage() {
        let mut text = Text::unlimited();
        read(&workbook(1 << 20), &mut text).unwrap();
        assert!(text.damaged);
        assert_eq!(text.paragraphs().count(), 1);
    }

    #[test]
    fn ends_without_a_beginning_are_harmless() {
        let start = u32::try_from(workbook(0).len()).unwrap();
        let mut stream = workbook(start);
        for _ in 0..3 {
            stream.extend(record(kind::END, &[]));
        }
        read(&stream, &mut Text::unlimited()).unwrap();
    }

    #[test]
    fn small_numbers_have_four_forms() {
        assert_eq!(small_number(0x3FF0_0000), 1.0);
        assert_eq!(small_number(0x3FF0_0001), 0.01);
        assert_eq!(small_number(5 << 2 | 2), 5.0);
        assert_eq!(small_number((-125_i32 << 2 | 3).cast_unsigned()), -1.25);
    }
}
