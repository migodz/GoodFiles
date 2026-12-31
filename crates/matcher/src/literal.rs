//! Text that a name must contain just as it is written: `"exact words"`, and patterns with `*`
//! and `?`. Letter case, accents, character width and traditional forms still do not matter.

use crate::name::{self, Cell};
use crate::{Fingerprint, Match, Name, Rank, Score, Tier, ranges};
use gf_contracts::search::TextRange;

pub struct Literal {
    units: Vec<Unit>,
    /// The pattern describes the whole name.
    whole: bool,
    fingerprint: Fingerprint,
}

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    One(u32),
    /// `?`
    Any,
    /// `*`
    Rest,
}

impl Literal {
    /// Found anywhere in a name.
    pub fn phrase(text: &str) -> Self {
        let units = text.trim().chars().filter_map(name::fold).map(Unit::One);
        Self::new(units.collect(), false)
    }

    /// Describes a whole name, where `*` stands for any text and `?` for one character. The
    /// extension may be left out.
    pub fn pattern(text: &str) -> Self {
        let mut units = vec![];
        for c in text.trim().chars() {
            match c {
                '*' if units.last() == Some(&Unit::Rest) => {}
                '*' => units.push(Unit::Rest),
                '?' => units.push(Unit::Any),
                c => units.extend(name::fold(c).map(Unit::One)),
            }
        }
        Self::new(units, true)
    }

