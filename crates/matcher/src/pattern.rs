//! Finds one piece of text in a name.
//!
//! A set of positions in the pattern is a 64-bit number: bit `i` says that the first `i` units
//! are matched so far. Every character of the name moves all positions at once, so the time
//! depends on the length of the name alone.

use crate::name::{Cell, Fingerprint, Name};
use crate::tables::{Syllable, TABLES, initial_len};

pub const SPACE: u32 = 0x20;
pub const APOSTROPHE: u32 = 0x27;
/// In a pattern `ü` stays apart from `u`, because it also means the `v` of `绿` (`lv`).
pub const U_UMLAUT: u32 = 0xFC;
const LONGEST_SPELLING: usize = 6;

/// How the characters of a name may be typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typing {
    /// As they are.
    Literal,
    /// Chinese characters by whole syllables.
    Full,
    /// Chinese characters by the initials of their syllables.
    Initials,
    /// Chinese characters in any of these ways.
    Mixed,
}

/// Where a match may start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    Name,
    /// At words before the extension.
    Word,
    Extension,
    Anywhere,
}

/// Which part of the name a match covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// The last cell.
    pub end: usize,
    /// The last syllable is typed to its end.
    pub complete: bool,
}

pub struct Pattern {
    units: Vec<u32>,
    /// Spaces and apostrophes, which may be missing in the name.
    optional: u64,
    /// Positions of each ASCII unit.
    ascii: [u64; 128],
    others: Vec<(u32, u64)>,
    /// What each syllable matches; the first row matches nothing.
    rows: Vec<Row>,
    row_of: Vec<u16>,
    goal: u64,
}

/// Positions at which a syllable can follow.
#[derive(Default, Clone, PartialEq)]
struct Row {
    /// By the number of letters.
    full: [u64; LONGEST_SPELLING + 1],
    /// By the number of letters, 1 or 2.
    initial: [u64; 3],
    /// Where the pattern ends within the syllable: after its initial, or later.
    ends_in_initial: u64,
    ends_later: u64,
}

/// Matched positions: without and with a character typed by its sound.
#[derive(Default, Clone, Copy)]
struct Positions {
    plain: u64,
    spoken: u64,
}

impl Pattern {
    /// Longer patterns are compared as they are, without pinyin.
    const LONGEST: usize = 63;

    /// `units` are folded, without spaces at its ends or in a row.
    pub fn new(units: Vec<u32>) -> Self {
        let mut pattern = Self {
            optional: 0,
            ascii: [0; 128],
            others: vec![],
            rows: vec![Row::default()],
            row_of: vec![0; TABLES.syllables.len()],
            goal: 0,
            units,
        };
        if pattern.is_long() {
            return pattern;
        }
        pattern.goal = 1 << pattern.units.len();
        for (i, &unit) in pattern.units.iter().enumerate() {
            let bit = 1 << i;
            if unit == U_UMLAUT {
                pattern.ascii[usize::from(b'u')] |= bit;
            } else if unit < 128 {
                pattern.ascii[unit as usize] |= bit;
            } else if let Some(other) = pattern.others.iter_mut().find(|o| o.0 == unit) {
                other.1 |= bit;
            } else {
                pattern.others.push((unit, bit));
            }
            if unit == SPACE || unit == APOSTROPHE {
                pattern.optional |= bit;
            }
        }
        for separator in "_-.".bytes() {
            pattern.ascii[separator as usize] |= pattern.ascii[SPACE as usize];
        }
        for (number, syllable) in TABLES.syllables.iter().enumerate() {
            let row = pattern.row(syllable);
            if row != Row::default() {
                pattern.row_of[number] = pattern.rows.len() as u16;
                pattern.rows.push(row);
            }
        }
        pattern
    }

    fn is_long(&self) -> bool {
        self.units.len() > Self::LONGEST
    }

    fn row(&self, syllable: &Syllable) -> Row {
        let mut row = Row::default();
        for spelling in &syllable.spellings {
            let initial = initial_len(spelling);
            for start in 0..self.units.len() {
                let rest = &self.units[start..];
                let same = rest
                    .iter()
                    .zip(spelling)
                    .take_while(|&(&unit, &letter)| {
                        unit == u32::from(letter) || (unit, letter) == (U_UMLAUT, b'v')
                    })
                    .count();
                let bit = 1 << start;
                if same == 0 {
                    continue;
                }
                row.initial[1] |= bit;
                if initial == 2 && same >= 2 {
                    row.initial[2] |= bit;
                }
                if same == spelling.len() {
                    row.full[same] |= bit;
                } else if same == rest.len() {
                    if same <= initial {
                        row.ends_in_initial |= bit;
                    } else {
                        row.ends_later |= bit;
                    }
                }
            }
        }
        row
    }

