//! Finds a text with typing errors: `reprot` in `report`, `xiagnmu` in `项目`.
//!
//! The first letter is always right, digits and Chinese characters are too, and the last letter
//! typed is only wrong in longer words that end there. In an extension no letter stands for
//! another one: `main.rs` is not `main.js`.

use crate::name::{Fingerprint, Name};
use crate::options::Options;
use crate::pattern::{APOSTROPHE, SPACE, U_UMLAUT};
use crate::tables::TABLES;

const LONGEST: usize = 63;
const MOST_ERRORS: usize = 2;

pub struct Typos {
    fingerprint: Fingerprint,
    /// Positions of each letter from `a` to `z`.
    ascii: [u64; 26],
    others: Vec<(u32, u64)>,
    /// For each letter from `a` to `z`, the positions of the keys next to it.
    neighbours: [u64; 26],
    letters: u64,
    last: u64,
    /// What every name must have.
    certain: Fingerprint,
    in_words: Rules,
    in_syllables: Option<Rules>,
    /// How many readings of a character count.
    readings: usize,
}

/// What may be wrong, depending on the length of the text.
struct Rules {
    errors: usize,
    /// Letters of the name that may be missing in the text.
    missing: Which,
    /// Positions of letters that may be typed too much.
    extra: u64,
    /// Letters that may be typed instead of the right one.
    wrong: Which,
    /// The last letter may be wrong.
    wrong_end: bool,
    /// The match ends with a word or a syllable.
    complete: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Which {
    None,
    /// `g`, `h` and `n`, which decide between similar syllables; keys next to each other.
    Likely,
    All,
}

impl Rules {
    /// Short texts resemble too many names, above all in pinyin.
    fn new(units: &[u32], spoken: bool) -> Option<Self> {
        use Which::{All, Likely, None as Never};
        // An extension is often typed as well, but says little.
        let dot = units.iter().rposition(|&unit| unit == u32::from('.'));
        let stem = &units[..dot.filter(|&dot| dot > 0).unwrap_or(units.len())];
        let letters = stem.iter().filter(|&&unit| is_letter(unit)).count();
        let characters = stem.iter().filter(|&&unit| unit >= 0x3000).count();
        let length = letters + characters;
        let (missing, extra, wrong) = match (length, spoken) {
            _ if letters < 4 => return None,
            (..=3, _) | (4, true) => return None,
            (4, false) => (All, Never, Never),
            (5, true) => (Likely, Likely, Never),
            (6, true) => (All, All, Likely),
            _ => (All, All, All),
        };
        Some(Self {
            errors: if letters >= 9 { 2 } else { 1 },
            missing,
            extra: units.iter().enumerate().fold(0, |all, (at, &unit)| {
                all | u64::from(extra.letter(unit)) << at
            }),
            wrong,
            wrong_end: length >= 6,
            complete: length < if spoken { 7 } else { 5 },
        })
    }
}

impl Which {
    fn letter(self, unit: u32) -> bool {
        match self {
            Self::None => false,
            Self::Likely => [0x67, 0x68, 0x6E].contains(&unit),
            Self::All => is_letter(unit),
        }
    }
}

/// Of a letter from `a` to `z`.
fn index(unit: u32) -> Option<usize> {
    (0x61..=0x7A).contains(&unit).then(|| unit as usize - 0x61)
}

fn is_letter(unit: u32) -> bool {
    unit < 0x3000 && char::from_u32(unit).is_some_and(char::is_alphabetic)
}

/// Whether two keys touch each other.
fn are_neighbours(a: u32, b: u32) -> bool {
    const KEYS: [&[u8]; 3] = [b"qwertyuiop", b"asdfghjkl", b"zxcvbnm"];
    let place = |unit: u32| {
        KEYS.iter().enumerate().find_map(|(row, keys)| {
            let column = keys.iter().position(|&key| unit == u32::from(key))?;
            Some((row, column))
        })
    };
    match (place(a), place(b)) {
        (Some((row, column)), Some((other, next))) if row == other => column.abs_diff(next) == 1,
        (Some(a), Some(b)) => {
            // Every row begins half a key further to the right than the one above.
            let (above, below) = if a.0 < b.0 { (a, b) } else { (b, a) };
            below.0 - above.0 == 1 && (above.1 == below.1 || above.1 == below.1 + 1)
        }
        _ => false,
    }
}

/// Matched positions by the number of errors so far. Bit `i` says that the first `i` units are
/// matched.
#[derive(Default, Clone, Copy)]
struct Positions {
    reached: [u64; MOST_ERRORS + 1],
    /// The same, when the letter at this position still has to come: it was typed after the
    /// next one.
    swapped: [u64; MOST_ERRORS + 1],
}

impl Positions {
    fn join(&mut self, other: &Self) {
        for errors in 0..=MOST_ERRORS {
            self.reached[errors] |= other.reached[errors];
            self.swapped[errors] |= other.swapped[errors];
        }
    }

