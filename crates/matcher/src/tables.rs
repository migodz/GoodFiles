//! Readings and simplified forms of Chinese characters, from `data/`.

use std::sync::LazyLock;

const FIRST: u32 = 0x3400;
const LAST: u32 = 0x9FFF;
/// Characters of half and full width.
const WIDTHS: std::ops::RangeInclusive<u32> = 0xFF00..=0xFFFF;

pub static TABLES: LazyLock<Tables> = LazyLock::new(Tables::load);

/// Only needed to explain a match, never to find one.
pub static TONES: LazyLock<Tones> = LazyLock::new(Tones::load);

pub struct Tables {
    pub syllables: Vec<Syllable>,
    /// Numbers of syllables, character by character, the usual reading first.
    pool: Vec<u16>,
    /// Where the readings of each character from `FIRST` to `LAST` start in `pool`.
    starts: Vec<u16>,
    /// The same for all other characters, in ascending order: code, start, end.
    others: Vec<(u32, u16, u16)>,
    /// Simplified form of each character from `FIRST` to `LAST`.
    simplified: Vec<u16>,
    /// What characters below `FIRST` and of half or full width become without accent, in the
    /// usual width.
    bases: Vec<u16>,
}

/// The readings with their tones.
pub struct Tones {
    /// Of each syllable.
    forms: Vec<Vec<&'static str>>,
    /// Which one a character has: syllable and number of the form, by the places of
    /// [`Tables::place`].
    pool: Vec<(u16, u8)>,
}

/// The lines of `pinyin.txt`: a syllable and its characters, each with whether this is not its
/// usual reading.
fn syllables() -> impl Iterator<Item = (&'static str, impl Iterator<Item = (u32, bool)>)> {
    let lines = include_str!("../data/pinyin.txt").lines();
    lines.filter_map(|line| {
        let (syllable, characters) = line.split_once(' ')?;
        let mut other = false;
        let characters = characters.chars().filter_map(move |c| {
            other |= c == ' ';
            (c != ' ').then_some((u32::from(c), other))
        });
        Some((syllable, characters))
    })
}

pub struct Syllable {
    /// Ways to type it, `v` for `ü`. The usual one comes first.
    pub spellings: Vec<Vec<u8>>,
}

impl Tables {
    fn load() -> Self {
        let mut all = vec![];
        // Code, whether this is not the usual reading, syllable.
        let mut readings: Vec<(u32, bool, u16)> = vec![];
        for (number, (syllable, characters)) in (0..).zip(syllables()) {
            readings.extend(characters.map(|(code, other)| (code, other, number)));
            all.push(Syllable::new(syllable));
        }
        readings.sort_unstable();

        let mut starts = Vec::with_capacity((LAST - FIRST + 2) as usize);
        let mut others: Vec<(u32, u16, u16)> = vec![];
        for (i, &(code, ..)) in readings.iter().enumerate() {
            let i = i as u16;
            if let Some(index) = dense(code) {
                while starts.len() <= index {
                    starts.push(i);
                }
            } else {
                match others.last_mut() {
                    Some(last) if last.0 == code => last.2 = i + 1,
                    _ => others.push((code, i, i + 1)),
                }
            }
        }
        // Where the characters from `FIRST` to `LAST` end.
        let end = readings.partition_point(|&(code, ..)| code <= LAST) as u16;
        starts.resize((LAST - FIRST + 2) as usize, end);

        let mut simplified: Vec<u16> = (FIRST..=LAST).map(|code| code as u16).collect();
        for line in include_str!("../data/simplified.txt").lines() {
            let mut pair = line.chars().map(u32::from);
            if let (Some(from), Some(to)) = (pair.next(), pair.next())
                && let Some(index) = dense(from)
            {
                simplified[index] = to as u16;
            }
        }
        let mut bases: Vec<u16> = (0..FIRST).chain(WIDTHS).map(|code| code as u16).collect();
        for line in include_str!("../data/accents.txt").lines() {
            if let Some((base, accented)) = line.split_once(' ') {
                let base = base.chars().next().map_or(0, u32::from);
                for index in accented.chars().filter_map(|c| base_index(u32::from(c))) {
                    bases[index] = base as u16;
                }
            }
        }
        Self {
            bases,
            syllables: all,
            pool: readings.into_iter().map(|(.., number)| number).collect(),
            starts,
            others,
            simplified,
        }
    }

