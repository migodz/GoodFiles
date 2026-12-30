//! Workbooks since Excel 2007. Names and sizes stand at the beginning of the parts of the file,
//! so that a large workbook appears at once. The cells of a sheet are read when they are asked
//! for, and the first rows without the others.

use super::number::regional;
use super::{Area, Grid, Known, LAST_COLUMN, MOST_SHEETS, show};
use crate::text::Stop;
use crate::text::office::links;
use crate::text::sheets::stop;
use crate::text::zipped::{Archive, attribute, events, links_of, part};
use calamine::{CellErrorType, Data, DataRef, ExcelDateTime, Reader, Xlsx};
use gf_contracts::media::SheetCell;
use quick_xml::events::Event;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::rc::Rc;

/// Rows of a sheet in every program.
const LAST_ROW: u32 = 1 << 20;
/// Holds the size of a sheet.
const HEAD: u64 = 4 << 10;
/// Rows that are read for whoever only looks at the beginning. Whoever goes on gets this many
/// times more, so that nobody waits for the end of a long sheet without need.
const FIRST_ROWS: u32 = 1000;
const MORE: u32 = 8;
/// Of one sheet. About 400 MB in memory.
const MOST_CELLS: usize = 10_000_000;

pub struct Outline {
    name: String,
    /// Rows and columns, if the file tells.
    size: Option<(u32, u32)>,
}

/// Names and sizes of the sheets. `None` for the binary variant, which has other parts.
pub fn outline(archive: &mut Archive) -> Result<Option<Vec<Outline>>, Stop> {
    let package = part(archive, "_rels/.rels")?.unwrap_or_default();
    let mut package = links_of(&package, "").into_iter();
    let main = package.find(|link| link.kind.ends_with("/officeDocument"));
    let Some(main) = main
        .map(|link| link.target)
        .filter(|main| main.ends_with(".xml"))
    else {
        return Ok(None);
    };
    let Some(workbook) = part(archive, &main)? else {
        return Ok(None);
    };
    let targets = links(archive, &main)?.into_iter();
    let targets: HashMap<_, _> = targets.map(|link| (link.id, link.target)).collect();
    let mut sheets = Vec::new();
    events(&workbook, |event| {
        if let Event::Start(element) = event
            && element.local_name().as_ref() == "sheet"
            && sheets.len() < MOST_SHEETS
            && let (Some(name), Some(id)) = (attribute(element, "name"), attribute(element, "id"))
            && let Some(target) = targets.get(&id)
        {
            sheets.push((name, target));
        }
        Ok(())
    })?;
    let mut outline = Vec::new();
    for (name, target) in sheets {
        let mut head = Vec::new();
        if let Ok(sheet) = archive.by_name(target) {
            // What stands before the damage is enough.
            let _ = sheet.take(HEAD).read_to_end(&mut head);
        }
        let size = size_of(&String::from_utf8_lossy(&head));
        outline.push(Outline { name, size });
    }
    Ok((!outline.is_empty()).then_some(outline))
}

/// From the beginning of a sheet. Programs that write row by row do not know the size yet and
/// leave it out, or name only the first cell.
fn size_of(head: &str) -> Option<(u32, u32)> {
    if head.contains("chartsheet") {
        return Some((0, 0));
    }
    let (_, rest) = head.split_once("dimension ref=\"")?;
    let (area, _) = rest.split_once('"')?;
    let (_, end) = area.split_once(':')?;
    let digits = end.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = end.split_at(digits);
    let column = letters.bytes().try_fold(0_u32, |column, letter| {
        let letter = letter.is_ascii_uppercase().then(|| letter - b'A' + 1)?;
        column.checked_mul(26)?.checked_add(letter.into())
    })?;
    let row = digits.parse().ok()?;
    let known = (1..=LAST_ROW).contains(&row) && (1..=LAST_COLUMN).contains(&column);
    known.then_some((row, column))
}

