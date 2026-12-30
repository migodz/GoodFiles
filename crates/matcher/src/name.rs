use crate::tables::{TABLES, Tables};

/// A name prepared for matching. Fill the same one again to match many names without
/// allocating.
#[derive(Default, Clone)]
pub struct Name {
    pub(crate) cells: Vec<Cell>,
    /// Number of cells before the dot of the extension.
    pub(crate) stem: usize,
    /// First cell that is a letter, a digit or a Chinese character.
    pub(crate) first: usize,
    /// Whether any character has a reading.
    pub(crate) spoken: bool,
    /// Whether there are symbols that may be left out of a text.
    pub(crate) spaced: bool,
}

/// One character with everything that belongs to it, such as combining accents.
#[derive(Clone, Copy)]
pub(crate) struct Cell {
    /// Folded: lower case, simplified, half width, without accent.
    pub code: u32,
    pub readings: &'static [u16],
    /// Range in UTF-16 units.
    pub start: u32,
    pub end: u32,
    pub class: Class,
    /// A word starts here. Every Chinese character is a word of its own.
    pub word: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Lower,
    Upper,
    Digit,
    /// Chinese, Japanese and Korean characters.
    Ideograph,
    Symbol,
}

impl Cell {
    /// Whether pinyin and text may be typed without it.
    pub fn is_symbol(&self) -> bool {
        self.class == Class::Symbol
    }

    pub fn is_letter(&self) -> bool {
        matches!(self.class, Class::Lower | Class::Upper)
    }
}

/// Which letters, digits and characters a name contains, in 64 bits. Kept in an index, it rules
/// out most names without reading them, see [`crate::Query::may_match`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Fingerprint(pub u64);

impl Fingerprint {
    pub(crate) fn add(&mut self, code: u32) {
        let bit = match code {
            0x61..=0x7A => code - 0x61,
            0x30..=0x39 => 26 + code - 0x30,
            _ => 36 + (code.wrapping_mul(0x9E37_79B1) >> 16) % 28,
        };
        self.0 |= 1 << bit;
    }

    /// Whether another one has everything that this one has.
    pub(crate) fn is_in(self, other: Self) -> bool {
        self.0 & !other.0 == 0
    }
}

impl Name {
    pub fn new(text: &str) -> Self {
        let mut name = Self::default();
        name.set(text);
        name
    }

    pub fn set(&mut self, text: &str) {
        self.fill(text.chars().map(u32::from));
    }

    /// For names as Windows stores them, which may contain unpaired surrogates.
    pub fn set_wide(&mut self, text: &[u16]) {
        self.fill(
            char::decode_utf16(text.iter().copied()).map(|unit| match unit {
                Ok(c) => u32::from(c),
                Err(error) => u32::from(error.unpaired_surrogate()),
            }),
        );
    }

    fn fill(&mut self, codes: impl Iterator<Item = u32>) {
        self.cells.clear();
        self.spoken = false;
        let tables = &*TABLES;
        let mut at = 0;
        let mut before = Class::Symbol;
        for code in codes {
            let start = at;
            at += if code > 0xFFFF { 2 } else { 1 };
            if code >= 0x80 && is_mark(code) {
                if let Some(last) = self.cells.last_mut() {
                    last.end = at;
                }
                continue;
            }
            let (class, folded, readings) = match ASCII.get(code as usize) {
                Some(&(class, folded)) => (class, u32::from(folded), &[][..]),
                None => read(tables, code),
            };
            self.spoken |= !readings.is_empty();
            // `PDFReader`: the word starts at the last capital letter.
            if class == Class::Lower
                && let [.., first, second] = &mut self.cells[..]
                && (first.class, second.class) == (Class::Upper, Class::Upper)
            {
                second.word = true;
            }
            let word = match class {
                Class::Ideograph | Class::Symbol => true,
                Class::Lower => !matches!(before, Class::Lower | Class::Upper),
                _ => before != class,
            };
            self.cells.push(Cell {
                code: folded,
                readings,
                start,
                end: at,
                class,
                word,
            });
            before = class;
        }
        self.stem = self.stem_len();
        self.first = self
            .cells
            .iter()
            .position(|cell| !cell.is_symbol())
            .unwrap_or(0);
        let after_first = self.cells.get(1..self.stem).unwrap_or(&[]);
        self.spaced = after_first.iter().any(Cell::is_symbol);
    }

    fn stem_len(&self) -> usize {
        const LONGEST: usize = 10;
        let cells = &self.cells;
        let extension = cells
            .iter()
            .rev()
            .take(LONGEST + 1)
            .take_while(|cell| cell.code < 0x80 && !cell.is_symbol())
            .count();
        match cells.len().checked_sub(extension + 1) {
            // `V2.1` has none.
            Some(dot @ 1..)
                if (1..=LONGEST).contains(&extension)
                    && cells[dot].code == u32::from('.')
                    && cells[dot + 1..]
                        .iter()
                        .any(|cell| cell.class != Class::Digit) =>
            {
                dot
            }
            _ => cells.len(),
        }
    }

