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
//!
//! When only few names match, [`Query::find_loosely`] finds more: with sounds that people do not
//! tell apart, other characters of the same sound, typing errors, or with something left out.
//! All of these rank below every name that [`Query::find`] finds.
//!
//! [`Query::highlight`] says which parts of a name match, and [`Query::readings`] how its Chinese
//! characters were read where they match by their sound.
//! [`Literal`] is for `"exact words"` and patterns such as `*.jpg`.

mod gaps;
mod literal;
mod name;
mod options;
mod pattern;
mod readings;
mod tables;
mod typos;

pub use literal::Literal;
pub use name::{Fingerprint, Name};
pub use options::Options;
pub use readings::Reading;

use gf_contracts::search::{MatchMethod, TextRange};
use pattern::{APOSTROPHE, Pattern, SPACE, Start, Typing, U_UMLAUT};
use readings::Marks;
use std::sync::OnceLock;
use typos::Typos;

/// What the user typed.
pub struct Query {
    /// Everything as one piece; `None` when nothing was typed.
    phrase: Option<Pattern>,
    /// Several words may also be spread over the name in any order.
    words: Vec<Pattern>,
    fingerprint: Fingerprint,
    options: Options,
    /// Only needed when few names match.
    loose: OnceLock<Loose>,
}

/// The same text in forms that match more names.
struct Loose {
    phrase: Similar,
    words: Vec<Similar>,
}

struct Similar {
    /// With any separators, or none, where one was typed.
    separated: Option<Pattern>,
    sounds: Pattern,
    fingerprint: Fingerprint,
    typos: Option<Typos>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub method: MatchMethod,
    /// Greater is better.
    pub rank: Rank,
}

/// Compares names that match the same query: first by the kind of match, then by its place and
/// by how much of the name it covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rank(u16);

impl Rank {
    fn new(score: Score, name: &Name) -> Self {
        let brevity = 127 - name.cells.len().min(127) as u16;
        let place = (score.tier as u16) << 2 | score.place as u16;
        Self(place << 8 | u16::from(score.complete) << 7 | brevity)
    }

    pub fn value(self) -> u16 {
        self.0
    }

    /// Whether only [`Query::find_loosely`] finds names of this rank.
    pub fn is_loose(self) -> bool {
        self.0 >> 10 < Tier::OtherSeparators as u16 + 1
    }

    /// Whether the text is at a place where people look for it: not in the middle of a word,
    /// and not spread over the name.
    pub fn is_strong(self) -> bool {
        self.0 >> 10 >= Tier::WordInitials as u16
    }
}

/// Kinds of matches, worst first. A name that starts with what was typed is more likely meant
/// than one that merely contains it, and `zy` more likely means `摘要` than `lazy`. A few letters
/// say more when they are a whole word: `js` may mean `main.js`, but `xm` seldom means `a.xml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Tier {
    ScatteredSimilar,
    /// Two of them, or before the end of a word.
    Typos,
    TwoGaps,
    OneGap,
    /// Some words whole, others by their first letter: `vscode`.
    PartialInitials,
    OneTypo,
    SimilarSound,
    OtherSeparators,
    Scattered,
    Middle,
    ExtensionPart,
    WordInitials,
    SpacedInside,
    MixedInside,
    InitialsInside,
    FullInside,
    SpacedStart,
    Extension,
    WordPart,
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
            Self::WordInitials | Self::PartialInitials => MatchMethod::WordInitials,
            Self::SimilarSound => MatchMethod::SimilarSound,
            Self::ScatteredSimilar
            | Self::Typos
            | Self::TwoGaps
            | Self::OneGap
            | Self::OneTypo
            | Self::OtherSeparators => MatchMethod::Fuzzy,
        }
    }

    /// How to find the match again.
    fn place(self) -> (Typing, Start) {
        match self {
            Self::Exact | Self::Prefix => (Typing::Literal, Start::Name),
            Self::Word | Self::WordPart => (Typing::Literal, Start::Word),
            Self::Extension | Self::ExtensionPart => (Typing::Literal, Start::Extension),
            Self::WholeFull | Self::FullStart => (Typing::Full, Start::Name),
            Self::WholeInitials | Self::InitialsStart => (Typing::Initials, Start::Name),
            Self::MixedStart => (Typing::Mixed, Start::Name),
            Self::SpacedStart => (Typing::Spaced, Start::Name),
            Self::SpacedInside => (Typing::Spaced, Start::Word),
            Self::FullInside => (Typing::Full, Start::Word),
            Self::InitialsInside => (Typing::Initials, Start::Word),
            Self::MixedInside => (Typing::Mixed, Start::Word),
            // Text that is not in one place is marked in other ways.
            _ => (Typing::Literal, Start::Anywhere),
        }
    }
}

