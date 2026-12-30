//! Spreadsheets as the program shows them, a part at a time.

mod csv;
mod number;
mod ods;
mod xls;

use crate::source::{Source, whole};
use crate::text::Stop;
use crate::text::legacy::is_locked;
use crate::text::sheets::stop;
use calamine::{Data, Range, Reader, Sheets, StyleRange};
use gf_contracts::ErrorCode;
use gf_contracts::media::{Sheet, SheetCell};
use number::{Format, Time, Value};
use std::collections::HashMap;
use std::io::Cursor;
use std::rc::Rc;

/// The reader needs the whole file in memory.
const LARGEST_FILE: u64 = 256 << 20;
const MOST_ROWS: u32 = 200;
const MOST_COLUMNS: u32 = 200;
const MOST_SHEETS: usize = 1000;
/// Of the JSON text for all cells, roughly.
const MOST_BYTES: usize = 8 << 20;
const LONGEST_CELL: usize = 4 << 10;
/// Reading the number formats takes as long as reading the cells. Beyond this they are left
/// out.
const MOST_FORMATTED: usize = 2_000_000;

/// A workbook that has been read.
pub struct Book(Vec<Grid>);

struct Grid {
    name: String,
    rows: u32,
    columns: u32,
    cells: Cells,
}

enum Cells {
    Excel { range: Range<Data>, look: Look },
    Csv(csv::Table),
    Ods(ods::Rows),
}

/// Where the number formats of a sheet come from.
enum Look {
    None,
    Xlsx(StyleRange),
    Xls(Rc<xls::Formats>, usize),
}

impl Book {
    /// OpenDocument.
    pub fn read_open(mut file: Source, alive: &dyn Fn()) -> Result<Self, Stop> {
        Ok(Self(ods::read(whole(&mut file, LARGEST_FILE)??, alive)?))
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
        let old = match &workbook {
            Sheets::Xls(_) => Some(Rc::new(xls::Formats::read(&bytes).unwrap_or_default())),
            _ => None,
        };
        let mut grids = Vec::new();
        let names = workbook.sheet_names().into_iter().take(MOST_SHEETS);
        for (index, name) in names.enumerate() {
            alive();
            // Charts and damaged sheets have no cells; the others are still worth showing.
            let range = workbook.worksheet_range(&name).unwrap_or_default();
            let size = range.width().saturating_mul(range.height());
            let look = match (&mut workbook, &old) {
                (_, Some(formats)) => Look::Xls(formats.clone(), index),
                (Sheets::Xlsx(workbook), _) if (1..=MOST_FORMATTED).contains(&size) => {
                    alive();
                    let styles = workbook.worksheet_style(&name);
                    styles.map_or(Look::None, Look::Xlsx)
                }
                _ => Look::None,
            };
            // Counted from the first row and column, so that they have the usual names.
            let end = range.end().map_or((0, 0), |end| (end.0 + 1, end.1 + 1));
            grids.push(Grid {
                name,
                rows: end.0,
                columns: end.1.min(MOST_COLUMNS),
                cells: Cells::Excel { range, look },
            });
        }
        Ok(Self(grids))
    }

    /// Text whose values are separated by commas or the like. `None` for a file that is not text.
    pub fn read_text(mut file: Source, name: &str) -> Result<Option<Self>, Stop> {
        let Some(table) = csv::Table::read(&mut file)? else {
            return Ok(None);
        };
        Ok(Some(Self(vec![Grid {
            name: name.to_owned(),
            rows: table.rows(),
            columns: table.columns().min(MOST_COLUMNS),
            cells: Cells::Csv(table),
        }])))
    }

    /// Every sheet with its first rows. When there are many sheets, the last ones have fewer.
    pub fn show(&self, alive: &dyn Fn()) -> Vec<Sheet> {
        let mut room = MOST_BYTES;
        let show = |(index, grid): (usize, &Grid)| {
            alive();
            Sheet {
                name: grid.name.chars().take(200).collect(),
                total_rows: grid.rows,
                total_columns: grid.columns,
                rows: self.rows_within(index, 0, MOST_ROWS, &mut room),
            }
        };
        self.0.iter().enumerate().map(show).collect()
    }

    /// At least one row, if there is one, but fewer than asked for when they are very long.
    pub fn rows(&self, sheet: u32, offset: u32, limit: u32) -> Option<Vec<Vec<SheetCell>>> {
        let sheet = sheet as usize;
        self.0.get(sheet)?;
        Some(self.rows_within(sheet, offset, limit, &mut { MOST_BYTES }))
    }

    fn rows_within(
        &self,
        sheet: usize,
        offset: u32,
        limit: u32,
        room: &mut usize,
    ) -> Vec<Vec<SheetCell>> {
        const EMPTY_CELL: usize = 30;
        let mut rows = Vec::new();
        let Some(grid) = self.0.get(sheet) else {
            return rows;
        };
        let end = offset.saturating_add(limit.min(MOST_ROWS)).min(grid.rows);
        let mut formats = HashMap::new();
        for row in offset..end {
            let cells: Vec<SheetCell> = grid.row(row, &mut formats);
            let size: usize = cells.iter().map(|cell| EMPTY_CELL + cell.text.len()).sum();
            if size > *room {
                break;
            }
            *room -= size;
            rows.push(cells);
        }
        rows
    }
}

/// Formats that have been read, by their code.
type Known = HashMap<String, Format>;

impl Grid {
    fn row(&self, row: u32, formats: &mut Known) -> Vec<SheetCell> {
        let mut cells = match &self.cells {
            Cells::Csv(table) => table.row(row),
            Cells::Ods(rows) => rows.row(row),
            Cells::Excel { range, look } => (0..self.columns)
                .map(|column| {
                    let place = (row, column);
                    let format = look.format(place);
                    show(
                        range.get_value(place).unwrap_or(&Data::Empty),
                        format,
                        formats,
                    )
                })
                .collect(),
        };
        cells.resize(self.columns as usize, SheetCell::default());
        for cell in &mut cells {
            if cell.text.len() > LONGEST_CELL {
                cell.text
                    .truncate(cell.text.floor_char_boundary(LONGEST_CELL));
                cell.text.push('…');
            }
        }
        cells
    }
}

impl Look {
    fn format(&self, place: (u32, u32)) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Xlsx(styles) => {
                let format = styles.get(place)?.number_format.as_ref()?;
                let regional = format.format_id.and_then(number::regional);
                Some(regional.unwrap_or(&format.format_code))
            }
            Self::Xls(formats, sheet) => formats.of(*sheet, place),
        }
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
