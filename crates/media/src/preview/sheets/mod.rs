//! Spreadsheets as the program shows them, a part at a time.

mod csv;
mod number;
mod ods;
mod xls;
mod xlsx;

use crate::source::{Source, whole};
use crate::text::Stop;
use crate::text::legacy::is_locked;
use crate::text::sheets::stop;
use crate::text::zipped::{Archive, reopen};
use calamine::{Data, Range, Reader, Sheets};
use gf_contracts::ErrorCode;
use gf_contracts::media::{Sheet, SheetCell};
use number::{Format, Time, Value};
use std::collections::HashMap;
use std::io::Cursor;
use std::ops::Range as Span;
use std::rc::Rc;
pub use xls::count_sheets;

/// The reader needs the whole file in memory.
const LARGEST_FILE: u64 = 256 << 20;
/// Cells that are shown at once.
const MOST_ROWS: u32 = 200;
const MOST_COLUMNS: u32 = 50;
/// Columns of a sheet in every program.
const LAST_COLUMN: u32 = 16_384;
const MOST_SHEETS: usize = 1000;
const LONGEST_CELL: usize = 4 << 10;
/// Text of all cells that are shown at once. Beyond this, only the beginning of each.
const MOST_BYTES: usize = 8 << 20;
const SHORTENED_CELL: usize = 100;

/// A workbook of which at least the names and sizes of the sheets have been read.
pub struct Book {
    sheets: Vec<Grid>,
    /// Of the file, or of what was read from it.
    length: usize,
}

struct Grid {
    name: String,
    rows: u32,
    columns: u32,
    cells: Cells,
}

enum Cells {
    Lazy(xlsx::Cells),
    Excel {
        range: Range<Data>,
        /// With the number of the sheet.
        formats: Option<(Rc<xls::Formats>, usize)>,
    },
    Csv(csv::Table),
    Ods(ods::Rows),
}

/// Rows and columns, from 0.
pub struct Area {
    pub rows: Span<u32>,
    pub columns: Span<u32>,
}

impl Book {
    /// OpenDocument.
    pub fn read_open(mut file: Source, alive: &dyn Fn()) -> Result<Self, Stop> {
        let length = file.len() as usize;
        let sheets = ods::read(whole(&mut file, LARGEST_FILE)??, alive)?;
        Ok(Self { sheets, length })
    }

    /// Workbooks since Excel 2007. Cells are read when they are asked for, if the file tells
    /// the size of the sheets.
    pub fn read_new(mut archive: Archive, alive: &dyn Fn()) -> Result<Self, Stop> {
        let Some(outline) = xlsx::outline(&mut archive)? else {
            return Self::read(reopen(archive)?, alive);
        };
        let mut file = reopen(archive)?;
        let length = file.len() as usize;
        let bytes = whole(&mut file, LARGEST_FILE)??;
        Ok(Self {
            sheets: xlsx::sheets(outline, bytes, alive)?,
            length,
        })
    }

    /// Every version of Excel.
    pub fn read(mut file: Source, alive: &dyn Fn()) -> Result<Self, Stop> {
        let bytes = whole(&mut file, LARGEST_FILE)??;
        alive();
        let workbook = calamine::open_workbook_auto_from_rs(Cursor::new(bytes.as_slice()));
        let mut workbook = workbook.map_err(|error| match is_locked(Cursor::new(&bytes)) {
            true => ErrorCode::PasswordRequired.into(),
            false => stop(error),
        })?;
        let formats = match &workbook {
            Sheets::Xls(_) => Some(Rc::new(xls::Formats::read(&bytes).unwrap_or_default())),
            _ => None,
        };
        let mut sheets = Vec::new();
        let names = workbook.sheet_names().into_iter().take(MOST_SHEETS);
        for (index, name) in names.enumerate() {
            alive();
            // Charts and damaged sheets have no cells; the others are still worth showing.
            let range = workbook.worksheet_range(&name).unwrap_or_default();
            // Counted from the first row and column, so that they have the usual names.
            let end = range.end().map_or((0, 0), |end| (end.0 + 1, end.1 + 1));
            sheets.push(Grid {
                name,
                rows: end.0,
                columns: end.1,
                cells: Cells::Excel {
                    range,
                    formats: formats.clone().map(|formats| (formats, index)),
                },
            });
        }
        Ok(Self {
            sheets,
            length: bytes.len(),
        })
    }

    /// Text whose values are separated by commas or the like. `None` for a file that is not text.
    pub fn read_text(mut file: Source, name: &str) -> Result<Option<Self>, Stop> {
        let length = file.len() as usize;
        let Some(table) = csv::Table::read(&mut file)? else {
            return Ok(None);
        };
        let sheets = vec![Grid {
            name: name.to_owned(),
            rows: table.rows(),
            columns: table.columns(),
            cells: Cells::Csv(table),
        }];
        Ok(Some(Self { sheets, length }))
    }

    pub fn show(&self) -> Vec<Sheet> {
        let show = |grid: &Grid| Sheet {
            name: grid.name.chars().take(200).collect(),
            rows: grid.rows,
            columns: grid.columns.min(LAST_COLUMN),
        };
        self.sheets.iter().map(show).collect()
    }