/// How good a match is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Score {
    tier: Tier,
    place: Place,
    /// Whether the last syllable is complete.
    complete: bool,
}

/// Where a similar text is found. All others have tiers for that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Inside,
    Start,
    Whole,
}

impl Score {
    fn new(tier: Tier, complete: bool) -> Self {
        Self {
            tier,
            place: Place::Inside,
            complete,
        }
    }

    /// The same place, but only for a similar text.
    fn similar(self, tier: Tier) -> Self {
        let place = match self.tier {
            Tier::Exact | Tier::WholeFull | Tier::WholeInitials => Place::Whole,
            Tier::Prefix
            | Tier::FullStart
            | Tier::InitialsStart
            | Tier::MixedStart
            | Tier::SpacedStart
            | Tier::WordInitials => Place::Start,
            _ => Place::Inside,
        };
        Self {
            tier,
            place,
            ..self
        }
    }
}

/// The best way in which a pattern is found in a name.
fn best(pattern: &Pattern, name: &Name) -> Option<Score> {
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
    let mut best = literal.map(|tier| Score::new(tier, true));
    if literal >= Some(Tier::Prefix) {
        return best;
    }
    if literal < Some(Tier::WordInitials) && pattern.find_initials(name, |_| {}) {
        best = Some(Score::new(Tier::WordInitials, true));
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
            if best.is_some_and(|best| best.tier > whole) {
                break;
            }
            if let Some(found) = find(typing, start) {
                let tier = if name.is_whole(found.end) {
                    whole
                } else {
                    tier
                };
                best = best.max(Some(Score::new(tier, found.complete)));
            }
        }
    }
    let single = pattern.units().len() == 1;
    if best.is_none() && name.spaced && !single && find(Typing::Spaced, Start::Word).is_some() {
        let start = find(Typing::Spaced, Start::Name).is_some();
        let tier = if start {
            Tier::SpacedStart
        } else {
            Tier::SpacedInside
        };
        best = Some(Score::new(tier, true));
    }
    best
}

/// Marks the cells that a pattern covers. False if it is not found.
fn mark(pattern: &Pattern, name: &Name, marks: &mut Marks) -> bool {
    let found = best(pattern, name);
    match found.map(|score| score.tier) {
        Some(Tier::WordInitials) => {
            pattern.find_initials(name, |at| marks.cells[at] = true);
        }
        Some(tier) => {
            let (typing, start) = tier.place();
            pattern.mark(name, typing, start, marks);
        }
        None => {}
    }
    found.is_some()
}

/// In which way a text is similar.
#[derive(Clone, Copy)]
enum Similarity {
    Separators,
    Sounds,
    Typos,
    Gaps,
}

impl Similar {
    fn new(pattern: &Pattern, options: &Options) -> Self {
        let typed = pattern.units();
        let is_digit = |unit: u32| (0x30..=0x39).contains(&unit);
        // At the ends they are meant. A dot is one only between digits, as in a date.
        let is_separator = |around: &[u32]| match char::from_u32(around[1]) {
            Some('_' | '-' | '/') => true,
            Some('.') => is_digit(around[0]) && is_digit(around[2]),
            _ => false,
        };
        let mut units = typed.to_vec();
        for (unit, around) in units.iter_mut().skip(1).zip(typed.windows(3)) {
            if is_separator(around) {
                *unit = SPACE;
            }
        }
        let separated = (units != typed).then(|| Pattern::new(units.clone(), options));
        let sounds = Pattern::with_sounds(units, options, true);
        Self {
            fingerprint: sounds.similar_fingerprint(options),
            separated,
            sounds,
            typos: Typos::new(typed, options),
        }
    }

