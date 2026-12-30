//! Rich Text Format.

use super::zipped::cut;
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
    "themedata",
    "datastore",
    "xmlnstbl",
    "nonshppict",
    "ftnsep",
    "ftnsepc",
    "ftncn",
    "aftnsep",
    "aftnsepc",
    "aftncn",
    // Text boxes, once more for old readers.
    "shprslt",
];

#[derive(Clone)]
struct Group {
    unwanted: bool,
    fonts: bool,
    /// A drawing, of which only the text counts.
    drawing: bool,
    /// Text that was deleted while changes were being recorded.
    deleted: bool,
    font: i32,
    /// Bytes that follow each `\u` for old readers.
    replaced: usize,
}

/// A group with contents of its own in the middle of a paragraph.
#[derive(PartialEq)]
enum Aside {
    /// Notes, comments and text boxes, which follow the paragraph.
    Note,
    Margin,
    /// What a field shall show, such as `HYPERLINK "…"`.
    Field,
}

struct Reader<'a, 'b> {
    text: &'a mut Text<'b>,
    paragraph: String,
    /// Those that are open, with the number of groups and the paragraph around each.
    asides: Vec<(Aside, usize, String)>,
    /// Paragraphs that follow the outermost one.
    waiting: Vec<String>,
    /// Characters of one or two bytes that are not decoded yet.
    pending: Vec<u8>,
    groups: Vec<Group>,
    now: Group,
    fonts: HashMap<i32, &'static Encoding>,
    default_font: i32,
    default: &'static Encoding,
    /// The next word is one that a reader may not know.
    optional: bool,
    /// Replacements that are still to be left out.
    skip: usize,
    high: Option<u16>,
}