    /// Part of a sheet. Fails with `notFound` when there is no such sheet.
    pub fn cells(
        &self,
        sheet: u32,
        area: &Area,
        alive: &dyn Fn(),
    ) -> Result<Vec<Vec<SheetCell>>, Stop> {
        let grid = self.sheets.get(sheet as usize);
        let grid = grid.ok_or(ErrorCode::NotFound)?;
        let part = |span: &Span<u32>, most: u32, end: u32| {
            let end = span.end.min(span.start.saturating_add(most)).min(end);
            span.start.min(end)..end
        };
        let area = Area {
            rows: part(&area.rows, MOST_ROWS, grid.rows),
            columns: part(&area.columns, MOST_COLUMNS, grid.columns.min(LAST_COLUMN)),
        };
        let mut rows = grid.cells(&area, alive)?;
        let mut used = 0;
        for cell in rows.iter_mut().flatten() {
            let most = match used > MOST_BYTES {
                true => SHORTENED_CELL,
                false => LONGEST_CELL,
            };
            if cell.text.len() > most {
                cell.text.truncate(cell.text.floor_char_boundary(most));
                cell.text.push('…');
            }
            used += cell.text.len();
        }
        Ok(rows)
    }

    /// In memory, roughly.
    pub fn size(&self) -> usize {
        let read = self.sheets.iter().map(|grid| match &grid.cells {
            Cells::Lazy(cells) => cells.size(),
            Cells::Excel { range, .. } => range.width() * range.height() * 40,
            // The text of the file, and what has been made of its compressed form.
            Cells::Csv(_) => self.length,
            Cells::Ods(_) => self.length * 10,
        });
        self.length + read.sum::<usize>()
    }
}

/// Formats that have been read, by their code.
type Known = HashMap<String, Format>;

impl Grid {
    fn cells(&self, area: &Area, alive: &dyn Fn()) -> Result<Vec<Vec<SheetCell>>, Stop> {
        let mut known = HashMap::new();
        if let Cells::Lazy(cells) = &self.cells {
            return cells.show(&self.name, area, &mut known, alive);
        }
        let width = area.columns.len();
        let row = |row| {
            let mut cells = match &self.cells {
                Cells::Lazy(_) => vec![],
                Cells::Csv(table) => table.row(row, &area.columns),
                Cells::Ods(rows) => rows.row(row, &area.columns),
                Cells::Excel { range, formats } => (area.columns.clone())
                    .map(|column| {
                        let place = (row, column);
                        let format = formats.as_ref();
                        let format = format.and_then(|(formats, sheet)| formats.of(*sheet, place));
                        let cell = range.get_value(place).unwrap_or(&Data::Empty);
                        show(cell, format, &mut known)
                    })
                    .collect(),
            };
            cells.resize(width, SheetCell::default());
            cells
        };
        Ok(area.rows.clone().map(row).collect())
    }
}

fn show(cell: &Data, code: Option<&str>, formats: &mut Known) -> SheetCell {
    let mut format = |code: &str, value| {
        if !formats.contains_key(code) {
            formats.insert(code.to_owned(), Format::new(code));
        }
        match (formats.get(code), value) {
            (Some(format), Ok(value)) => format.show(value),
            (Some(format), Err(text)) => format.show_text(text),
            (None, _) => String::new(),
        }
    };
    let mut of_number = |number: f64| SheetCell {
        text: match code {
            Some(code) => format(code, Ok(Value::Number(number))),
            None => number::general(number),
        },
        number: number.is_finite().then_some(number),
    };
    let text = match cell {
        Data::Empty => String::new(),
        Data::Int(number) => return of_number(*number as f64),
        Data::Float(number) => return of_number(*number),
        Data::String(text) => match code {
            Some(code) if code.contains('@') => format(code, Err(text)),
            _ => text.clone(),
        },
        Data::Bool(value) => if *value { "TRUE" } else { "FALSE" }.to_owned(),
        Data::Error(error) => error.to_string(),
        Data::DateTimeIso(text) | Data::DurationIso(text) => text.clone(),
        Data::DateTime(time) => {
            let (year, month, day, hour, minute, second, ms) = time.to_ymd_hms_milli();
            let days = time.as_f64();
            let value = Value::Time(Time {
                days,
                year: year.into(),
                month: month.into(),
                day: day.into(),
                hour: hour.into(),
                minute: minute.into(),
                second: second.into(),
                ms: ms.into(),
            });
            let usual = if time.is_duration() {
                "[h]:mm:ss"
            } else if days < 1.0 {
                "h:mm:ss"
            } else if days.fract() == 0.0 {
                "yyyy/m/d"
            } else {
                "yyyy/m/d h:mm"
            };
            format(code.unwrap_or(usual), Ok(value))
        }
    };
    SheetCell { text, number: None }
}

/// The number that a text shows, such as `1,234.50`; not for numbers that are names, such as
/// `007` or the number of a card.
fn number_of(text: &str) -> Option<f64> {
    let text = text.trim();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (whole, _) = digits.split_once('.').unwrap_or((digits, ""));
    if digits.is_empty()
        || digits.len() > 20
        || !digits
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b',' | b'e' | b'E' | b'-' | b'+'))
        || !digits.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        || (whole.len() > 1 && whole.starts_with('0'))
        || whole.len() > 15 + whole.matches(',').count()
    {
        return None;
    }
    if !digits.contains(',') {
        return text.parse().ok().filter(|number: &f64| number.is_finite());
    }
    let mut groups = whole.split(',');
    let first = groups.next().map_or(0, str::len);
    let regular = (1..=3).contains(&first) && groups.all(|group| group.len() == 3);
    let plain = regular.then(|| text.replace(',', ""));
    plain?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_numbers_are_numbers() {
        for (text, number) in [
            ("12", Some(12.0)),
            ("-1,234.5", Some(-1234.5)),
            ("0.5", Some(0.5)),
            ("1e3", Some(1000.0)),
            ("007", None),
            ("1,2", None),
            ("2026-12-30", None),
            ("6222021234567890123", None),
            ("", None),
            ("-", None),
            ("abc", None),
            ("1,234,567", Some(1_234_567.0)),
        ] {
            assert_eq!(number_of(text), number, "{text}");
        }
    }
}