    /// Numbers of the syllables that a character can be read as.
    pub fn readings(&self, code: u32) -> &[u16] {
        if let Some(index) = dense(code) {
            return &self.pool[self.starts[index] as usize..self.starts[index + 1] as usize];
        }
        self.others
            .binary_search_by_key(&code, |other| other.0)
            .map_or(&[], |i| {
                let (_, start, end) = self.others[i];
                &self.pool[start as usize..end as usize]
            })
    }

    /// Where a reading stands among those of all characters. `readings` are those that
    /// [`Tables::readings`] returned, so the character need not be known.
    pub fn place(&self, readings: &[u16], index: usize) -> Option<usize> {
        self.pool.element_offset(readings.get(index)?)
    }

    /// Without accent, in the usual width.
    pub fn base(&self, code: u32) -> u32 {
        base_index(code).map_or(code, |index| u32::from(self.bases[index]))
    }

    pub fn simplified(&self, code: u32) -> u32 {
        dense(code).map_or(code, |index| u32::from(self.simplified[index]))
    }
}

impl Tones {
    fn load() -> Self {
        let mut forms = vec![];
        // In the order of the tables, with the number of the form at the end.
        let mut readings: Vec<(u32, bool, u16, u8)> = vec![];
        let lines = include_str!("../data/tones.txt").lines();
        for (number, ((_, characters), line)) in (0..).zip(syllables().zip(lines)) {
            let mut fields: Vec<&str> = line.split(' ').collect();
            let digits = fields.pop().unwrap_or_default().bytes();
            let characters = characters.zip(digits);
            readings.extend(
                characters.map(|((code, other), digit)| (code, other, number, digit - b'0')),
            );
            forms.push(fields);
        }
        readings.sort_unstable();
        Self {
            forms,
            pool: readings
                .into_iter()
                .map(|(.., n, form)| (n, form))
                .collect(),
        }
    }

    /// The reading at a place that [`Tables::place`] returned.
    pub fn reading(&self, place: usize) -> &'static str {
        let (syllable, form) = self.pool[place];
        self.forms[syllable as usize][form as usize]
    }
}

fn dense(code: u32) -> Option<usize> {
    (FIRST..=LAST)
        .contains(&code)
        .then(|| (code - FIRST) as usize)
}

fn base_index(code: u32) -> Option<usize> {
    let index = if code < FIRST {
        code
    } else {
        WIDTHS
            .contains(&code)
            .then(|| FIRST + code - WIDTHS.start())?
    };
    Some(index as usize)
}

impl Syllable {
    fn new(usual: &str) -> Self {
        let mut spellings = vec![usual.as_bytes().to_vec()];
        // `ü` has no key; passports write `yu`, and many input methods accept `lue` and `nue`.
        match usual {
            "lv" => spellings.push(b"lyu".to_vec()),
            "nv" => spellings.push(b"nyu".to_vec()),
            "lve" => spellings.push(b"lue".to_vec()),
            "nve" => spellings.push(b"nue".to_vec()),
            _ => {}
        }
        Self { spellings }
    }
}

