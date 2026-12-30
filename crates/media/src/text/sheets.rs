//! Workbooks of every version of Excel, and OpenDocument spreadsheets.

use super::{Stop, Text};
use crate::source::{Source, whole};
use calamine::{Data, Error, OdsError, Reader, XlsError, XlsxError};
use gf_contracts::ErrorCode;
use std::fmt::Write;
use std::io::Cursor;

/// The reader needs the whole file in memory.
const LARGEST_FILE: u64 = 256 << 20;

/// Rows become paragraphs and sheets pages.
pub fn read(mut file: Source, text: &mut Text) -> Result<(), Stop> {
    let bytes = whole(&mut file, LARGEST_FILE)??;
    (text.alive)();
    let mut workbook = calamine::open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(stop)?;
    let names = workbook.sheet_names();
    let mut row = String::new();
    for (number, name) in (1..).zip(names) {
        text.page(number);
        text.add(&name)?;
        // Charts and damaged sheets have no cells; the others are still worth finding.
        let Ok(cells) = workbook.worksheet_range(&name) else {
            continue;
        };
        for cells in cells.rows() {
            row.clear();
            for cell in cells {
                write_cell(cell, &mut row);
            }
            text.add(&row)?;
        }
    }
    Ok(())
}

fn stop(error: Error) -> Stop {
    match error {
        Error::Xls(XlsError::Password)
        | Error::Xlsx(XlsxError::Password)
        | Error::Ods(OdsError::Password) => ErrorCode::PasswordRequired.into(),
        _ => ErrorCode::Corrupt.into(),
    }
}

fn write_cell(cell: &Data, row: &mut String) {
    // Writing to a string cannot fail.
    let _ = match cell {
        Data::Empty | Data::Error(_) => Ok(()),
        Data::String(value) | Data::DateTimeIso(value) | Data::DurationIso(value) => {
            write!(row, "{value} ")
        }
        Data::Int(value) => write!(row, "{value} "),
        Data::Float(value) => write!(row, "{value} "),
        Data::Bool(value) => write!(row, "{value} "),
        Data::DateTime(value) if value.is_duration() => Ok(()),
        Data::DateTime(value) => {
            let (year, month, day, hour, minute, ..) = value.to_ymd_hms_milli();
            match (hour, minute) {
                (0, 0) => write!(row, "{year}-{month:02}-{day:02} "),
                _ => write!(row, "{year}-{month:02}-{day:02} {hour:02}:{minute:02} "),
            }
        }
    };
}