    fn new(units: Vec<Unit>, whole: bool) -> Self {
        let mut fingerprint = Fingerprint::default();
        for unit in &units {
            if let Unit::One(code) = unit {
                fingerprint.add(*code);
            }
        }
        Self {
            units,
            whole,
            fingerprint,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    /// Whether a name can match, see [`crate::Query::may_match`].
    pub fn may_match(&self, name: Fingerprint) -> bool {
        self.fingerprint.is_in(name)
    }

    pub fn find(&self, name: &Name) -> Option<Match> {
        let (start, end) = self.place(name, |_| {})?;
        let tier = if self.whole || start == 0 && name.is_whole(end - 1) {
            Tier::Exact
        } else if start == 0 {
            Tier::Prefix
        } else if name.cells[start].word {
            Tier::WordPart
        } else {
            Tier::Middle
        };
        Some(Match {
            method: tier.method(),
            rank: Rank::new(Score::new(tier, true), name),
        })
    }

    /// The characters that were written, without those that `*` and `?` stand for.
    pub fn highlight(&self, name: &Name) -> Vec<TextRange> {
        let mut marked = vec![false; name.cells.len()];
        self.place(name, |at| marked[at] = true);
        ranges(name, &marked)
    }

    /// The first cell and the one after the last; `mark` gets the cells that were written.
    fn place(&self, name: &Name, mark: impl FnMut(usize)) -> Option<(usize, usize)> {
        let cells = &name.cells;
        if self.is_empty() {
            return None;
        }
        if self.whole {
            // With a dot, the extension is part of the pattern.
            let dotted = self.units.contains(&Unit::One(u32::from('.')));
            let stem = if dotted { cells.len() } else { name.stem };
            let ends = [cells.len(), stem];
            let end = ends
                .into_iter()
                .find(|&end| self.path(&cells[..end]).is_some())?;
            self.mark(&cells[..end], mark);
            return Some((0, end));
        }
        let fits = |start: &usize| {
            let cells = &cells[*start..];
            self.units
                .iter()
                .zip(cells)
                .all(|(unit, cell)| *unit == Unit::One(cell.code))
        };
        let start = (0..(cells.len() + 1).saturating_sub(self.units.len())).find(fits)?;
        let end = start + self.units.len();
        (start..end).for_each(mark);
        Some((start, end))
    }

    /// The cell at which each unit stands. A later `*` can take over what an earlier one would
    /// have to, so only the last one is tried again.
    fn path(&self, cells: &[Cell]) -> Option<Vec<usize>> {
        let mut path = Vec::with_capacity(self.units.len());
        let mut last: Option<(usize, usize)> = None;
        let mut at = 0;
        loop {
            match self.units.get(path.len()) {
                None if at == cells.len() => return Some(path),
                Some(Unit::Rest) => {
                    last = Some((path.len(), at));
                    path.push(at);
                    continue;
                }
                Some(&unit)
                    if at < cells.len()
                        && (unit == Unit::Any || unit == Unit::One(cells[at].code)) =>
                {
                    path.push(at);
                    at += 1;
                    continue;
                }
                _ => {}
            }
            let (rest, from) = last.as_mut()?;
            if *from == cells.len() {
                return None;
            }
            *from += 1;
            at = *from;
            path.truncate(*rest + 1);
        }
    }

    fn mark(&self, cells: &[Cell], mark: impl FnMut(usize)) {
        let path = self.path(cells).unwrap_or_default();
        self.units
            .iter()
            .zip(path)
            .filter(|(unit, _)| matches!(unit, Unit::One(_)))
            .map(|(_, at)| at)
            .for_each(mark);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::search::MatchMethod;

    fn shown(literal: &Literal, text: &str) -> Option<String> {
        let name = Name::new(text);
        let found = literal.find(&name);
        let ranges = literal.highlight(&name);
        assert!(found.is_some() || ranges.is_empty(), "{text}");
        assert!(found.is_none() || literal.may_match(name.fingerprint()));
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut shown = String::new();
        let mut at = 0;
        for range in ranges {
            let (start, end) = (range.start as usize, range.end as usize);
            shown += &String::from_utf16_lossy(&units[at..start]);
            shown += &format!("[{}]", String::from_utf16_lossy(&units[start..end]));
            at = end;
        }
        found.map(|_| shown + &String::from_utf16_lossy(&units[at..]))
    }

    #[test]
    fn exact_words_are_found_only_as_written() {
        for (text, name, expected) in [
            (
                "年度报告",
                "2026 年度报告.docx",
                Some("2026 [年度报告].docx"),
            ),
            ("年度报告", "年度工作报告.docx", None),
            ("年度報告", "年度报告.docx", Some("[年度报告].docx")),
            (
                "Final Report",
                "final report.pdf",
                Some("[final report].pdf"),
            ),
            ("final report", "final-report.pdf", None),
            ("ndbg", "年度报告.docx", None),
            ("cafe", "Café.txt", Some("[Café].txt")),
            ("", "a.txt", None),
        ] {
            let found = shown(&Literal::phrase(text), name);
            assert_eq!(found.as_deref(), expected, "{text} | {name}");
        }
    }

    #[test]
    fn patterns_describe_the_whole_name() {
        for (text, name, expected) in [
            ("*.jpg", "封面.JPG", Some("封面[.JPG]")),
            ("*.jpg", "封面.jpg.txt", None),
            ("报告*", "报告 2026.docx", Some("[报告] 2026.docx")),
            ("报告*", "年度报告.docx", None),
            ("*报告", "年度报告.docx", Some("年度[报告].docx")),
            ("IMG_????.jpg", "IMG_0123.jpg", Some("[IMG_]0123[.jpg]")),
            ("IMG_????.jpg", "IMG_123.jpg", None),
            ("a*b*c", "a-b-b-c", Some("[a]-[b]-b-[c]")),
            ("a*bc", "abbc", Some("[a]b[bc]")),
            ("*", "任何名称", Some("任何名称")),
            ("**", "", Some("")),
            ("?.txt", "图.txt", Some("图[.txt]")),
            // File names contain these in place of those that Windows does not allow.
            ("*学习？", "为什么要学习？", Some("为什么要[学习？]")),
            ("？.txt", "图.txt", None),
            ("a?", "a", None),
        ] {
            let found = shown(&Literal::pattern(text), name);
            assert_eq!(found.as_deref(), expected, "{text} | {name}");
        }
    }

    #[test]
    fn a_whole_name_is_exact_with_or_without_its_extension() {
        let method =
            |text: &str, name| Literal::phrase(text).find(&Name::new(name)).unwrap().method;
        for (text, name, expected) in [
            ("报告", "报告.docx", MatchMethod::Exact),
            ("报告.docx", "报告.docx", MatchMethod::Exact),
            ("report", "Report.txt", MatchMethod::Exact),
            ("报告", "报告书.docx", MatchMethod::Prefix),
            ("报告.d", "报告.docx", MatchMethod::Prefix),
            ("报告", "年度报告.docx", MatchMethod::Substring),
        ] {
            assert_eq!(method(text, name), expected, "{text} | {name}");
        }
    }

    #[test]
    fn a_pattern_with_many_parts_ends_soon() {
        let text = "a*".repeat(200) + "b";
        let began = std::time::Instant::now();
        assert!(
            Literal::pattern(&text)
                .find(&Name::new(&"a".repeat(255)))
                .is_none()
        );
        assert!(began.elapsed().as_millis() < 100);
    }
}