/// Length of the initial with which a spelling can be shortened: `zh` or just `z`.
pub fn initial_len(spelling: &[u8]) -> usize {
    match spelling {
        [b'z' | b'c' | b's', b'h', ..] => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(c: char) -> Vec<&'static str> {
        let readings = TABLES.readings(u32::from(c)).iter();
        readings
            .map(|&i| std::str::from_utf8(&TABLES.syllables[i as usize].spellings[0]).unwrap())
            .collect()
    }

    #[test]
    fn characters_have_all_their_modern_readings() {
        assert_eq!(read('重'), ["zhong", "chong"]);
        assert_eq!(read('绿'), ["lv", "lu"]);
        assert_eq!(read('〇'), ["ling"]);
        assert_eq!(read('龥'), ["yu"]);
        // In the standard list of 2013, beyond the first 65,536 characters.
        assert_eq!(read('𬭎'), ["hong"]);
        for c in ['a', 'あ', '。', '\u{33FF}', '\u{A000}', '\u{2A700}'] {
            assert!(read(c).is_empty(), "{c}");
        }
    }

    #[test]
    fn every_reading_has_its_tone() {
        assert_eq!(TONES.pool.len(), TABLES.pool.len());
        for (place, &number) in TABLES.pool.iter().enumerate() {
            let toned = TONES.reading(place);
            let mut letters = vec![];
            let mut marks = 0;
            for c in toned.chars() {
                let (letter, tones) = match c {
                    'a'..='z' => (c, 0),
                    'ü' => ('v', 0),
                    'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' => ('v', 1),
                    'ê' => ('e', 0),
                    'ế' | 'ề' => ('e', 1),
                    '\u{304}' | '\u{30C}' | '\u{300}' => (' ', 1),
                    _ => (char::from_u32(TABLES.base(u32::from(c))).unwrap(), 1),
                };
                letters.extend((letter != ' ').then_some(letter as u8));
                marks += tones;
            }
            let usual = &TABLES.syllables[number as usize].spellings[0];
            assert_eq!(&letters, usual, "{toned}");
            // `瓲`, a unit of measurement, is read as two syllables.
            assert!(marks <= 1 || usual == b"tunwa", "{toned}");
        }
    }

    #[test]
    fn tones_are_the_usual_ones() {
        let read = |c: char| -> Vec<&str> {
            let readings = TABLES.readings(u32::from(c));
            let places = (0..readings.len()).filter_map(|i| TABLES.place(readings, i));
            places.map(|place| TONES.reading(place)).collect()
        };
        assert_eq!(read('重'), ["zhòng", "chóng"]);
        assert_eq!(read('好'), ["hǎo"]);
        assert_eq!(read('的')[0], "de");
        assert_eq!(read('绿'), ["lǜ", "lù"]);
        assert_eq!(read('略'), ["lüè"]);
        assert_eq!(read('〇'), ["líng"]);
        assert_eq!(read('𬭎'), ["hóng"]);
        // From the simplified form.
        assert_eq!(read('鉆')[0], "zuān");
        assert_eq!(read('縝')[0], "zhěn");
        assert_eq!(read('乾'), ["qián", "gān"]);
        // Its own, where the simplified form stands for several characters.
        assert_eq!(read('髮'), ["fà"]);
        assert_eq!(read('籲')[1], "yù");
        // Neutral only where there is no other tone, or as a particle.
        assert_eq!(read('子'), ["zǐ"]);
        assert_eq!(read('的'), ["de", "dì"]);
        assert_eq!(read('吗'), ["ma"]);
    }

    #[test]
    fn tone_marks_are_on_the_right_vowel() {
        const MARKED: [(char, &str); 7] = [
            ('a', "āáǎà"),
            ('e', "ēéěè"),
            ('i', "īíǐì"),
            ('o', "ōóǒò"),
            ('u', "ūúǔù"),
            ('ü', "ǖǘǚǜ"),
            ('ê', "ếề"),
        ];
        // `瓲` is read as two syllables.
        let forms = TONES
            .forms
            .iter()
            .flatten()
            .filter(|&&form| form != "túnwǎ");
        for form in forms {
            let mut marked = None;
            let mut plain = String::new();
            for c in form.chars() {
                match MARKED.iter().find(|(_, all)| all.contains(c)) {
                    Some(&(letter, _)) => {
                        marked = Some(plain.chars().count());
                        plain.push(letter);
                    }
                    // `ê̄` and `ê̌` are two characters each.
                    None if ('\u{300}'..='\u{36F}').contains(&c) => {
                        marked = Some(plain.chars().count() - 1);
                    }
                    None => plain.push(c),
                }
            }
            let letters: Vec<char> = plain.chars().collect();
            let right = letters
                .iter()
                .position(|c| "aeê".contains(*c))
                .or_else(|| letters.windows(2).position(|pair| pair == ['o', 'u']))
                .or_else(|| letters.iter().rposition(|c| "iouü".contains(*c)));
            // Without a vowel, as in `ńg`, or without a tone there is nothing to compare.
            if let (Some(marked), Some(right)) = (marked, right) {
                assert_eq!(marked, right, "{form}");
            }
        }
    }

    #[test]
    fn traditional_characters_have_simplified_forms() {
        let simplified = |c: char| char::from_u32(TABLES.simplified(u32::from(c))).unwrap();
        assert!(
            "資髮發項后瞭著帳a"
                .chars()
                .map(simplified)
                .eq("资发发项后了着账a".chars())
        );
    }
}