    /// Whether anything could be typed by its sound.
    pub fn has_letters(&self) -> bool {
        self.rows.len() > 1
    }

    pub fn fingerprint(&self) -> Fingerprint {
        let mut all = Fingerprint::default();
        for &unit in &self.units {
            // The first two can be missing in the name, the last one has two forms.
            if ![SPACE, APOSTROPHE, U_UMLAUT].contains(&unit) {
                all.add(unit);
            }
        }
        all
    }

    fn literal(&self, code: u32) -> u64 {
        if code < 128 {
            return self.ascii[code as usize];
        }
        let other = self.others.iter().find(|other| other.0 == code);
        other.map_or(0, |other| other.1)
    }

    /// Adds the positions after a space or an apostrophe that the name does not have.
    fn pass_optional(&self, positions: u64) -> u64 {
        positions | (positions & self.optional) << 1
    }

    /// Moves all positions over one character. The second result says whether the pattern ends
    /// within the character's syllable.
    fn step(&self, typing: Typing, cell: &Cell, skip: bool, from: Positions) -> (Positions, bool) {
        let same = self.literal(cell.code);
        let mut to = Positions::default();
        let mut ends = false;
        let spoken = !cell.readings.is_empty() && typing != Typing::Literal;
        if !spoken || typing == Typing::Mixed {
            to.plain = (from.plain & same) << 1;
            to.spoken = (from.spoken & same) << 1;
        }
        if spoken {
            let all = from.plain | from.spoken;
            for &reading in cell.readings {
                let row = &self.rows[self.row_of[reading as usize] as usize];
                if typing != Typing::Initials {
                    for (letters, starts) in row.full.iter().enumerate().skip(1) {
                        to.spoken |= (all & starts) << letters;
                    }
                    // A single initial is not a syllable; it counts as one only after others.
                    ends |= all & row.ends_later != 0 || from.spoken & row.ends_in_initial != 0;
                }
                if typing != Typing::Full {
                    to.spoken |= (all & row.initial[1]) << 1 | (all & row.initial[2]) << 2;
                }
            }
        }
        if skip && typing != Typing::Literal {
            // `项目_计划` is typed without the line.
            to.plain |= from.plain & !1;
            to.spoken |= from.spoken;
        }
        to.plain = self.pass_optional(to.plain);
        to.spoken = self.pass_optional(to.spoken);
        (to, ends)
    }

    fn starts(name: &Name, typing: Typing, start: Start, at: usize) -> bool {
        match start {
            // `【合同】终稿` starts at the first character that one would type.
            Start::Name if typing != Typing::Literal => at == name.first,
            Start::Name => at == 0,
            Start::Word => name.cells[at].word && at < name.stem,
            Start::Extension => at == name.stem + 1,
            Start::Anywhere => true,
        }
    }

    /// Finds the best match of one kind. Except for [`Typing::Literal`], at least one character
    /// is typed by its sound. `before` receives the positions in front of every cell.
    fn run(
        &self,
        name: &Name,
        typing: Typing,
        start: Start,
        mut before: impl FnMut(Positions),
    ) -> Option<Found> {
        if self.is_long() {
            return self.compare(name, typing, start);
        }
        let mut found: Option<Found> = None;
        let mut positions = Positions::default();
        for (at, cell) in name.cells.iter().enumerate() {
            if Self::starts(name, typing, start, at) {
                positions.plain |= 1;
            }
            before(positions);
            if positions.plain | positions.spoken == 0 {
                if start == Start::Name && at > name.first {
                    break;
                }
                continue;
            }
            let skip = cell.is_symbol() && at != name.stem;
            let ends;
            (positions, ends) = self.step(typing, cell, skip, positions);
            let reached = match typing {
                Typing::Literal => positions.plain,
                _ => positions.spoken,
            };
            let complete = reached & self.goal != 0;
            if !complete && !ends {
                continue;
            }
            let better = found.is_none_or(|found| {
                complete && !found.complete
                    || start == Start::Name && complete == found.complete && name.is_whole(at)
            });
            if better {
                found = Some(Found { end: at, complete });
            }
            if complete && (start != Start::Name || name.is_whole(at)) {
                break;
            }
        }
        found
    }

    pub fn find(&self, name: &Name, typing: Typing, start: Start) -> Option<Found> {
        self.run(name, typing, start, |_| {})
    }