    /// Without the names that only leave something out, which match the text itself as well.
    fn may_match(&self, name: Fingerprint) -> bool {
        self.fingerprint.is_in(name)
            || self
                .typos
                .as_ref()
                .is_some_and(|typos| typos.may_match(name))
    }

    /// `pattern` is the text itself.
    fn find(&self, pattern: &Pattern, name: &Name) -> Option<(Score, Similarity)> {
        if let Some(separated) = &self.separated
            && let Some(score) = best(separated, name)
        {
            let score = score.similar(Tier::OtherSeparators);
            return Some((score, Similarity::Separators));
        }
        // A single character has too many others with its sound.
        if self.sounds.units().len() > 1
            && let Some(score) = best(&self.sounds, name)
        {
            return Some((score.similar(Tier::SimilarSound), Similarity::Sounds));
        }
        let typos = self.typos.as_ref().and_then(|typos| typos.find(name));
        let typos = typos.map(|found| Score {
            tier: if found.errors == 1 && found.complete {
                Tier::OneTypo
            } else {
                Tier::Typos
            },
            place: match found.at_start {
                true if name.is_whole(found.end) => Place::Whole,
                true => Place::Start,
                false => Place::Inside,
            },
            complete: found.complete,
        });
        if let Some(score) = typos.filter(|score| score.tier == Tier::OneTypo) {
            return Some((score, Similarity::Typos));
        }
        let gaps = gaps::find(pattern, name).map(|found| {
            let tier = match found.gaps {
                0 => Tier::PartialInitials,
                1 => Tier::OneGap,
                _ => Tier::TwoGaps,
            };
            Score::new(tier, true)
        });
        match gaps > typos {
            true => gaps.map(|score| (score, Similarity::Gaps)),
            false => typos.map(|score| (score, Similarity::Typos)),
        }
    }

    /// False if it is not found.
    fn mark(&self, pattern: &Pattern, name: &Name, marks: &mut Marks) -> bool {
        let Some((_, similarity)) = self.find(pattern, name) else {
            return false;
        };
        match (similarity, &self.separated, &self.typos) {
            (Similarity::Separators, Some(separated), _) => {
                mark(separated, name, marks);
            }
            (Similarity::Typos, _, Some(typos)) => typos.mark(name, &mut marks.cells),
            (Similarity::Gaps, ..) => gaps::mark(pattern, name, marks),
            _ => {
                mark(&self.sounds, name, marks);
            }
        }
        true
    }
}

impl Query {
    pub fn new(text: &str) -> Self {
        Self::with(text, &Options::default())
    }

    pub fn with(text: &str, options: &Options) -> Self {
        let units = fold(text);
        // Nobody types more words than that. Text with more of them, probably pasted, is only
        // looked for as one piece.
        const MOST_WORDS: usize = 16;
        let mut words: Vec<&[u32]> = vec![];
        for word in units.split(|&unit| unit == SPACE) {
            if words.len() <= MOST_WORDS && !words.contains(&word) {
                words.push(word);
            }
        }
        if !units.contains(&SPACE) || words.len() > MOST_WORDS {
            words.clear();
        }
        let words = words
            .into_iter()
            .map(|word| Pattern::new(word.to_vec(), options))
            .collect();
        let phrase = (!units.is_empty()).then(|| Pattern::new(units, options));
        Self {
            fingerprint: phrase
                .as_ref()
                .map(Pattern::fingerprint)
                .unwrap_or_default(),
            words,
            phrase,
            options: options.clone(),
            loose: OnceLock::new(),
        }
    }

    /// `None` when nothing was typed.
    fn loose(&self) -> Option<&Loose> {
        let phrase = self.phrase.as_ref()?;
        Some(self.loose.get_or_init(|| {
            let similar = |pattern| Similar::new(pattern, &self.options);
            Loose {
                phrase: similar(phrase),
                words: self.words.iter().map(similar).collect(),
            }
        }))
    }