    fn is_none(&self) -> bool {
        self.reached
            .iter()
            .chain(&self.swapped)
            .all(|&set| set == 0)
    }
}

#[derive(Clone, Copy)]
pub struct Found {
    pub errors: usize,
    /// Whether it starts where the name does.
    pub at_start: bool,
    /// Whether a word or a syllable ends with it.
    pub complete: bool,
    pub end: usize,
}

impl Typos {
    /// `None` when such a text is not searched for with errors.
    pub fn new(units: &[u32], options: &Options) -> Option<Self> {
        // An apostrophe says exactly where a syllable ends.
        let borders = units.contains(&SPACE) || units.contains(&APOSTROPHE);
        if borders || units.len() > LONGEST || units.is_empty() {
            return None;
        }
        let mut typos = Self {
            fingerprint: Fingerprint::default(),
            ascii: [0; 26],
            others: vec![],
            neighbours: [0; 26],
            letters: 0,
            last: 1 << (units.len() - 1),
            certain: Fingerprint::default(),
            in_words: Rules::new(units, false)?,
            in_syllables: Rules::new(units, true).filter(|_| options.pinyin),
            readings: options.readings(),
        };
        for (at, &unit) in units.iter().enumerate() {
            let bit = 1 << at;
            if is_letter(unit) {
                typos.letters |= bit;
            }
            if unit == U_UMLAUT {
                // Of `绿` or of a name such as `Müller`.
                typos.ascii[20] |= bit;
                typos.ascii[21] |= bit;
                continue;
            }
            typos.fingerprint.add(unit);
            let is_last = bit == typos.last && !typos.in_words.wrong_end;
            if at == 0 || is_last || !is_letter(unit) {
                typos.certain.add(unit);
            }
            match index(unit) {
                Some(index) => typos.ascii[index] |= bit,
                None => typos.others.push((unit, bit)),
            }
            for (letter, positions) in (0x61..).zip(&mut typos.neighbours) {
                if are_neighbours(unit, letter) {
                    *positions |= bit;
                }
            }
        }
        Some(typos)
    }

    /// Every error leaves at most one letter of the text without its like in the name.
    pub fn may_match(&self, name: Fingerprint) -> bool {
        let missing = self.fingerprint.0 & !name.0;
        self.certain.is_in(name) && missing.count_ones() as usize <= self.in_words.errors
    }

    fn same(&self, unit: u32) -> u64 {
        match index(unit) {
            Some(index) => self.ascii[index],
            None => {
                let same = self.others.iter().filter(|other| other.0 == unit);
                same.fold(0, |all, other| all | other.1)
            }
        }
    }

    /// Positions of the letters that may be typed instead of this one.
    fn instead(&self, which: Which, letter: u32) -> u64 {
        match which {
            Which::None => 0,
            Which::Likely => index(letter).map_or(0, |index| self.neighbours[index]),
            Which::All if is_letter(letter) => self.letters,
            Which::All => 0,
        }
    }

    /// Moves over one letter of the name.
    fn step(&self, rules: &Rules, letter: u32, in_extension: bool, from: &Positions) -> Positions {
        let same = self.same(letter);
        // Neither the first letter nor the last one is wrong.
        let (first, last) = (1, self.last);
        let wrong = match in_extension {
            true => 0,
            false => self.instead(rules.wrong, letter) & !first & !last,
        };
        let extra = rules.extra & !first & !last;
        let missing = if rules.missing.letter(letter) {
            !first
        } else {
            0
        };
        let swapped_letters = self.letters & self.letters >> 1 & !first;
        let mut to = Positions::default();
        for errors in 0..=rules.errors {
            let (reached, swapped) = (from.reached[errors], from.swapped[errors]);
            to.reached[errors] |= (reached & same) << 1 | (swapped & same) << 2;
            if errors < rules.errors {
                to.reached[errors + 1] =
                    (reached & wrong) << 1 | reached & missing | (to.reached[errors] & extra) << 1;
                to.swapped[errors + 1] = reached & same >> 1 & swapped_letters;
            }
        }
        to
    }

    /// With how many errors the whole text ends with this letter of the name. `complete` says
    /// that a word or a syllable ends there as well.
    fn end(&self, rules: &Rules, letter: u32, complete: bool, before: &Positions) -> Option<usize> {
        let near = before.reached.iter().chain(&before.swapped);
        let near = near.fold(0, |all, &positions| all | positions);
        if near & (self.last | self.last >> 1) == 0 || rules.complete && !complete {
            return None;
        }
        let same = self.same(letter);
        let wrong = match rules.wrong_end && complete {
            true => self.instead(Which::Likely, letter),
            false => 0,
        };
        (0..=rules.errors).find(|&errors| {
            let right = before.reached[errors] & same | (before.swapped[errors] & same) << 1;
            let less = errors.checked_sub(1).map_or(0, |less| before.reached[less]);
            (right | less & wrong) & self.last != 0
        })
    }

