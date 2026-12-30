//! Matches names the way people type them: by text, by pinyin, by pinyin initials, or by a
//! mixture, in names that mix Chinese and English.
//!
//! ```
//! use gf_matcher::{Name, Query};
//! use gf_contracts::search::MatchMethod;
//!
//! let query = Query::new("huaceb");
//! let mut name = Name::default();
//! name.set("画册版式 V3.pdf");
//! let found = query.find(&name).unwrap();
//! assert_eq!(found.method, MatchMethod::PinyinFull);
//! let marked = query.highlight(&name)[0];
//! assert_eq!((marked.start, marked.end), (0, 3));
//! ```
//!
//! To filter a folder, keep the names for which [`Query::find`] returns something. To search,
//! sort by [`Match::rank`] as well. Names are prepared in a [`Name`] that is used again and
//! again, so that matching does not allocate.

mod name;
mod pattern;
mod tables;

pub use name::{Fingerprint, Name};

use gf_contracts::search::{MatchMethod, TextRange};
use pattern::{APOSTROPHE, Pattern, SPACE, Start, Typing, U_UMLAUT};

/// What the user typed.
pub struct Query {
    /// Everything as one piece; `None` when nothing was typed.
    phrase: Option<Pattern>,
    /// Several words may also be spread over the name in any order.
    words: Vec<Pattern>,
    fingerprint: Fingerprint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub method: MatchMethod,
    /// Greater is better.
    pub rank: Rank,
}

/// Compares names that match the same query: first by the kind of match, then by how much of
/// the name it covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rank(u16);

impl Rank {
    fn new(tier: Tier, complete: bool, name: &Name) -> Self {
        let brevity = 127 - name.cells.len().min(127) as u16;
        Self((tier as u16) << 8 | u16::from(complete) << 7 | brevity)
    }

    pub fn value(self) -> u16 {
        self.0
    }
}

/// Kinds of matches, worst first. A name that starts with what was typed is more likely meant
/// than one that merely contains it, and `zy` more likely means `摘要` than `lazy`. A few letters
/// say more when they are a whole word: `js` may mean `main.js`, but `xm` seldom means `a.xml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    Scattered,
    Middle,
    ExtensionPart,
    SpacedInside,
    MixedInside,
    InitialsInside,
    FullInside,
    Extension,
    WordPart,
    SpacedStart,
    MixedStart,
    InitialsStart,
    FullStart,
    Word,
    WholeInitials,
    WholeFull,
    Prefix,
    Exact,
}

impl Tier {
    fn method(self) -> MatchMethod {
        match self {
            Self::Exact => MatchMethod::Exact,
            Self::Prefix => MatchMethod::Prefix,
            Self::Word
            | Self::WordPart
            | Self::Extension
            | Self::ExtensionPart
            | Self::SpacedStart
            | Self::SpacedInside
            | Self::Middle
            | Self::Scattered => MatchMethod::Substring,
            Self::WholeFull | Self::FullStart | Self::FullInside => MatchMethod::PinyinFull,
            Self::WholeInitials | Self::InitialsStart | Self::InitialsInside => {
                MatchMethod::PinyinInitials
            }
            Self::MixedStart | Self::MixedInside => MatchMethod::PinyinMixed,
        }
    }

    /// How to find the match again.
    fn place(self) -> (Typing, Start) {
        match self {
            Self::Exact | Self::Prefix => (Typing::Literal, Start::Name),
            Self::Word | Self::WordPart => (Typing::Literal, Start::Word),
            Self::Extension | Self::ExtensionPart => (Typing::Literal, Start::Extension),
            Self::Middle | Self::Scattered => (Typing::Literal, Start::Anywhere),
            Self::WholeFull | Self::FullStart => (Typing::Full, Start::Name),
            Self::WholeInitials | Self::InitialsStart => (Typing::Initials, Start::Name),
            Self::MixedStart => (Typing::Mixed, Start::Name),
            Self::SpacedStart => (Typing::Spaced, Start::Name),
            Self::SpacedInside => (Typing::Spaced, Start::Word),
            Self::FullInside => (Typing::Full, Start::Word),
            Self::InitialsInside => (Typing::Initials, Start::Word),
            Self::MixedInside => (Typing::Mixed, Start::Word),
        }
    }
}

