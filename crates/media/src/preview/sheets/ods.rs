//! OpenDocument spreadsheets, which store the text of every cell as the program showed it.

use super::{Cells, Grid, MOST_COLUMNS, MOST_SHEETS};
use crate::text::Stop;
use crate::text::office::Skip;
use crate::text::zipped::{attribute, characters, events, xml_of};
use gf_contracts::ErrorCode;
use gf_contracts::media::SheetCell;
use quick_xml::events::{BytesStart, Event};
use std::io::{Cursor, Read};
use zip::ZipArchive;

const LARGEST_CONTENTS: u64 = 1 << 30;
/// Rows of a sheet in every program.
const MOST_ROWS: u32 = 1 << 20;

/// Rows with contents, each with its number and how often it is repeated.
#[derive(Default)]
pub struct Rows(Vec<(u32, u32, Vec<Run>)>);

/// A cell that is repeated from this column on.
struct Run {
    column: u32,
    count: u32,
    cell: SheetCell,
}

impl Rows {
    pub fn row(&self, row: u32) -> Vec<SheetCell> {
        let after = self.0.partition_point(|(first, ..)| *first <= row);
        let found = after.checked_sub(1).and_then(|at| self.0.get(at));
        let mut cells = Vec::new();
        for run in found
            .filter(|(first, count, _)| row - first < *count)
            .map_or(&[][..], |r| &r.2)
        {
            cells.resize(run.column as usize, SheetCell::default());
            cells.extend(std::iter::repeat_n(run.cell.clone(), run.count as usize));
        }
        cells
    }
}

pub fn read(bytes: Vec<u8>, alive: &dyn Fn()) -> Result<Vec<Grid>, Stop> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    let mut contents = Vec::new();
    let part = archive
        .by_name("content.xml")
        .map_err(|_| ErrorCode::Corrupt)?;
    part.take(LARGEST_CONTENTS).read_to_end(&mut contents)?;
    drop(archive);
    let contents = xml_of(contents);
    alive();
    let mut reader = Reader::default();
    let mut skip = Skip::default();
    events(&contents, |event| {
        if skip.covers(event, &["annotation", "tracked-changes", "shapes"]) {
            return Ok(());
        }
        match event {
            Event::Start(element) => reader.start(element),
            Event::End(element) => {
                if element.name().as_ref() == "table:table-row" {
                    reader.finished += 1;
                    if reader.finished.is_multiple_of(4096) {
                        alive();
                    }
                }
                reader.end(element.name().as_ref());
            }
            event if reader.paragraphs > 0 => characters(event, &mut reader.text),
            _ => {}
        }
        Ok(())
    })?;
    Ok(reader.grids)
}

#[derive(Default)]
struct Reader {
    grids: Vec<Grid>,
    rows: Rows,
    name: String,
    columns: u32,
    row: u32,
    row_count: u32,
    runs: Vec<Run>,
    column: u32,
    column_count: u32,
    number: Option<f64>,
    text: String,
    /// Paragraphs that are open.
    paragraphs: usize,
    finished: u32,
    /// Tables that are open; those within cells are not read.
    depth: usize,
}

impl Reader {
    fn start(&mut self, element: &BytesStart) {
        let count = |name| {
            let count = attribute(element, name).and_then(|count| count.parse().ok());
            count.unwrap_or(1_u32).clamp(1, MOST_ROWS)
        };
        match element.name().as_ref() {
            "table:table" => {
                self.depth += 1;
                if self.depth == 1 {
                    self.name = attribute(element, "name").unwrap_or_default();
                    self.row = 0;
                    self.columns = 0;
                }
            }
            "table:table-row" if self.depth == 1 => {
                self.row_count = count("number-rows-repeated");
                self.column = 0;
            }
            "table:table-cell" | "table:covered-table-cell" if self.depth == 1 => {
                self.column_count = count("number-columns-repeated");
                self.text.clear();
                let kind = attribute(element, "value-type");
                // A percentage counts like in a calculation, a date does not at all.
                let counts = matches!(kind.as_deref(), Some("float" | "currency" | "percentage"));
                let value = attribute(element, "value").filter(|_| counts);
                let value = value.and_then(|value| value.parse().ok());
                self.number = value.filter(|value: &f64| value.is_finite());
            }
            "text:p" => {
                if !self.text.is_empty() {
                    self.text.push('\n');
                }
                self.paragraphs += 1;
            }
            "text:s" | "text:tab" => self.text.push(' '),
            "text:line-break" => self.text.push('\n'),
            _ => {}
        }
    }

    fn end(&mut self, name: &str) {
        match name {
            "text:p" => self.paragraphs = self.paragraphs.saturating_sub(1),
            "table:table-cell" | "table:covered-table-cell" if self.depth == 1 => {
                let text = std::mem::take(&mut self.text);
                if !text.is_empty() && self.column < MOST_COLUMNS {
                    let count = self.column_count.min(MOST_COLUMNS - self.column);
                    self.columns = self.columns.max(self.column + count);
                    self.runs.push(Run {
                        column: self.column,
                        count,
                        cell: SheetCell {
                            text,
                            number: self.number,
                        },
                    });
                }
                self.column = self.column.saturating_add(self.column_count);
            }
            "table:table-row" if self.depth == 1 => {
                let runs = std::mem::take(&mut self.runs);
                let room = MOST_ROWS.saturating_sub(self.row);
                let count = self.row_count.min(room);
                if !runs.is_empty() && count > 0 {
                    self.rows.0.push((self.row, count, runs));
                }
                self.row += count;
            }
            "table:table" => {
                self.depth = self.depth.saturating_sub(1);
                if self.depth == 0 && self.grids.len() < MOST_SHEETS {
                    let rows = std::mem::take(&mut self.rows);
                    self.grids.push(Grid {
                        name: std::mem::take(&mut self.name),
                        rows: rows.0.last().map_or(0, |(first, count, _)| first + count),
                        columns: self.columns,
                        cells: Cells::Ods(rows),
                    });
                }
            }
            _ => {}
        }
    }
}