    /// Nothing but spaces was typed. Such a query finds nothing; show everything instead.
    pub fn is_empty(&self) -> bool {
        self.phrase.is_none()
    }

    /// Whether a name with this fingerprint is worth a closer look.
    pub fn may_match(&self, name: Fingerprint) -> bool {
        self.fingerprint.is_in(name)
    }

    pub fn find(&self, name: &Name) -> Option<Match> {
        let phrase = self.phrase.as_ref()?;
        if let Some(score) = best(phrase, name) {
            return Some(Match {
                method: score.tier.method(),
                rank: Rank::new(score, name),
            });
        }
        let mut all = None;
        for word in &self.words {
            let score = best(word, name)?;
            let (method, complete) = all.unwrap_or((MatchMethod::Exact, true));
            all = Some((score.tier.method().max(method), score.complete && complete));
        }
        all.map(|(method, complete)| Match {
            // No single word is the whole of what was typed.
            method: method.max(MatchMethod::Substring),
            rank: Rank::new(Score::new(Tier::Scattered, complete), name),
        })
    }

    /// The same as [`Query::may_match`] for [`Query::find_loosely`].
    pub fn may_match_loosely(&self, name: Fingerprint) -> bool {
        self.loose().is_some_and(|loose| {
            self.may_match(name)
                || loose.phrase.may_match(name)
                || !loose.words.is_empty() && loose.words.iter().all(|word| word.may_match(name))
        })
    }

    /// Finds names that are similar to what was typed. Meant for the names that [`Query::find`]
    /// does not accept, when these are not enough.
    pub fn find_loosely(&self, name: &Name) -> Option<Match> {
        let (phrase, loose) = (self.phrase.as_ref()?, self.loose()?);
        let mut score = loose.phrase.find(phrase, name).map(|(score, _)| score);
        if score.is_none() && !self.words.is_empty() {
            let all = self.words.iter().zip(&loose.words).all(|(word, similar)| {
                best(word, name).is_some() || similar.find(word, name).is_some()
            });
            score = all.then(|| Score::new(Tier::ScatteredSimilar, true));
        }
        score.map(|score| Match {
            method: score.tier.method(),
            rank: Rank::new(score, name),
        })
    }

    /// The parts of a name that match, also loosely; none when it does not. The rows on the
    /// screen need this, not every result.
    pub fn highlight(&self, name: &Name) -> Vec<TextRange> {
        let mut marks = Marks::new(name, false);
        self.mark(name, &mut marks);
        ranges(name, &marks.cells)
    }

    /// How the Chinese characters that match by their sound were read, in the order of the name.
    /// Characters that were typed as they are, or with typing errors, are left out.
    ///
    /// Only for names on screen, not while searching: this looks for the match once more and
    /// allocates. The first call also loads the tones, which takes about 0.7 ms.
    pub fn readings(&self, name: &Name) -> Vec<Reading> {
        let mut marks = Marks::new(name, true);
        self.mark(name, &mut marks);
        marks.readings(name)
    }

    fn mark(&self, name: &Name, marks: &mut Marks) -> Option<()> {
        let phrase = self.phrase.as_ref()?;
        if self.find(name).is_some() {
            if !mark(phrase, name, marks) {
                for word in &self.words {
                    mark(word, name, marks);
                }
            }
            return Some(());
        }
        let loose = self.loose()?;
        if !loose.phrase.mark(phrase, name, marks) && self.find_loosely(name).is_some() {
            for (word, similar) in self.words.iter().zip(&loose.words) {
                if !mark(word, name, marks) {
                    similar.mark(word, name, marks);
                }
            }
        }
        Some(())
    }
}

/// Marked cells as ranges of the text.
fn ranges(name: &Name, marked: &[bool]) -> Vec<TextRange> {
    let mut ranges: Vec<TextRange> = vec![];
    for (cell, _) in name.cells.iter().zip(marked).filter(|(_, marked)| **marked) {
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
            Some(_) if "üÜǖǘǚǜǕǗǙǛ".contains(c) => U_UMLAUT,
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