/// The best way in which a pattern is found in a name, and whether its last syllable is
/// complete.
fn best(pattern: &Pattern, name: &Name) -> Option<(Tier, bool)> {
    let literal = pattern
        .find_literal(name)
        .map(|(start, found)| match start {
            Start::Name if name.is_whole(found.end) => Tier::Exact,
            Start::Name => Tier::Prefix,
            Start::Word if found.complete => Tier::Word,
            Start::Word => Tier::WordPart,
            Start::Extension if found.complete => Tier::Extension,
            Start::Extension => Tier::ExtensionPart,
            Start::Anywhere => Tier::Middle,
        });
    let mut best = literal.map(|tier| (tier, true));
    if literal >= Some(Tier::Prefix) {
        return best;
    }
    let find = |typing, start| pattern.find(name, typing, start);
    // The mixed kind includes the others.
    if name.spoken && pattern.has_letters() && find(Typing::Mixed, Start::Word).is_some() {
        for (typing, start, tier, whole) in [
            (Typing::Full, Start::Name, Tier::FullStart, Tier::WholeFull),
            (
                Typing::Initials,
                Start::Name,
                Tier::InitialsStart,
                Tier::WholeInitials,
            ),
            (
                Typing::Mixed,
                Start::Name,
                Tier::MixedStart,
                Tier::MixedStart,
            ),
            (
                Typing::Full,
                Start::Word,
                Tier::FullInside,
                Tier::FullInside,
            ),
            (
                Typing::Initials,
                Start::Word,
                Tier::InitialsInside,
                Tier::InitialsInside,
            ),
            (
                Typing::Mixed,
                Start::Word,
                Tier::MixedInside,
                Tier::MixedInside,
            ),
        ] {
            if best.is_some_and(|(found, _)| found > whole) {
                break;
            }
            if let Some(found) = find(typing, start) {
                let tier = if name.is_whole(found.end) {
                    whole
                } else {
                    tier
                };
                best = best.max(Some((tier, found.complete)));
            }
        }
    }
    if best.is_none() && name.spaced && find(Typing::Spaced, Start::Word).is_some() {
        let start = find(Typing::Spaced, Start::Name).is_some();
        let tier = if start {
            Tier::SpacedStart
        } else {
            Tier::SpacedInside
        };
        best = Some((tier, true));
    }
    best
}

impl Query {
    pub fn new(text: &str) -> Self {
        let units = fold(text);
        // Nobody types more words than that; pasted text may have thousands.
        const MOST_WORDS: usize = 16;
        let mut words: Vec<&[u32]> = vec![];
        for word in units.split(|&unit| unit == SPACE) {
            if words.len() < MOST_WORDS && !words.contains(&word) {
                words.push(word);
            }
        }
        if !units.contains(&SPACE) {
            words.clear();
        }
        let words = words
            .into_iter()
            .map(|word| Pattern::new(word.to_vec()))
            .collect();
        let phrase = (!units.is_empty()).then(|| Pattern::new(units));
        Self {
            fingerprint: phrase
                .as_ref()
                .map(Pattern::fingerprint)
                .unwrap_or_default(),
            words,
            phrase,
        }
    }

    /// Nothing but spaces was typed. Such a query finds nothing; show everything instead.
    pub fn is_empty(&self) -> bool {
        self.phrase.is_none()
    }

    /// Whether a name with this fingerprint is worth a closer look.
    pub fn may_match(&self, name: Fingerprint) -> bool {
        self.fingerprint.0 & !name.0 == 0
    }

    pub fn find(&self, name: &Name) -> Option<Match> {
        let phrase = self.phrase.as_ref()?;
        if let Some((tier, complete)) = best(phrase, name) {
            return Some(Match {
                method: tier.method(),
                rank: Rank::new(tier, complete, name),
            });
        }
        let mut all = None;
        for word in &self.words {
            let (tier, complete) = best(word, name)?;
            let (method, all_complete) = all.unwrap_or((MatchMethod::Exact, true));
            all = Some((tier.method().max(method), complete && all_complete));
        }
        all.map(|(method, complete)| Match {
            // No single word is the whole of what was typed.
            method: method.max(MatchMethod::Substring),
            rank: Rank::new(Tier::Scattered, complete, name),
        })
    }

    /// The parts of a name that match; none when [`Query::find`] does not accept it. The rows on
    /// the screen need this, not every result.
    pub fn highlight(&self, name: &Name) -> Vec<TextRange> {
        if self.find(name).is_none() {
            return vec![];
        }
        let mut marked = vec![false; name.cells.len()];
        let mut mark = |pattern: &Pattern| {
            let found = best(pattern, name);
            if let Some((tier, _)) = found {
                let (typing, start) = tier.place();
                pattern.mark(name, typing, start, &mut marked);
            }
            found.is_some()
        };
        if !self.phrase.as_ref().is_some_and(&mut mark) {
            for word in &self.words {
                mark(word);
            }
        }
        let mut ranges: Vec<TextRange> = vec![];
        for (cell, _) in name.cells.iter().zip(marked).filter(|(_, marked)| *marked) {
            match ranges.last_mut() {
                Some(last) if last.end == cell.start => last.end = cell.end,
                _ => ranges.push(TextRange {
                    start: cell.start,
                    end: cell.end,
                }),
            }
        }
        ranges
    }
}

/// Folds what was typed like a name. Spaces become single ones; apostrophes next to them and
/// at the ends have no meaning.
fn fold(text: &str) -> Vec<u32> {
    let mut units: Vec<u32> = vec![];
    for c in text.trim().chars() {
        let unit = match name::fold(c) {
            _ if c.is_whitespace() => SPACE,
            // An accent that is a character of its own.
            None if c == '\u{308}' && units.last() == Some(&u32::from('u')) => {
                units.pop();
                U_UMLAUT
            }
            None => continue,
            Some(_) if "üÜǖǘǚǜ".contains(c) => U_UMLAUT,
            Some(unit) => unit,
        };
        match (units.last().copied().unwrap_or(SPACE), unit) {
            (SPACE | APOSTROPHE, APOSTROPHE) | (SPACE, SPACE) => {}
            (APOSTROPHE, SPACE) => {
                units.pop();
                units.push(SPACE);
            }
            _ => units.push(unit),
        }
    }
    while let Some(&(SPACE | APOSTROPHE)) = units.last() {
        units.pop();
    }
    units
}