pub fn sheets(outline: Vec<Outline>, bytes: Vec<u8>, alive: &dyn Fn()) -> Result<Vec<Grid>, Stop> {
    let workbook = Rc::new(Workbook {
        bytes: RefCell::new(bytes),
        reader: RefCell::default(),
        codes: RefCell::default(),
    });
    let mut sheets = Vec::new();
    for Outline { name, size } in outline {
        let cells = Cells {
            workbook: workbook.clone(),
            read: RefCell::default(),
        };
        let (rows, columns) = match size {
            Some(size) => size,
            None => cells.measure(&name, alive)?,
        };
        sheets.push(Grid {
            name,
            rows,
            columns,
            cells: super::Cells::Lazy(cells),
        });
    }
    Ok(sheets)
}

/// The file, whose common parts are read with the first cells.
struct Workbook {
    /// Empty once the reader has them.
    bytes: RefCell<Vec<u8>>,
    reader: RefCell<Option<Xlsx<Cursor<Vec<u8>>>>>,
    /// Number formats of the styles.
    codes: RefCell<Vec<Option<String>>>,
}

/// The cells of a sheet, as far as they were read.
pub struct Cells {
    workbook: Rc<Workbook>,
    read: RefCell<Option<Rc<Table>>>,
}

#[derive(Default)]
struct Table {
    /// Number of each row, and where its cells begin.
    rows: Vec<(u32, usize)>,
    /// Column and style.
    cells: Vec<(u32, u32, Value)>,
    /// Up to this row all are read.
    until: u32,
    columns: u32,
    text: usize,
}

/// Like [`Data`], but the same text is kept once.
enum Value {
    Number(f64),
    Text(Rc<str>),
    Bool(bool),
    Time(ExcelDateTime),
    Error(CellErrorType),
}

impl Value {
    fn data(&self) -> Data {
        match self {
            Self::Number(value) => Data::Float(*value),
            Self::Text(text) => Data::String(text.to_string()),
            Self::Bool(value) => Data::Bool(*value),
            Self::Time(time) => Data::DateTime(*time),
            Self::Error(error) => Data::Error(error.clone()),
        }
    }
}

impl Cells {
    pub fn show(
        &self,
        name: &str,
        area: &Area,
        known: &mut Known,
        alive: &dyn Fn(),
    ) -> Result<Vec<Vec<SheetCell>>, Stop> {
        let mut until = FIRST_ROWS;
        while until < area.rows.end.min(LAST_ROW) {
            until = (until * MORE).min(LAST_ROW);
        }
        let table = self.table(name, until, alive)?;
        let codes = self.workbook.codes.borrow();
        let row = |row: u32| {
            let mut cells = vec![SheetCell::default(); area.columns.len()];
            for (column, style, value) in table.row(row) {
                let place = column.checked_sub(area.columns.start);
                let place = place.and_then(|place| cells.get_mut(place as usize));
                if let Some(cell) = place {
                    let code = codes.get(*style as usize).and_then(Option::as_deref);
                    *cell = show(&value.data(), code, known);
                }
            }
            cells
        };
        Ok(area.rows.clone().map(row).collect())
    }

    /// Rows and columns with contents.
    fn measure(&self, name: &str, alive: &dyn Fn()) -> Result<(u32, u32), Stop> {
        let table = self.table(name, LAST_ROW, alive)?;
        let rows = table.rows.last().map_or(0, |(row, _)| row + 1);
        Ok((rows, table.columns))
    }

    /// The cells of the rows before `until`, and perhaps further ones.
    fn table(&self, name: &str, until: u32, alive: &dyn Fn()) -> Result<Rc<Table>, Stop> {
        let mut read = self.read.borrow_mut();
        if let Some(table) = read.as_ref().filter(|table| table.until >= until) {
            return Ok(table.clone());
        }
        alive();
        let table = self.workbook.read(name, until, alive)?;
        Ok(read.insert(Rc::new(table)).clone())
    }

    /// In memory, roughly.
    pub fn size(&self) -> usize {
        let read = self.read.borrow();
        let size = |table: &Rc<Table>| table.cells.len() * 40 + table.text;
        read.as_ref().map_or(0, size)
    }
}

