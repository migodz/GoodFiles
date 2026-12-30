//! Rich Text Format.

use super::{Stop, Text};
use encoding_rs::Encoding;
use std::collections::HashMap;
use std::io::Read;

const MOST_BYTES: u64 = 256 << 20;
const DEEPEST: usize = 10_000;

/// Groups whose contents are not text of the document. Those that a reader may not know are
/// marked with `\*`.
const UNWANTED: &[&str] = &[
    "fonttbl",
    "colortbl",
    "stylesheet",
    "info",
    "pict",
    "object",
    "filetbl",
    "listtable",
    "revtbl",
    "fldinst",
    "themedata",
    "datastore",
    "xmlnstbl",
    "nonshppict",
];

#[derive(Clone)]
struct Group {
    unwanted: bool,
    fonts: bool,
    encoding: Option<&'static Encoding>,
    font: i32,
    /// Bytes that follow each `\u` for old readers.
    replaced: usize,
}

struct Reader<'a, 'b> {
    text: &'a mut Text<'b>,
    paragraph: String,
    /// Characters of one or two bytes that are not decoded yet.
    pending: Vec<u8>,
    groups: Vec<Group>,
    now: Group,
    fonts: HashMap<i32, &'static Encoding>,
    default: &'static Encoding,
    /// Replacements that are still to be left out.
    skip: usize,
    high: Option<u16>,
}

pub fn read(file: impl Read, text: &mut Text) -> Result<(), Stop> {
    let mut bytes = Vec::new();
    file.take(MOST_BYTES).read_to_end(&mut bytes)?;
    let mut reader = Reader {
        text,
        paragraph: String::new(),
        pending: vec![],
        groups: vec![],
        now: Group {
            unwanted: false,
            fonts: false,
            encoding: None,
            font: 0,
            replaced: 1,
        },
        fonts: HashMap::new(),
        default: encoding_rs::WINDOWS_1252,
        skip: 0,
        high: None,
    };
    let mut rest = bytes.as_slice();
    while let Some((&first, after)) = rest.split_first() {
        rest = after;
        match first {
            b'{' => {
                reader.flush();
                reader.skip = 0;
                if reader.groups.len() < DEEPEST {
                    reader.groups.push(reader.now.clone());
                }
            }
            b'}' => {
                reader.flush();
                reader.skip = 0;
                match reader.groups.pop() {
                    Some(group) => reader.now = group,
                    None => break,
                }
            }
            b'\\' => rest = reader.control(after)?,
            b'\r' | b'\n' => {}
            byte => reader.byte(byte),
        }
    }
    reader.end_paragraph()
}

impl Reader<'_, '_> {
    fn byte(&mut self, byte: u8) {
        if self.skip > 0 {
            self.skip -= 1;
        } else if !self.now.unwanted {
            self.pending.push(byte);
        }
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() {
            let font = self.fonts.get(&self.now.font).copied();
            let encoding = self.now.encoding.or(font).unwrap_or(self.default);
            let (decoded, _) = encoding.decode_without_bom_handling(&self.pending);
            self.paragraph.push_str(&decoded);
            self.pending.clear();
        }
    }

    fn put(&mut self, c: char) {
        self.flush();
        if !self.now.unwanted {
            self.paragraph.push(c);
        }
    }

    fn end_paragraph(&mut self) -> Result<(), Stop> {
        self.flush();
        self.text.add(&self.paragraph)?;
        self.paragraph.clear();
        Ok(())
    }

