//! Finds one piece of text in a name.
//!
//! A set of positions in the pattern is a 64-bit number: bit `i` says that the first `i` units
//! are matched so far. Every character of the name moves all positions at once, so the time
//! depends on the length of the name alone.

use crate::name::{Cell, Class, Fingerprint, Name};
use crate::options::{Options, pairs, variants};
use crate::readings::{Marks, Sound, Typed};
use crate::tables::{Syllable, TABLES, initial_len};
use std::ops::Range;

pub const SPACE: u32 = 0x20;
pub const APOSTROPHE: u32 = 0x27;
/// In a pattern `ü` stays apart from `u`, because it also means the `v` of `绿` (`lv`).
pub const U_UMLAUT: u32 = 0xFC;
pub const LONGEST_SPELLING: usize = 6;

/// How the characters of a name may be typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Typing {
    /// As they are.
    Literal,
    /// As they are, without the symbols between them: `合同张三` for `合同-张三`.
    Spaced,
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

impl Typing {
    /// At least one character is typed by its sound.
    fn is_spoken(self) -> bool {
        !matches!(self, Self::Literal | Self::Spaced)
    }
}

/// Where a match ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// The last cell.
    pub end: usize,
    /// The last syllable, or the last word of a text, is typed to its end.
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
    /// How many readings of a character count, the usual one first.
    readings: usize,
    goal: u64,
    /// Whether it can consist of the first letters of Latin words.
    initials: bool,
    /// The sounds that count as the same, when similar ones do.
    sounds: Option<Vec<String>>,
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
pub struct Positions {
    pub plain: u64,
    pub spoken: u64,
}

impl Positions {
    pub fn all(self) -> u64 {
        self.plain | self.spoken
    }
}

impl Pattern {
    /// Longer patterns are compared as they are, without pinyin.
    const LONGEST: usize = 63;

    /// `units` are folded, without spaces at its ends or in a row.
    pub fn new(units: Vec<u32>, options: &Options) -> Self {
        Self::with_sounds(units, options, false)
    }

    /// With `similar`, sounds that people do not tell apart count as the same, and a Chinese
    /// character stands for all others with the same sound.
    pub fn with_sounds(units: Vec<u32>, options: &Options, similar: bool) -> Self {
        let mut pattern = Self {
            optional: 0,
            ascii: [0; 128],
            others: vec![],
            rows: vec![Row::default()],
            row_of: vec![0; TABLES.syllables.len()],
            readings: options.readings(),
            goal: 0,
            initials: units.len() > 1 && units.iter().all(|unit| (0x61..=0x7A).contains(unit)),
            sounds: similar.then(|| options.sounds.clone()),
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
        let syllables = if options.pinyin {
            &TABLES.syllables[..]
        } else {
            &[]
        };
        let own: Vec<&[u16]> = match similar {
            true => pattern
                .units
                .iter()
                .map(|&u| pattern.of(TABLES.readings(u)))
                .collect(),
            false => vec![],
        };
        let has_latin = pattern.ascii[0x61..=0x7A]
            .iter()
            .any(|&positions| positions != 0);
        for (number, syllable) in syllables.iter().enumerate() {
            let mut row = match (has_latin, similar) {
                (false, _) => Row::default(),
                (true, false) => pattern.row(syllable),
                (true, true) => pattern.row(&variants(syllable, &options.sounds)),
            };
            for (start, readings) in own.iter().enumerate() {
                if readings.contains(&(number as u16)) {
                    row.full[1] |= 1 << start;
                }
            }
            if row != Row::default() {
                pattern.row_of[number] = pattern.rows.len() as u16;
                pattern.rows.push(row);
            }
        }
        pattern
    }

    pub fn is_long(&self) -> bool {
        self.units.len() > Self::LONGEST
    }

    pub fn units(&self) -> &[u32] {
        &self.units
    }

    /// The readings that count.
    fn of<'a>(&self, readings: &'a [u16]) -> &'a [u16] {
        &readings[..readings.len().min(self.readings)]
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
                    .take_while(|&(&unit, &letter)| is_letter(unit, letter))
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