    /// The best place at which the text itself is found. Looks for all of them at once, because
    /// every name that is worth a closer look comes through here.
    pub fn find_literal(&self, name: &Name) -> Option<(Start, Found)> {
        const PLACES: [Start; 4] = [Start::Name, Start::Word, Start::Extension, Start::Anywhere];
        if self.is_long() {
            return PLACES.into_iter().find_map(|start| {
                let found = self.compare(name, Typing::Literal, start)?;
                Some((start, found))
            });
        }
        let mut positions = [0; PLACES.len()];
        let mut ends = [None; PLACES.len()];
        for (at, cell) in name.cells.iter().enumerate() {
            let same = self.literal(cell.code);
            for (i, start) in PLACES.into_iter().enumerate() {
                let started = Self::starts(name, Typing::Literal, start, at);
                let from = positions[i] | u64::from(started);
                positions[i] = self.pass_optional((from & same) << 1);
                if positions[i] & self.goal != 0 {
                    ends[i] = ends[i].or(Some(at));
                }
            }
            if ends[0].is_some() {
                break;
            }
        }
        let best = ends.iter().position(Option::is_some)?;
        let found = Found {
            end: ends[best]?,
            complete: true,
        };
        Some((PLACES[best], found))
    }

    /// Long patterns: character by character.
    fn compare(&self, name: &Name, typing: Typing, start: Start) -> Option<Found> {
        if typing != Typing::Literal {
            return None;
        }
        let length = self.units.len();
        let at = name.cells.windows(length).enumerate().position(|(at, w)| {
            Self::starts(name, typing, start, at)
                && w.iter()
                    .zip(&self.units)
                    .all(|(cell, &u)| Self::is_same(cell.code, u))
        })?;
        Some(Found {
            end: at + length - 1,
            complete: true,
        })
    }

    fn is_same(code: u32, unit: u32) -> bool {
        code == unit
            || unit == U_UMLAUT && code == u32::from('u')
            || unit == SPACE && b"_-.".iter().any(|&separator| code == u32::from(separator))
    }

    /// Marks the cells that the match found by [`Pattern::find`] covers.
    pub fn mark(&self, name: &Name, typing: Typing, start: Start, marked: &mut [bool]) {
        let mut before = vec![];
        let Some(found) = self.run(name, typing, start, |positions| before.push(positions)) else {
            return;
        };
        if self.is_long() {
            marked[found.end + 1 - self.units.len()..=found.end].fill(true);
            return;
        }
        let mut at = found.end;
        let mut spoken = typing != Typing::Literal;
        let mut position = self.units.len();
        if !found.complete {
            marked[at] = true;
            let Some(last) = self.before_end(&name.cells[at], before[at]) else {
                return;
            };
            (position, spoken) = last;
            if position == 0 || at == 0 {
                return;
            }
            at -= 1;
        }
        // Backwards: which position in front of this character led to the one after it?
        loop {
            let skip = name.cells[at].is_symbol() && at != name.stem;
            let step = |from: usize, was_spoken: bool| {
                let bit = 1 << from;
                let set = if was_spoken {
                    before[at].spoken
                } else {
                    before[at].plain
                };
                if set & bit == 0 {
                    return false;
                }
                let from = match was_spoken {
                    true => Positions {
                        plain: 0,
                        spoken: bit,
                    },
                    false => Positions {
                        plain: bit,
                        spoken: 0,
                    },
                };
                let (to, _) = self.step(typing, &name.cells[at], skip, from);
                let to = if spoken { to.spoken } else { to.plain };
                to >> position & 1 == 1
            };
            // From the start of the pattern if possible, which gives whole syllables.
            let Some((from, was_spoken)) = (0..=position)
                .flat_map(|from| [(from, true), (from, false)])
                .find(|&(from, was_spoken)| step(from, was_spoken))
            else {
                return;
            };
            marked[at] |= from != position;
            if from == 0 || at == 0 {
                return;
            }
            (position, spoken) = (from, was_spoken);
            at -= 1;
        }
    }

    /// The position in front of a character within whose syllable the pattern ends.
    fn before_end(&self, cell: &Cell, before: Positions) -> Option<(usize, bool)> {
        let rows = cell
            .readings
            .iter()
            .map(|&reading| &self.rows[self.row_of[reading as usize] as usize]);
        let (mut later, mut initial) = (0, 0);
        for row in rows {
            later |= row.ends_later;
            initial |= row.ends_in_initial;
        }
        let spoken = before.spoken & (later | initial);
        if spoken != 0 {
            return Some((spoken.trailing_zeros() as usize, true));
        }
        let plain = before.plain & later;
        (plain != 0).then(|| (plain.trailing_zeros() as usize, false))
    }
}

impl Name {
    /// Whether nothing but symbols and the extension follows.
    pub(crate) fn is_whole(&self, end: usize) -> bool {
        let rest = |to: usize| self.cells.get(end + 1..to).unwrap_or(&[]);
        end + 1 == self.cells.len()
            || end < self.stem && rest(self.stem).iter().all(Cell::is_symbol)
    }
}
