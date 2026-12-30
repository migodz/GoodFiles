//! Number formats of workbooks from before 2007, which the reader of the cells does not tell.
//! Format: [MS-XLS].

use super::number::regional;
use cfb::CompoundFile;
use std::collections::HashMap;
use std::io::{Cursor, Read, Seek};

const LONGEST_STREAM: u64 = 256 << 20;

#[derive(Default)]
pub struct Formats {
    codes: HashMap<u16, String>,
    /// Format of each combination of formats that cells refer to.
    cells: Vec<u16>,
    /// Number of the combination for each cell of each sheet.
    sheets: Vec<HashMap<(u16, u16), u16>>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

/// Kind and contents of every record.
fn records(mut rest: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        let kind = u16_at(rest, 0)?;
        let length = usize::from(u16_at(rest, 2)?);
        let contents = rest.get(4..4 + length)?;
        rest = &rest[4 + length..];
        Some((kind, contents))
    })
}

const END: u16 = 0x000A;
const SHEET: u16 = 0x0085;

/// Number of sheets, which stands near the beginning.
pub fn count_sheets<F: Read + Seek>(compound: &mut CompoundFile<F>) -> Option<u32> {
    const HEAD: u64 = 8 << 20;
    let name = ["Workbook", "Book"]
        .into_iter()
        .find(|name| compound.is_stream(name))?;
    let mut head = Vec::new();
    let stream = compound.open_stream(name).ok()?;
    stream.take(HEAD).read_to_end(&mut head).ok()?;
    let common = records(&head).take_while(|(kind, _)| *kind != END);
    u32::try_from(common.filter(|(kind, _)| *kind == SHEET).count()).ok()
}

impl Formats {
    /// `None` for damaged files and for those of Excel 95 and before.
    pub fn read(file: &[u8]) -> Option<Self> {
        const BEGIN: u16 = 0x0809;
        const EXCEL_97: u16 = 0x0600;
        const FORMAT: u16 = 0x041E;
        const COMBINATION: u16 = 0x00E0;
        const SEVERAL_NUMBERS: u16 = 0x00BD;
        const FORMULA: u16 = 0x0006;
        const NUMBER: u16 = 0x0203;
        const SHORT_NUMBER: u16 = 0x027E;
        const TEXT: u16 = 0x00FD;

        let mut compound = CompoundFile::open(Cursor::new(file)).ok()?;
        let mut stream = Vec::new();
        let workbook = compound.open_stream("Workbook").ok()?;
        workbook
            .take(LONGEST_STREAM)
            .read_to_end(&mut stream)
            .ok()?;
        let mut formats = Self::default();
        let mut starts = Vec::new();
        for (kind, contents) in records(&stream) {
            match kind {
                BEGIN if u16_at(contents, 0)? != EXCEL_97 => return None,
                SHEET => starts.push(u32::from_le_bytes(*contents.first_chunk()?) as usize),
                FORMAT => {
                    let length = usize::from(u16_at(contents, 2)?);
                    let text = contents.get(5..)?;
                    let code = match contents.get(4)? & 1 {
                        0 => text
                            .iter()
                            .take(length)
                            .map(|&byte| char::from(byte))
                            .collect(),
                        _ => {
                            let units = text.as_chunks().0.iter().take(length);
                            let units = units.map(|&unit| u16::from_le_bytes(unit));
                            char::decode_utf16(units).flatten().collect()
                        }
                    };
                    formats.codes.insert(u16_at(contents, 0)?, code);
                }
                COMBINATION => formats.cells.push(u16_at(contents, 2)?),
                END => break,
                _ => {}
            }
        }
        for start in starts {
            let mut cells = HashMap::new();
            // Charts within the sheet are streams of their own.
            let mut depth = 0;
            for (kind, contents) in records(stream.get(start..).unwrap_or(&[])) {
                match kind {
                    BEGIN => depth += 1,
                    END if depth <= 1 => break,
                    END => depth -= 1,
                    FORMULA | NUMBER | SHORT_NUMBER | TEXT if depth == 1 => {
                        let place = (u16_at(contents, 0)?, u16_at(contents, 2)?);
                        cells.insert(place, u16_at(contents, 4)?);
                    }
                    SEVERAL_NUMBERS if depth == 1 => {
                        let (row, first) = (u16_at(contents, 0)?, u16_at(contents, 2)?);
                        let numbers = contents.get(4..contents.len().checked_sub(2)?)?;
                        for (column, number) in (first..).zip(numbers.as_chunks::<6>().0) {
                            cells.insert((row, column), u16_at(number, 0)?);
                        }
                    }
                    _ => {}
                }
            }
            formats.sheets.push(cells);
        }
        Some(formats)
    }

    pub fn of(&self, sheet: usize, (row, column): (u32, u32)) -> Option<&str> {
        let place = (u16::try_from(row).ok()?, u16::try_from(column).ok()?);
        let combination = *self.sheets.get(sheet)?.get(&place)?;
        let format = *self.cells.get(usize::from(combination))?;
        regional(format.into())
            .or_else(|| self.codes.get(&format).map(String::as_str))
            .or_else(|| usual(format))
    }
}

/// Built-in formats that a workbook need not contain.
fn usual(format: u16) -> Option<&'static str> {
    Some(match format {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        37 | 38 => "#,##0_);(#,##0)",
        39 | 40 => "#,##0.00_);(#,##0.00)",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => return None,
    })
}