pub fn read(file: impl Read, text: &mut Text) -> Result<(), Stop> {
    let (bytes, more) = cut(file, MOST_BYTES)?;
    text.truncated |= more;
    let mut reader = Reader {
        text,
        paragraph: String::new(),
        asides: vec![],
        waiting: vec![],
        pending: vec![],
        groups: vec![],
        now: Group {
            unwanted: false,
            fonts: false,
            drawing: false,
            deleted: false,
            font: 0,
            replaced: 1,
        },
        fonts: HashMap::new(),
        default_font: 0,
        default: encoding_rs::WINDOWS_1252,
        optional: false,
        skip: 0,
        high: None,
    };
    let mut rest = bytes.as_slice();
    let mut left = rest.len();
    while let Some((&first, after)) = rest.split_first() {
        // Pictures are long and add nothing.
        if left - rest.len() > 1 << 20 {
            left = rest.len();
            (reader.text.alive)();
        }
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
                reader.close_asides(reader.groups.len())?;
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
    reader.flush();
    // Whole documents close every group.
    reader.text.damaged |= !reader.groups.is_empty();
    reader.close_asides(0)?;
    reader.end_paragraph()
}

impl Reader<'_, '_> {
    fn silent(&self) -> bool {
        self.now.unwanted || self.now.drawing || self.now.deleted
    }

    fn byte(&mut self, byte: u8) {
        if self.skip > 0 {
            self.skip -= 1;
        } else if !self.silent() {
            self.pending.push(byte);
        }
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() {
            let encoding = self.fonts.get(&self.now.font).copied();
            let encoding = encoding.unwrap_or(self.default);
            let (decoded, _) = encoding.decode_without_bom_handling(&self.pending);
            self.paragraph.push_str(&decoded);
            self.pending.clear();
        }
    }

    fn put(&mut self, c: char) {
        self.flush();
        if !self.silent() {
            self.paragraph.push(c);
        }
    }

    fn begin_aside(&mut self, aside: Aside) {
        self.flush();
        self.now.drawing = false;
        let outer = std::mem::take(&mut self.paragraph);
        self.asides.push((aside, self.groups.len(), outer));
    }

    /// Ends those that lie in the group that is now the innermost, given by the number of open
    /// groups.
    fn close_asides(&mut self, groups: usize) -> Result<(), Stop> {
        while self.asides.last().is_some_and(|(_, at, _)| *at >= groups) {
            // Not every program ends the last paragraph of a note.
            self.end_paragraph()?;
            let Some((aside, _, outer)) = self.asides.pop() else {
                break;
            };
            let contents = std::mem::replace(&mut self.paragraph, outer);
            match aside {
                Aside::Field => self.paragraph.push_str(ruby_base(&contents).unwrap_or("")),
                Aside::Margin if self.asides.is_empty() && self.paragraph.trim().is_empty() => {
                    self.end_paragraph()?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn end_paragraph(&mut self) -> Result<(), Stop> {
        self.flush();
        match self.asides.last() {
            Some((Aside::Field, ..)) => {}
            Some(_) => self.waiting.push(std::mem::take(&mut self.paragraph)),
            None => {
                self.text.add(&self.paragraph)?;
                self.paragraph.clear();
                for paragraph in self.waiting.drain(..) {
                    self.text.add(&paragraph)?;
                }
            }
        }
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
                b'*' => self.optional = true,
                b'~' => self.put(' '),
                b'_' => self.put('-'),
                b'\r' | b'\n' if !self.silent() => self.end_paragraph()?,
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
        let optional = std::mem::take(&mut self.optional);
        if UNWANTED.contains(&word) {
            self.now.unwanted = true;
            self.now.fonts = word == "fonttbl";
            return Ok(rest);
        }
        match (word, number) {
            ("bin", Some(length)) => {
                let length = usize::try_from(length).unwrap_or(0);
                return Ok(rest.get(length..).unwrap_or(&[]));
            }
            ("footnote" | "annotation" | "shptxt" | "dptxbxtext", _) if !self.now.unwanted => {
                self.begin_aside(Aside::Note);
            }
            (
                "header" | "headerl" | "headerr" | "headerf" | "footer" | "footerl" | "footerr"
                | "footerf",
                _,
            ) if !self.now.unwanted => self.begin_aside(Aside::Margin),
            ("fldinst", _) if !self.now.unwanted => self.begin_aside(Aside::Field),
            ("shpinst" | "do", _) if optional => self.now.drawing = true,
            _ if optional => self.now.unwanted = true,
            ("u", Some(code)) => {
                // Written as a signed number of 16 bits.
                self.unit(code as u16);
                self.skip = self.now.replaced;
            }
            ("uc", Some(count)) => self.now.replaced = usize::try_from(count).unwrap_or(1),
            ("ansicpg", Some(page)) => self.default = code_page(page).unwrap_or(self.default),
            ("mac", _) => self.default = encoding_rs::MACINTOSH,
            ("deff", Some(font)) => {
                self.default_font = font;
                self.now.font = font;
            }
            ("f", Some(font)) => {
                self.flush();
                self.now.font = font;
            }
            ("plain", _) => {
                self.flush();
                self.now.font = self.default_font;
                self.now.deleted = false;
            }
            ("deleted", _) => {
                self.flush();
                self.now.deleted = number != Some(0);
            }
            ("fcharset" | "cpg", Some(number)) if self.now.fonts => {
                let encoding = match word {
                    "cpg" => code_page(number),
                    _ => character_set(number),
                };
                if let Some(encoding) = encoding {
                    self.fonts.insert(self.now.font, encoding);
                }
            }
            ("par" | "page" | "sect" | "row" | "cell" | "nestcell", _) if !self.silent() => {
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

/// Word keeps characters with their reading above them as a formula, such as
/// `EQ \o\ad(\s\up 9(reading),characters)`, which shows the only text that there is.
pub fn ruby_base(field: &str) -> Option<&str> {
    let formula = field.trim_start().strip_prefix("EQ")?;
    let (_, raised) = formula.split_once("\\up")?;
    let start = raised.find('(')?;
    let mut depth = 0;
    let end = raised[start..].char_indices().find(|(_, c)| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        depth == 0
    })?;
    let base = raised[start + end.0 + 1..].strip_prefix([',', ';'])?;
    Some(&base[..base.rfind(')')?])
}

pub fn code_page(page: i32) -> Option<&'static Encoding> {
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

    /// As Word writes them.
    #[test]
    fn notes_comments_and_text_boxes_follow_their_paragraph() {
        let rtf = br"{\rtf1\ansi{\header\pard top}{\footerr bottom\par}wo{\super\chftn{\footnote
\pard{\chftn} foot\par second}}rd{\*\atnid GF}{\*\atnauthor Name}\chatn{\*\annotation
{\*\atndate 1}{\*\atnref 2}remark}s{\shp{\*\shpinst\shpleft1{\sp{\sn a}{\sv 2}}
{\shptxt box\par more\par}}{\shprslt{\*\do{\dptxbxtext box\par more\par}}}}!\par
{\*\do\dobxcolumn{\dptxbx{\dptxbxtext old}}}end}";
        assert_eq!(
            lines(rtf),
            [
                "top", "bottom", "words!", "foot", "second", "remark", "box", "more", "end", "old"
            ]
        );
    }

    #[test]
    fn deleted_text_hyphens_and_default_fonts() {
        let rtf = br"{\rtf1\ansi\ansicpg1252\deff1{\fonttbl{\f0 Arial;}{\f1\fcharset134 SimSun;}
{\f2\fcharset0\cpg1251 Old;}}\'d6\'d0\f0\'e9\plain\'ce\'c4\par
keep{\deleted gone\par gone}\deleted gone\deleted0  it\par co\-op\_x\~y\par\f2\'e9\par
{\field{\*\fldinst{ EQ \\* jc2 \\* hps10 \\o\\ad(\\s\\up 9(\u12363?(a)),\u28450?(b))}}{\fldrslt}}!}";
        let expected = ["中é文", "keep it", "coop-x y", "й", "漢(b)!"];
        assert_eq!(lines(rtf), expected);
        assert_eq!(ruby_base("HYPERLINK x"), None);
        assert_eq!(ruby_base(r"EQ \o\ad(\s\up 9((,漢)"), None);
    }

    #[test]
    fn damaged_files_do_not_hang_or_fail() {
        for rtf in [
            &br"{\rtf1 \"[..],
            br"{\rtf1 \'",
            br"{\rtf1\bin-5 a",
            br"{\rtf1 }}}}",
            br"{\rtf1\u",
            br"{\rtf1{\footnote{\footnote a}{\header",
            br"}{\footnote",
        ] {
            lines(rtf);
        }
        lines(&b"{\\rtf1".repeat(100_000));
    }
}
