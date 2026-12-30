//! Explains a match by sound: which reading of a character was meant, and which of its letters
//! were typed.

use crate::name::Name;
use crate::tables::TONES;
use gf_contracts::search::TextRange;

/// How a Chinese character of a name was read to match what was typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The character in the name.
    pub range: TextRange,
    /// With tone mark, `ü` as itself: `xiàng`, `lǜ`.
    pub pinyin: String,
    /// The letters of `pinyin` that were typed; none when another character of the same sound
    /// was.
    pub typed: Vec<TextRange>,
}

/// How a cell of a name was typed.
#[derive(Clone, Copy, Default)]
pub enum Typed {
    /// Not at all, or not in one of the ways below.
    #[default]
    No,
    Sound(Sound),
    /// The character itself.
    Text,
}

#[derive(Clone, Copy)]
pub struct Sound {
    /// Place of the reading in the tables.
    pub place: usize,
    /// How many letters of it were typed, from its start.
    pub letters: usize,
}

impl Typed {
    /// How much of the character was typed.
    fn extent(self) -> usize {
        match self {
            Self::No => 0,
            Self::Sound(sound) => 1 + sound.letters,
            Self::Text => usize::MAX,
        }
    }
}

/// What a match covers.
pub struct Marks {
    pub cells: Vec<bool>,
    /// For each cell; `None` when nobody asks.
    typed: Option<Vec<Typed>>,
}

impl Marks {
    pub fn new(name: &Name, with_readings: bool) -> Self {
        Self {
            cells: vec![false; name.cells.len()],
            typed: with_readings.then(|| vec![Typed::No; name.cells.len()]),
        }
    }

    /// Several words may cover the same cell. The one that says most about it counts.
    pub fn explain(&mut self, at: usize, typed: impl FnOnce() -> Typed) {
        if let Some(all) = &mut self.typed {
            let typed = typed();
            if typed.extent() > all[at].extent() {
                all[at] = typed;
            }
        }
    }

    pub fn readings(&self, name: &Name) -> Vec<Reading> {
        let typed = self.typed.iter().flatten();
        name.cells
            .iter()
            .zip(typed)
            .filter_map(|(cell, typed)| {
                let Typed::Sound(sound) = typed else {
                    return None;
                };
                let pinyin = TONES.reading(sound.place);
                let end = utf16_len(pinyin, sound.letters);
                Some(Reading {
                    range: TextRange {
                        start: cell.start,
                        end: cell.end,
                    },
                    pinyin: pinyin.to_owned(),
                    typed: match end {
                        0 => vec![],
                        _ => vec![TextRange { start: 0, end }],
                    },
                })
            })
            .collect()
    }
}

/// Length of the first letters of a reading. The tone of `ê̄` is a character of its own.
fn utf16_len(pinyin: &str, letters: usize) -> u32 {
    let mut left = letters;
    let within = pinyin.chars().take_while(|c| {
        if !('\u{300}'..='\u{36F}').contains(c) {
            if left == 0 {
                return false;
            }
            left -= 1;
        }
        true
    });
    within.map(|c| c.len_utf16() as u32).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tones_belong_to_their_letters() {
        assert_eq!(utf16_len("xiàng", 0), 0);
        assert_eq!(utf16_len("xiàng", 3), 3);
        assert_eq!(utf16_len("lüè", 2), 2);
        assert_eq!(utf16_len("ê̄", 1), 2);
        assert_eq!(utf16_len("mù", 9), 2);
    }
}
