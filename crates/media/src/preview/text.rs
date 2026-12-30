//! Plain text and code.

use super::languages;
use super::rich::{Document, Writer, markdown};
use super::until_full;
use crate::source::Source;
use crate::text::Stop;
use crate::text::plain::guess;
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE};
use gf_contracts::media::Preview;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, Instant};

/// What is shown of a file.
const SHOWN: u64 = 1 << 20;
/// What is read of formatted text. It is shown a part at a time.
const FORMATTED: u64 = 4 << 20;
/// The lines of longer files are not counted.
const COUNTED: u64 = 256 << 20;
/// Counting must not hold up the preview, for example of a file on a slow connection.
const PATIENCE: Duration = Duration::from_millis(200);

/// Returns the preview without its text, which is long, and the text. `None` for a file that
/// is not text, whatever its name says.
pub fn read(file: &mut Source, path: &Path) -> Result<Option<(Preview, String)>, Stop> {
    let mut bytes = Vec::new();
    file.by_ref().take(SHOWN).read_to_end(&mut bytes)?;
    let truncated = file.len() > SHOWN;
    let encoding = Encoding::for_bom(&bytes).map_or_else(|| guess(&bytes), |(found, _)| found);
    let text = decode(&bytes, encoding, truncated);
    if !is_text(&text) {
        return Ok(None);
    }
    let lines = match truncated {
        false => Some(lines_of(&text)),
        true => count(file, encoding)?,
    };
    let preview = Preview::Text {
        text: String::new(),
        language: languages::of(path).map(str::to_owned),
        encoding: encoding.name().to_owned(),
        lines,
        truncated,
        formatted: None,
        outline: vec![],
    };
    Ok(Some((preview, text)))
}

pub fn is_markdown(path: &Path) -> bool {
    languages::of(path) == Some("markdown")
}

/// Markdown as it is meant to look.
pub fn read_markdown(file: &mut Source, alive: &dyn Fn()) -> Result<Document, Stop> {
    let mut bytes = Vec::new();
    file.by_ref().take(FORMATTED).read_to_end(&mut bytes)?;
    let encoding = Encoding::for_bom(&bytes).map_or_else(|| guess(&bytes), |(found, _)| found);
    let text = decode(&bytes, encoding, file.len() > FORMATTED);
    let mut writer = Writer::new(alive);
    until_full(markdown::read(&text, &mut writer))?;
    Ok(writer.finish(None))
}

/// With `\n` at the end of every line. A character that is cut off at the end is left out.
pub fn decode(bytes: &[u8], encoding: &'static Encoding, cut: bool) -> String {
    let mut decoder = encoding.new_decoder();
    let longest = decoder.max_utf8_buffer_length(bytes.len());
    let mut text = String::with_capacity(longest.unwrap_or(bytes.len()));
    let _ = decoder.decode_to_string(bytes, &mut text, !cut);
    if text.contains('\r') {
        text = text.replace("\r\n", "\n").replace('\r', "\n");
    }
    text
}

/// Text has next to no control characters, and few that its encoding does not know.
pub fn is_text(text: &str) -> bool {
    const SAMPLE: usize = 64 << 10;
    let mut all = 0;
    let mut strange = 0;
    for c in text.chars().take(SAMPLE) {
        all += 1;
        // The escape character colours the output of programs.
        let usual = matches!(c, '\t' | '\n' | '\u{C}' | '\u{1B}');
        strange += usize::from(c == char::REPLACEMENT_CHARACTER || (c.is_control() && !usual));
    }
    strange * 50 <= all
}

/// Lines of a text; a line end at its end does not begin another one.
fn lines_of(text: &str) -> u32 {
    u32::try_from(text.lines().count()).unwrap_or(u32::MAX)
}

/// Counts the lines of the whole file without decoding it. `None` when that takes too long.
fn count(file: &mut Source, encoding: &'static Encoding) -> Result<Option<u32>, Stop> {
    if file.len() > COUNTED {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(0))?;
    let start = Instant::now();
    let mut block = vec![0; 256 << 10];
    let mut ends = 0_u32;
    // The code unit before; the one of a line end is `\r`, `\n` or both.
    let mut last = 0;
    loop {
        let mut length = 0;
        while length < block.len() {
            match file.read(&mut block[length..])? {
                0 => break,
                read => length += read,
            }
        }
        let part = &block[..length];
        let mut see = |unit: u16| {
            ends += u32::from(unit == 10 && last != 13) + u32::from(unit == 13);
            last = unit;
        };
        if encoding == UTF_16LE {
            let units = part.as_chunks().0.iter();
            units.for_each(|&unit| see(u16::from_le_bytes(unit)));
        } else if encoding == UTF_16BE {
            let units = part.as_chunks().0.iter();
            units.for_each(|&unit| see(u16::from_be_bytes(unit)));
        } else {
            ends += line_ends(part, last == 13);
            last = part.last().map_or(last, |&byte| byte.into());
        }
        if length < block.len() {
            return Ok(Some(ends + u32::from(!matches!(last, 10 | 13))));
        }
        if start.elapsed() > PATIENCE {
            return Ok(None);
        }
    }
}

/// Line ends in an encoding that contains ASCII. The compiler makes this many times faster than
/// looking at each byte in turn.
fn line_ends(part: &[u8], after_return: bool) -> u32 {
    let count = |of: u8| part.iter().map(|&byte| u32::from(byte == of)).sum::<u32>();
    let (feeds, returns) = (count(b'\n'), count(b'\r'));
    let begins = u32::from(after_return && part.starts_with(b"\n"));
    let pairs = match returns {
        0 => 0,
        _ => part.windows(2).map(|pair| u32::from(pair == b"\r\n")).sum(),
    };
    feeds + returns - pairs - begins
}

#[cfg(test)]
mod tests {
    use super::line_ends;

    #[test]
    fn every_kind_of_line_end_is_one() {
        assert_eq!(line_ends(b"a\nb\r\nc\rd\r\r\n\n", false), 6);
        // The pair was divided between two parts of the file.
        assert_eq!(line_ends(b"a\r", false) + line_ends(b"\nb\n", true), 2);
        assert_eq!(line_ends(b"", true), 0);
    }
}