    /// Reads what follows a backslash and returns the rest.
    fn control<'c>(&mut self, bytes: &'c [u8]) -> Result<&'c [u8], Stop> {
        let Some((&first, after)) = bytes.split_first() else {
            return Ok(bytes);
        };
        if !first.is_ascii_alphabetic() {
            match first {
                b'\'' => {
                    let digits = after.get(..2).and_then(|two| std::str::from_utf8(two).ok());
                    let byte = digits.and_then(|two| u8::from_str_radix(two, 16).ok());
                    if let Some(byte) = byte {
                        self.byte(byte);
                        return Ok(&after[2..]);
                    }
                }
                b'*' => self.now.unwanted = true,
                b'~' => self.put(' '),
                b'_' => self.put('-'),
                b'\r' | b'\n' => self.end_paragraph()?,
                b'{' | b'}' | b'\\' => self.byte(first),
                _ => {}
            }
            return Ok(after);
        }
        let letters = bytes.iter().take_while(|byte| byte.is_ascii_alphabetic());
        let (word, rest) = bytes.split_at(letters.count());
        let sign = usize::from(rest.first() == Some(&b'-'));
        let digits = rest[sign..].iter().take_while(|byte| byte.is_ascii_digit());
        let (number, rest) = rest.split_at(sign + digits.count());
        let number = std::str::from_utf8(number).ok();
        let number = number.and_then(|number| number.parse::<i32>().ok());
        let rest = rest.strip_prefix(b" ").unwrap_or(rest);
        let word = std::str::from_utf8(word).unwrap_or("");
        if UNWANTED.contains(&word) {
            self.now.unwanted = true;
            self.now.fonts = word == "fonttbl";
            return Ok(rest);
        }
        match (word, number) {
            ("u", Some(code)) => {
                // Written as a signed number of 16 bits.
                self.unit(code as u16);
                self.skip = self.now.replaced;
            }
            ("uc", Some(count)) => self.now.replaced = usize::try_from(count).unwrap_or(1),
            ("bin", Some(length)) => {
                let length = usize::try_from(length).unwrap_or(0);
                return Ok(rest.get(length..).unwrap_or(&[]));
            }
            ("ansicpg", Some(page)) => self.default = code_page(page).unwrap_or(self.default),
            ("f", Some(font)) => {
                self.flush();
                self.now.font = font;
            }
            ("fcharset", Some(set)) if self.now.fonts => {
                if let Some(encoding) = character_set(set) {
                    self.fonts.insert(self.now.font, encoding);
                }
            }
            ("par" | "page" | "sect" | "row" | "cell" | "nestcell", _) if !self.now.unwanted => {
                self.end_paragraph()?;
            }
            ("line" | "tab" | "emspace" | "enspace", _) => self.put(' '),
            ("emdash", _) => self.put('—'),
            ("endash", _) => self.put('–'),
            ("lquote", _) => self.put('‘'),
            ("rquote", _) => self.put('’'),
            ("ldblquote", _) => self.put('“'),
            ("rdblquote", _) => self.put('”'),
            ("bullet", _) => self.put('•'),
            _ => {}
        }
        Ok(rest)
    }

    fn unit(&mut self, unit: u16) {
        let high = self.high.take();
        let units = match (high, unit) {
            (_, 0xD800..=0xDBFF) => {
                self.high = Some(unit);
                return;
            }
            (Some(high), 0xDC00..=0xDFFF) => vec![high, unit],
            _ => vec![unit],
        };
        for c in char::decode_utf16(units).flatten() {
            self.put(c);
        }
    }
}

fn code_page(page: i32) -> Option<&'static Encoding> {
    let label = match page {
        65001 => "utf-8".to_owned(),
        932 => "shift_jis".to_owned(),
        936 => "gbk".to_owned(),
        949 => "euc-kr".to_owned(),
        950 => "big5".to_owned(),
        874 => "windows-874".to_owned(),
        page => format!("windows-{page}"),
    };
    Encoding::for_label(label.as_bytes())
}

/// Values of `lfCharSet`.
fn character_set(set: i32) -> Option<&'static Encoding> {
    code_page(match set {
        128 => 932,
        129 => 949,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        0 => 1252,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::collect;
    use super::*;

    fn lines(rtf: &[u8]) -> Vec<String> {
        let found = collect(|text| read(rtf, text)).unwrap();
        found.into_iter().map(|(text, _)| text).collect()
    }

    #[test]
    fn text_of_every_notation_is_read() {
        let rtf = br"{\rtf1\ansi\ansicpg1252{\fonttbl{\f0 Arial;}{\f1\fcharset134 SimSun;}}
{\info{\title Secret}}{\*\generator Word;}\f0 Caf\'e9 \{5\}\par
\f1\'d6\'d0\'ce\'c4\f0  text\par
\uc1\u20013?\u-10179?\u-8704?{\uc0\u25991}\line next{\field{\*\fldinst HYPERLINK x}{\fldrslt link}}\cell
{\pict\bin3 }}}}last}";
        assert_eq!(
            lines(rtf),
            ["Café {5}", "中文 text", "中😀文 nextlink", "last"]
        );
    }

    #[test]
    fn damaged_files_do_not_hang_or_fail() {
        for rtf in [
            &br"{\rtf1 \"[..],
            br"{\rtf1 \'",
            br"{\rtf1\bin-5 a",
            br"{\rtf1 }}}}",
            br"{\rtf1\u",
        ] {
            lines(rtf);
        }
        lines(&b"{\\rtf1".repeat(100_000));
    }
}
