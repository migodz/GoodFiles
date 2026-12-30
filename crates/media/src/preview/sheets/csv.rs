//! Text whose values are separated by commas, semicolons, tabs or bars.

use super::number_of;
use crate::preview::text::{decode, is_text};
use crate::source::Source;
use crate::text::Stop;
use crate::text::plain::guess;
use encoding_rs::Encoding;
use gf_contracts::media::SheetCell;
use std::io::Read;
use std::ops::Range;

/// Read from the file. What follows is not shown.
const MOST_BYTES: u64 = 64 << 20;
/// Decides about the separator.
const SAMPLE: usize = 64 << 10;
const SEPARATORS: [u8; 4] = *b",;\t|";

pub struct Table {
    text: String,
    separator: u8,
    /// Where each row begins, and where the last one ends.
    starts: Vec<u32>,
    columns: u32,
}

impl Table {
    pub fn read(file: &mut Source) -> Result<Option<Self>, Stop> {
        let mut bytes = Vec::new();
        file.by_ref().take(MOST_BYTES).read_to_end(&mut bytes)?;
        let cut = file.len() > MOST_BYTES;
        let encoding = Encoding::for_bom(&bytes).map_or_else(|| guess(&bytes), |(found, _)| found);
        let text = decode(&bytes, encoding, cut);
        Ok(is_text(&text).then(|| Self::new(text)))
    }

    fn new(text: String) -> Self {
        // Excel writes and reads the separator like this.
        let named = text.strip_prefix("sep=").and_then(|rest| {
            let separator = *rest.as_bytes().first()?;
            (rest.as_bytes().get(1) == Some(&b'\n') && separator.is_ascii()).then_some(separator)
        });
        let first = named.map_or(0, |_| "sep=,\n".len());
        let separator = named.unwrap_or_else(|| separator(text.as_bytes()));
        let mut table = Self {
            text,
            separator,
            starts: vec![],
            columns: 0,
        };
        let mut at = first;
        while at < table.text.len() {
            table.starts.push(at as u32);
            let (end, columns) = table.scan(at, |_, _| {});
            table.columns = table.columns.max(columns);
            at = end;
        }
        table.starts.push(table.text.len() as u32);
        table
    }

    pub fn rows(&self) -> u32 {
        self.starts.len().saturating_sub(1) as u32
    }

    pub fn columns(&self) -> u32 {
        self.columns
    }

    /// Reads one row and returns where the next one begins and the number of values. A value
    /// is given with its quotes.
    fn scan<'a>(&'a self, start: usize, mut value: impl FnMut(&'a str, bool)) -> (usize, u32) {
        let bytes = self.text.as_bytes();
        let mut columns = 0;
        let mut at = start;
        loop {
            let begin = at;
            let quoted = bytes.get(at) == Some(&b'"');
            if quoted {
                at = end_of_quotes(bytes, at).unwrap_or(at);
            }
            while let Some(&byte) = bytes.get(at) {
                if byte == self.separator || byte == b'\n' {
                    break;
                }
                at += 1;
            }
            columns += 1;
            value(self.text.get(begin..at).unwrap_or(""), quoted);
            let end = bytes.get(at) != Some(&self.separator);
            at += 1;
            if end {
                return (at.min(bytes.len()), columns);
            }
        }
    }

    pub fn row(&self, row: u32, columns: &Range<u32>) -> Vec<SheetCell> {
        let mut cells = Vec::new();
        let row = row as usize;
        if row + 1 >= self.starts.len() {
            return cells;
        }
        let mut column = 0;
        self.scan(self.starts[row] as usize, |value, quoted| {
            column += 1;
            if !columns.contains(&(column - 1)) {
                return;
            }
            let inside = value.strip_prefix('"').filter(|_| quoted);
            let inside = inside.and_then(|value| value.trim_end().strip_suffix('"'));
            let text = match inside {
                Some(inside) => inside.replace("\"\"", "\""),
                None => value.trim().to_owned(),
            };
            cells.push(SheetCell {
                number: number_of(&text),
                text,
            });
        });
        cells
    }
}

/// Position after the closing quote. Two quotes stand for one. `None` when there is none, and
/// then the quote is an ordinary character, so that it does not swallow the rest of the file.
fn end_of_quotes(bytes: &[u8], start: usize) -> Option<usize> {
    /// Longer values are damage, not text.
    const LONGEST: usize = 1 << 20;
    let mut at = start + 1;
    let end = bytes.len().min(start + LONGEST);
    while at < end {
        match (bytes[at], bytes.get(at + 1)) {
            (b'"', Some(b'"')) => at += 2,
            (b'"', _) => return Some(at + 1),
            _ => at += 1,
        }
    }
    None
}

/// The one that gives most rows the same number of values, more than one.
fn separator(text: &[u8]) -> u8 {
    let sample = &text[..text.len().min(SAMPLE)];
    let score = |separator: u8| {
        let mut counts = Vec::new();
        let mut count = 0;
        let mut at = 0;
        while at < sample.len() && counts.len() < 100 {
            match sample[at] {
                b'"' => {
                    at = end_of_quotes(sample, at).unwrap_or(at + 1);
                    continue;
                }
                b'\n' => counts.push(std::mem::take(&mut count)),
                byte if byte == separator => count += 1,
                _ => {}
            }
            at += 1;
        }
        if count > 0 || counts.is_empty() {
            counts.push(count);
        }
        let first = counts[0];
        let alike = counts
            .iter()
            .filter(|count| **count == first && first > 0)
            .count();
        let any = counts.iter().filter(|count| **count > 0).count();
        (alike * 2 + any, first)
    };
    let mut best = (SEPARATORS[0], (0, 0));
    for separator in SEPARATORS {
        let score = score(separator);
        if score > best.1 {
            best = (separator, score);
        }
    }
    best.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<String> {
        let table = Table::new(text.to_owned());
        let show = |row| {
            let cells: Vec<_> = table
                .row(row, &(0..9))
                .into_iter()
                .map(|cell| cell.text)
                .collect();
            cells.join("|")
        };
        (0..table.rows()).map(show).collect()
    }

    #[test]
    fn values_are_separated_as_the_program_does() {
        for (text, expected) in [
            ("a,b\n1,2\n", vec!["a|b", "1|2"]),
            ("a;b\n1,5;2\n", vec!["a|b", "1,5|2"]),
            ("a\tb,c\n1\t2", vec!["a|b,c", "1|2"]),
            ("sep=;\na,b;c\n", vec!["a,b|c"]),
            ("a,\"b, \"\"c\"\"\nd\",e\n", vec!["a|b, \"c\"\nd|e"]),
            ("a,\"b\nc,d\n", vec!["a|\"b", "c|d"]),
            ("一,二,\n\n三", vec!["一|二|", "", "三"]),
            ("", vec![]),
        ] {
            assert_eq!(rows(text), expected, "{text:?}");
        }
    }

    #[test]
    fn numbers_can_be_added_up() {
        let table = Table::new("名称,\"1,234.5\",007\n".to_owned());
        let numbers: Vec<_> = table
            .row(0, &(0..9))
            .iter()
            .map(|cell| cell.number)
            .collect();
        assert_eq!(numbers, [None, Some(1234.5), None]);
        assert_eq!((table.rows(), table.columns()), (1, 3));
    }
}