impl Workbook {
    fn read(&self, name: &str, until: u32, alive: &dyn Fn()) -> Result<Table, Stop> {
        let mut reader = self.reader.borrow_mut();
        let reader = match &mut *reader {
            Some(reader) => reader,
            empty => {
                let file = Cursor::new(self.bytes.take());
                empty.insert(Xlsx::new(file).map_err(|error| stop(error.into()))?)
            }
        };
        let mut table = Table {
            until,
            ..Table::default()
        };
        // A damaged sheet has no cells; the others are still worth showing.
        let Ok(mut cells) = reader.worksheet_cells_reader(name) else {
            return Ok(table);
        };
        if self.codes.borrow().is_empty() {
            let code = |style: &calamine::Style| {
                let format = style.number_format.as_ref()?;
                let regional = format.format_id.and_then(regional).map(str::to_owned);
                Some(regional.unwrap_or_else(|| format.format_code.to_string()))
            };
            self.codes
                .replace(cells.styles().iter().map(code).collect());
        }
        let mut texts: HashMap<(*const u8, usize), Rc<str>> = HashMap::new();
        while let Ok(Some((cell, style))) = cells.next_cell_with_style_id() {
            let (row, column) = cell.get_position();
            if row >= until || column >= LAST_COLUMN {
                if row >= until {
                    break;
                }
                continue;
            }
            let mut own = |text: &str| {
                table.text += text.len();
                Value::Text(text.into())
            };
            let value = match cell.get_value() {
                DataRef::Empty => continue,
                DataRef::Int(value) => Value::Number(*value as f64),
                DataRef::Float(value) => Value::Number(*value),
                DataRef::Bool(value) => Value::Bool(*value),
                DataRef::DateTime(time) => Value::Time(*time),
                DataRef::Error(error) => Value::Error(error.clone()),
                DataRef::SharedString("") => continue,
                DataRef::SharedString(text) => {
                    let known = texts.entry((text.as_ptr(), text.len()));
                    let known = known.or_insert_with(|| {
                        table.text += text.len();
                        Rc::from(*text)
                    });
                    Value::Text(known.clone())
                }
                DataRef::String(text) | DataRef::DateTimeIso(text) | DataRef::DurationIso(text) => {
                    own(text)
                }
            };
            if table.rows.last().is_none_or(|(last, _)| *last < row) {
                table.rows.push((row, table.cells.len()));
                if table.rows.len().is_multiple_of(1024) {
                    alive();
                }
            }
            table.columns = table.columns.max(column + 1);
            table.cells.push((column, style as u32, value));
            if table.cells.len() >= MOST_CELLS {
                break;
            }
        }
        Ok(table)
    }
}

impl Table {
    fn row(&self, row: u32) -> &[(u32, u32, Value)] {
        let Ok(at) = self.rows.binary_search_by_key(&row, |(row, _)| *row) else {
            return &[];
        };
        let end = self
            .rows
            .get(at + 1)
            .map_or(self.cells.len(), |(_, end)| *end);
        self.cells.get(self.rows[at].1..end).unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::size_of;

    #[test]
    fn the_size_stands_at_the_beginning() {
        let sheet = |area: &str| format!("<worksheet><dimension ref=\"{area}\"/><sheetData>");
        assert_eq!(size_of(&sheet("A1:J20000")), Some((20_000, 10)));
        assert_eq!(size_of(&sheet("B3:XFD1048576")), Some((1_048_576, 16_384)));
        // Nobody knows whether this is true.
        for area in ["A1", "A1:", "A1:J", "A1:9", "A1:ZZZZZZZZ1", "A1:B0", ""] {
            assert_eq!(size_of(&sheet(area)), None, "{area}");
        }
        assert_eq!(size_of("<worksheet><sheetData>"), None);
        assert_eq!(size_of("<chartsheet xmlns=\"\">"), Some((0, 0)));
    }
}