    /// The same for a pattern made with similar sounds.
    pub fn similar_fingerprint(&self, options: &Options) -> Fingerprint {
        let mut changing = String::new();
        for (one, other) in pairs(&options.sounds) {
            changing.extend(one.chars().filter(|&c| !other.contains(c)));
            changing.extend(other.chars().filter(|&c| !one.contains(c)));
        }
        let is_changing = |unit| changing.chars().any(|c| u32::from(c) == unit);
        let mut all = Fingerprint::default();
        for &unit in &self.units {
            let readings = self.of(TABLES.readings(unit));
            if readings.is_empty() {
                if ![SPACE, APOSTROPHE, U_UMLAUT].contains(&unit) && !is_changing(unit) {
                    all.add(unit);
                }
                continue;
            }
            // Whatever character it is, the name has the letters of its sound.
            let mut common = u64::MAX;
            for &reading in readings {
                for spelling in &TABLES.syllables[reading as usize].spellings {
                    let mut letters = Fingerprint::default();
                    spelling
                        .iter()
                        .for_each(|&letter| letters.add(u32::from(letter)));
                    common &= letters.0;
                }
            }
            all.0 |= common;
        }
        all
    }

    pub fn literal(&self, code: u32) -> u64 {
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

    /// Whether these are the first letters of the Latin words with which the name starts: `gfs`
    /// for `GoodFilesSetup`. Tells the cell of each.
    pub fn find_initials(&self, name: &Name, mut found: impl FnMut(usize)) -> bool {
        if !self.initials {
            return false;
        }
        let mut units = self.units.iter();
        for (at, cell) in name.cells[..name.stem].iter().enumerate() {
            if cell.class == Class::Ideograph {
                return false;
            }
            if !cell.word || !cell.is_letter() {
                continue;
            }
            if units.next() != Some(&cell.code) {
                return false;
            }
            found(at);
            if units.len() == 0 {
                return true;
            }
        }
        false
    }

    /// Moves all positions over one character. The second result says whether the pattern ends
    /// within the character's syllable.
    pub fn step(
        &self,
        typing: Typing,
        cell: &Cell,
        skip: bool,
        from: Positions,
    ) -> (Positions, bool) {
        let same = self.literal(cell.code);
        let mut to = Positions::default();
        let mut ends = false;
        let spoken = !cell.readings.is_empty() && typing.is_spoken();
        if !spoken || typing == Typing::Mixed {
            to.plain = (from.plain & same) << 1;
            to.spoken = (from.spoken & same) << 1;
        }
        if spoken {
            let all = from.plain | from.spoken;
            for &reading in self.of(cell.readings) {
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

    /// Finds the best match of one kind. `before` receives the positions in front of every cell.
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
            let reached = if typing.is_spoken() {
                positions.spoken & self.goal != 0
            } else {
                positions.plain & self.goal != 0
            };
            if !reached && !ends {
                continue;
            }
            let complete = reached && (typing.is_spoken() || name.is_word_end(at));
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
        let mut found: [Option<Found>; PLACES.len()] = [None; PLACES.len()];
        for (at, cell) in name.cells.iter().enumerate() {
            let same = self.literal(cell.code);
            if same == 0 {
                positions = [0; PLACES.len()];
                continue;
            }
            for (positions, start) in positions.iter_mut().zip(PLACES) {
                let started = Self::starts(name, Typing::Literal, start, at);
                *positions = self.pass_optional(((*positions | u64::from(started)) & same) << 1);
            }
            // The last place includes the others.
            if positions[PLACES.len() - 1] & self.goal == 0 {
                continue;
            }
            let complete = name.is_word_end(at);
            for (found, positions) in found.iter_mut().zip(positions) {
                let better = found.is_none_or(|found| complete && !found.complete);
                if positions & self.goal != 0 && better {
                    *found = Some(Found { end: at, complete });
                }
            }
            if found[0].is_some() {
                break;
            }
        }
        let best = found.iter().position(Option::is_some)?;
        found[best].map(|found| (PLACES[best], found))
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
        let end = at + length - 1;
        Some(Found {
            end,
            complete: name.is_word_end(end),
        })
    }

    fn is_same(code: u32, unit: u32) -> bool {
        code == unit
            || unit == U_UMLAUT && code == u32::from('u')
            || unit == SPACE && b"_-.".iter().any(|&separator| code == u32::from(separator))
    }

    /// Marks the cells that the match found by [`Pattern::find`] covers.
    pub fn mark(&self, name: &Name, typing: Typing, start: Start, marks: &mut Marks) {
        let mut before = vec![];
        let Some(found) = self.run(name, typing, start, |positions| before.push(positions)) else {
            return;
        };
        if self.is_long() {
            marks.cells[found.end + 1 - self.units.len()..=found.end].fill(true);
            return;
        }
        let mut at = found.end;
        let mut spoken = typing.is_spoken();
        let mut position = self.units.len();
        // Cells for which a space was typed.
        let mut spaces = vec![];
        if spoken && !found.complete {
            marks.cells[at] = true;
            let Some(last) = self.before_end(&name.cells[at], before[at]) else {
                return;
            };
            marks.explain(at, || self.typed(None, &name.cells[at], last.0..position));
            (position, spoken) = last;
            if position == 0 || at == 0 {
                return;
            }
            at -= 1;
        }
        // Backwards: which position in front of this character led to the one after it?
        loop {
            let skip = name.cells[at].is_symbol() && at != name.stem;
            let after = (position, spoken);
            let Some((from, was_spoken)) =
                self.back(typing, &name.cells[at], skip, before[at], after)
            else {
                break;
            };
            // A symbol that was left out is not part of what was typed.
            if from != position && (!skip || self.literal(name.cells[at].code) >> from & 1 == 1) {
                marks.cells[at] = true;
                marks.explain(at, || {
                    self.typed(Some(typing), &name.cells[at], from..position)
                });
                if self.units[from] == SPACE {
                    spaces.push(at);
                }
            }
            if from == 0 || at == 0 {
                break;
            }
            (position, spoken) = (from, was_spoken);
            at -= 1;
        }
        // `周杰伦 - 晴天`: a space is marked between marked characters only.
        let marked = &mut marks.cells;
        for at in spaces {
            marked[at] = at > 0 && marked[at - 1] && marked.get(at + 1) == Some(&true);
        }
    }

    /// Which of the positions in front of a character leads to the one `after` it; whether a
    /// character was typed by its sound until then goes with each. From the start of the
    /// pattern if possible, which gives whole syllables.
    pub fn back(
        &self,
        typing: Typing,
        cell: &Cell,
        skip: bool,
        before: Positions,
        after: (usize, bool),
    ) -> Option<(usize, bool)> {
        (0..=after.0)
            .flat_map(|from| [(from, true), (from, false)])
            .find(|&(from, was_spoken)| {
                let bit = 1 << from;
                let from = match was_spoken {
                    true => Positions {
                        plain: 0,
                        spoken: before.spoken & bit,
                    },
                    false => Positions {
                        plain: before.plain & bit,
                        spoken: 0,
                    },
                };
                let (to, _) = self.step(typing, cell, skip, from);
                let to = if after.1 { to.spoken } else { to.plain };
                to >> after.0 & 1 == 1
            })
    }

    /// How the units in this range stand for a character. `typing` is `None` where the pattern
    /// ends within the syllable.
    pub fn typed(&self, typing: Option<Typing>, cell: &Cell, range: Range<usize>) -> Typed {
        let is_optional = |unit: &u32| [SPACE, APOSTROPHE].contains(unit);
        // One of them after the syllable belongs to the same step.
        let typed = self.units[range.clone()].split(is_optional).next();
        let typed = typed.unwrap_or_default();
        let Some(&first) = typed.first() else {
            return Typed::No;
        };
        if self.literal(cell.code) >> range.start & 1 == 1 {
            return Typed::Text;
        }
        let readings = self.of(cell.readings);
        let sound = |index: usize, letters: usize| {
            let place = TABLES.place(readings, index);
            place.map_or(Typed::No, |place| Typed::Sound(Sound { place, letters }))
        };
        // Another character of the same sound.
        let own = self.of(TABLES.readings(first));
        if !own.is_empty() {
            let shared = readings.iter().position(|reading| own.contains(reading));
            return shared.map_or(Typed::No, |index| sound(index, 0));
        }
        let fits = |spelling: &[u8]| {
            let length = match typing {
                None => typed.len() < spelling.len(),
                Some(Typing::Full) => typed.len() == spelling.len(),
                Some(Typing::Initials) => typed.len() <= initial_len(spelling),
                _ => typed.len() == spelling.len() || typed.len() <= initial_len(spelling),
            };
            length && starts_with(spelling, typed)
        };
        let spellings = |reading: u16| {
            let syllable = &TABLES.syllables[reading as usize];
            match &self.sounds {
                Some(sounds) => variants(syllable, sounds).spellings,
                None => syllable.spellings.clone(),
            }
        };
        // What was typed exactly is more likely meant than what only sounds like it.
        let exact = readings.iter().position(|&reading| {
            let syllable = &TABLES.syllables[reading as usize];
            syllable.spellings.iter().any(|spelling| fits(spelling))
        });
        let index = exact.or_else(|| {
            let mut all = readings.iter().map(|&reading| spellings(reading));
            all.position(|spellings| spellings.iter().any(|spelling| fits(spelling)))
        });
        index.map_or(Typed::No, |index| {
            sound(index, letters(&spellings(readings[index]), typed))
        })
    }

    /// The position in front of a character within whose syllable the pattern ends.
    pub fn before_end(&self, cell: &Cell, before: Positions) -> Option<(usize, bool)> {
        let rows = self
            .of(cell.readings)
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

fn is_letter(unit: u32, letter: u8) -> bool {
    unit == u32::from(letter) || (unit, letter) == (U_UMLAUT, b'v')
}

fn starts_with(spelling: &[u8], typed: &[u32]) -> bool {
    typed.len() <= spelling.len()
        && typed
            .iter()
            .zip(spelling)
            .all(|(&unit, &letter)| is_letter(unit, letter))
}

/// For how many letters of the first spelling the typed ones stand, which start any of them.
fn letters(spellings: &[Vec<u8>], typed: &[u32]) -> usize {
    let usual = &spellings[0];
    let starting = || spellings.iter().filter(|s| starts_with(s, typed));
    if starting().any(|spelling| spelling.len() == typed.len()) {
        return usual.len();
    }
    // `z` stands for all of `zh` where the two sound the same.
    if starting().any(|spelling| initial_len(spelling) == typed.len()) {
        return initial_len(usual);
    }
    if starts_with(usual, typed) {
        return typed.len();
    }
    // An initial and a part of the rest: `zon` stands for `zhon`.
    starting().next().map_or(0, |spelling| {
        let rest = typed.len().saturating_sub(initial_len(spelling));
        usual.len().min(initial_len(usual) + rest)
    })
}

impl Name {
    /// Whether a word ends here. `mp4` is one word when it is the extension.
    pub(crate) fn is_word_end(&self, at: usize) -> bool {
        self.cells
            .get(at + 1)
            .is_none_or(|next| next.word && at < self.stem)
    }

    /// Whether nothing but symbols and the extension follows.
    pub(crate) fn is_whole(&self, end: usize) -> bool {
        let rest = |to: usize| self.cells.get(end + 1..to).unwrap_or(&[]);
        end + 1 == self.cells.len()
            || end < self.stem && rest(self.stem).iter().all(Cell::is_symbol)
    }
}