    pub fn fingerprint(&self) -> Fingerprint {
        let mut all = Fingerprint::default();
        for cell in &self.cells {
            all.add(cell.code);
            for &reading in cell.readings {
                for spelling in &TABLES.syllables[reading as usize].spellings {
                    spelling
                        .iter()
                        .for_each(|&letter| all.add(u32::from(letter)));
                }
            }
        }
        all
    }
}

/// Class and folded code of the characters that make up most names.
const ASCII: [(Class, u8); 128] = {
    let mut all = [(Class::Symbol, 0); 128];
    let mut byte = 0u8;
    while byte < 128 {
        let class = match byte {
            b'a'..=b'z' => Class::Lower,
            b'A'..=b'Z' => Class::Upper,
            b'0'..=b'9' => Class::Digit,
            _ => Class::Symbol,
        };
        all[byte as usize] = (class, byte.to_ascii_lowercase());
        byte += 1;
    }
    all
};

/// The form in which a character is compared, nothing for an accent on its own.
pub(crate) fn fold(c: char) -> Option<u32> {
    let code = u32::from(c);
    (!is_mark(code)).then(|| read(&TABLES, code).1)
}

/// Class, folded code and readings of a character.
fn read(tables: &'static Tables, code: u32) -> (Class, u32, &'static [u16]) {
    let code = match code {
        0xA0 | 0x2000..=0x200A | 0x202F | 0x3000 => 0x20,
        0xFF01..=0xFF5E => code - 0xFEE0,
        // Typographic apostrophes.
        0x2018 | 0x2019 => 0x27,
        _ => code,
    };
    if let Some(&(class, folded)) = ASCII.get(code as usize) {
        return (class, u32::from(folded), &[]);
    }
    let readings = tables.readings(code);
    let simplified = tables.simplified(code);
    if !readings.is_empty() || simplified != code {
        return (Class::Ideograph, simplified, readings);
    }
    let Some(c) = char::from_u32(code) else {
        return (Class::Symbol, code, &[]);
    };
    let class = match code {
        // Kana, rare Chinese characters, Hangul.
        0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0x20000.. => {
            Class::Ideograph
        }
        _ if c.is_uppercase() => Class::Upper,
        _ if c.is_alphabetic() => Class::Lower,
        _ if c.is_numeric() => Class::Digit,
        _ => Class::Symbol,
    };
    let lower = c.to_lowercase().next().unwrap_or(c);
    (class, tables.base(u32::from(lower)), &[])
}

/// Combining marks and other characters that take no space of their own.
fn is_mark(code: u32) -> bool {
    matches!(
        code,
        0x300..=0x36F
            | 0x200B..=0x200F
            // Voiced sounds of kana.
            | 0x3099 | 0x309A | 0xFF9E | 0xFF9F
            | 0xFE00..=0xFE0F
            | 0xFEFF
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded(text: &str) -> String {
        let name = Name::new(text);
        name.cells
            .iter()
            .filter_map(|cell| char::from_u32(cell.code))
            .collect()
    }

    /// The first letters of the words.
    fn words(text: &str) -> String {
        let name = Name::new(text);
        let words = name.cells.iter().filter(|c| c.word && !c.is_symbol());
        words.filter_map(|c| char::from_u32(c.code)).collect()
    }

    #[test]
    fn characters_are_folded_one_by_one() {
        assert_eq!(folded("ＡＢc　１"), "abc 1");
        assert_eq!(folded("Café Łódź für"), "cafe lodz fur");
        assert_eq!(folded("Nguyễn Phở ￥5\u{A0}я Й"), "nguyen pho ¥5 я и");
        // The accent is a character of its own, as on other systems.
        assert_eq!(folded("Cafe\u{301}.txt"), "cafe.txt");
        for guide in ["ガイド", "ｶﾞｲﾄﾞ", "カ\u{3099}イト\u{3099}"] {
            assert_eq!(folded(guide), "カイト");
        }
        assert_eq!(folded("專案資料"), "专案资料");
    }

    #[test]
    fn words_start_after_separators_and_at_capital_letters() {
        assert_eq!(words("my_file-v3 final"), "mfv3f");
        assert_eq!(words("GoodFilesSetup"), "gfs");
        assert_eq!(words("PDFReader"), "pr");
        assert_eq!(words("画册V3终稿"), "画册v3终稿");
    }

    #[test]
    fn only_a_short_plain_end_is_an_extension() {
        let stem = |text| Name::new(text).stem;
        assert_eq!(stem("画册.pdf"), 2);
        assert_eq!(stem("a.tar.gz"), 5);
        for whole in [
            "",
            ".gitignore",
            "v1.2 方案",
            "报告.",
            "资料",
            "a.verylongending",
        ] {
            assert_eq!(stem(whole), whole.chars().count(), "{whole}");
        }
    }

    #[test]
    fn unpaired_surrogates_are_characters_like_any_other() {
        let mut name = Name::default();
        name.set_wide(&[0xD800, 0x61, 0xD83D, 0xDE00]);
        let ends: Vec<u32> = name.cells.iter().map(|cell| cell.end).collect();
        assert_eq!(ends, [1, 2, 4]);
        assert_eq!(name.cells[0].code, 0xD800);
    }
}
