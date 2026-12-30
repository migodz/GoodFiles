//! Readings and simplified forms of Chinese characters, from `data/`.

use std::sync::LazyLock;

const FIRST: u32 = 0x3400;
const LAST: u32 = 0x9FFF;
/// Characters of half and full width.
const WIDTHS: std::ops::RangeInclusive<u32> = 0xFF00..=0xFFFF;

pub static TABLES: LazyLock<Tables> = LazyLock::new(Tables::load);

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

pub struct Syllable {
    /// Ways to type it, `v` for `ü`. The usual one comes first.
    pub spellings: Vec<Vec<u8>>,
}

impl Tables {
    fn load() -> Self {
        let mut syllables = vec![];
        // Code, whether this is not the usual reading, syllable.
        let mut readings: Vec<(u32, bool, u16)> = vec![];
        for line in include_str!("../data/pinyin.txt").lines() {
            let Some((syllable, characters)) = line.split_once(' ') else {
                continue;
            };
            let number = syllables.len() as u16;
            let mut other = false;
            for c in characters.chars() {
                if c == ' ' {
                    other = true;
                } else {
                    readings.push((u32::from(c), other, number));
                }
            }
            syllables.push(Syllable::new(syllable));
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
            syllables,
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

    /// Without accent, in the usual width.
    pub fn base(&self, code: u32) -> u32 {
        base_index(code).map_or(code, |index| u32::from(self.bases[index]))
    }

    pub fn simplified(&self, code: u32) -> u32 {
        dense(code).map_or(code, |index| u32::from(self.simplified[index]))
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