    /// Looks in Latin words, or with `spoken` also in the syllables of Chinese characters. A
    /// match may start at the cells that `starts` accepts.
    fn run(&self, name: &Name, spoken: bool, starts: impl Fn(usize) -> bool) -> Option<Found> {
        let rules = match spoken {
            true => self.in_syllables.as_ref()?,
            false => &self.in_words,
        };
        let mut found: Option<Found> = None;
        let mut positions = Positions::default();
        for (at, cell) in name.cells.iter().enumerate() {
            positions.reached[0] &= !1;
            if cell.word && at < name.stem && starts(at) {
                positions.reached[0] |= 1;
            } else if positions.is_none() {
                continue;
            }
            let is_end = name.is_word_end(at);
            // Fewest errors and whether something ends there as well.
            let mut ends = self
                .end(rules, cell.code, is_end, &positions)
                .map(|errors| (errors, !is_end));
            let mut to = self.step(rules, cell.code, at > name.stem, &positions);
            if cell.is_symbol() && at != name.stem {
                // The text may leave it out.
                to.join(&positions);
            }
            if spoken {
                for &reading in cell.readings.iter().take(self.readings) {
                    let mut within = positions;
                    let spelling = &TABLES.syllables[reading as usize].spellings[0];
                    for (i, &letter) in spelling.iter().enumerate() {
                        let letter = u32::from(letter);
                        let is_end = i + 1 == spelling.len();
                        let end = self.end(rules, letter, is_end, &within);
                        let end = end.map(|errors| (errors, !is_end));
                        ends = [ends, end].into_iter().flatten().min();
                        within = self.step(rules, letter, false, &within);
                    }
                    to.join(&within);
                }
            }
            positions = to;
            // Without any error it is not for this kind of match to say.
            if let Some((errors @ 1.., incomplete)) = ends {
                let is_better =
                    |found: Found| (errors, incomplete) < (found.errors, !found.complete);
                if found.is_none_or(is_better) {
                    found = Some(Found {
                        errors,
                        at_start: false,
                        complete: !incomplete,
                        end: at,
                    });
                }
                if errors == 1 && !incomplete {
                    break;
                }
            }
        }
        found
    }

    fn best(&self, name: &Name, starts: impl Fn(usize) -> bool) -> Option<Found> {
        self.run(name, false, &starts).or_else(|| {
            (name.spoken && self.readings > 0)
                .then(|| self.run(name, true, &starts))
                .flatten()
        })
    }

    pub fn find(&self, name: &Name) -> Option<Found> {
        let anywhere = self.best(name, |_| true)?;
        let first = self.best(name, |at| at == name.first || at == 0);
        Some(match first {
            Some(found) => Found {
                at_start: true,
                ..found
            },
            None => anywhere,
        })
    }

    /// Marks everything between the start and the end of the match.
    pub fn mark(&self, name: &Name, marked: &mut [bool]) {
        let Some(best) = self.find(name) else {
            return;
        };
        let is_best = |start: usize| {
            let found = self.best(name, |at| at == start);
            found.is_some_and(|found| (found.errors, found.end) == (best.errors, best.end))
        };
        // The nearest one, unless the match starts with the name.
        let start = [name.first, 0]
            .into_iter()
            .filter(|_| best.at_start)
            .chain((0..=best.end).rev())
            .find(|&start| is_best(start));
        let cells = name.cells.iter().zip(marked).take(best.end + 1);
        for (cell, marked) in cells.skip(start.unwrap_or(best.end)) {
            *marked |= !cell.is_symbol();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_touch_are_neighbours() {
        let next = |a: char, b: char| {
            let touch = are_neighbours(u32::from(a), u32::from(b));
            assert_eq!(touch, are_neighbours(u32::from(b), u32::from(a)));
            touch
        };
        for (a, b) in ["er", "nm", "sw", "se", "xs", "xd", "gb", "gv", "po", "lk"]
            .map(|keys| (keys.chars().next().unwrap(), keys.chars().last().unwrap()))
        {
            assert!(next(a, b), "{a}{b}");
        }
        for (a, b) in [
            ('a', 'a'),
            ('a', 'l'),
            ('q', 'z'),
            ('q', 's'),
            ('x', 'f'),
            ('a', '1'),
        ] {
            assert!(!next(a, b), "{a}{b}");
        }
    }

    /// Every single error in a long word is found, except at its ends.
    #[test]
    fn one_error_anywhere_inside_is_found() {
        let right = "presentation";
        let mut wrong = vec![];
        for at in 1..right.len() - 1 {
            let (start, end) = right.split_at(at);
            wrong.push(format!("{start}{}", &end[1..]));
            wrong.push(format!("{start}q{}", &end[1..]));
            wrong.push(format!("{start}q{end}"));
            if at + 2 <= right.len() {
                let [a, b] = [end.as_bytes()[0], end.as_bytes()[1]].map(char::from);
                wrong.push(format!("{start}{b}{a}{}", &end[2..]));
            }
        }
        for name in ["presentation.pptx", "old_presentations.pptx"].map(Name::new) {
            for text in wrong.iter().filter(|&text| text != right) {
                let units: Vec<u32> = text.chars().map(u32::from).collect();
                let typos = Typos::new(&units, &Options::default()).unwrap();
                assert!(typos.may_match(name.fingerprint()), "{text}");
                let found = typos.find(&name).map(|found| found.errors);
                assert_eq!(found, Some(1), "{text}");
            }
        }
    }
}
