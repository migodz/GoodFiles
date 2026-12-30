//! Finds a text of which the pieces are spread over a name in their order: `xmbg` in
//! `项目季度报告`, `gfs` in `GoodFilesSetup`. Every piece starts where a word does.

use crate::name::{Cell, Class, Name};
use crate::pattern::{Pattern, Positions, SPACE, Typing};
use crate::readings::Marks;

/// Most places at which something may be left out.
const MOST: usize = 2;

/// Positions in front of a character, by the number of gaps so far.
#[derive(Default, Clone, Copy)]
struct Layers {
    /// Everything that the character may continue or start.
    from: [Positions; MOST + 1],
    /// The part of it that continues the character before.
    active: [Positions; MOST + 1],
}

/// Pieces that ended somewhere before, by the number of gaps so far.
#[derive(Default)]
struct Ended {
    anywhere: [u64; MOST + 1],
    /// Pieces that end with the first letter of the word that is still going on.
    initial: [u64; MOST + 1],
}

pub struct Found {
    /// The number of gaps. Words of which only the first letter was typed do not count.
    pub gaps: usize,
    end: usize,
    /// Whether the last syllable is complete.
    complete: bool,
}

/// How many gaps such a text may have; `None` when it is too short to say anything.
fn allowed(pattern: &Pattern) -> Option<usize> {
    let units = pattern.units();
    let spoken = units.iter().filter(|&&unit| unit >= 0x3000).count();
    match units.len() {
        // Several words have their own way of leaving something out.
        _ if pattern.is_long() || units.contains(&SPACE) => None,
        0 | 1 => None,
        2 => Some(usize::from(spoken == 2)),
        3 => Some(1),
        _ => Some(MOST),
    }
}

fn starts_piece(name: &Name, at: usize) -> bool {
    let cell = &name.cells[at];
    !cell.is_symbol() && cell.word && at < name.stem || at == name.stem + 1
}

fn skips(name: &Name, at: usize) -> bool {
    name.cells[at].is_symbol() && at != name.stem
}

fn run(pattern: &Pattern, name: &Name, mut before: impl FnMut(Layers)) -> Option<Found> {
    let most = allowed(pattern)?;
    let goal = 1 << pattern.units().len();
    let mut found: Option<Found> = None;
    let mut active = [Positions::default(); MOST + 1];
    let mut ended = Ended::default();
    for (at, cell) in name.cells.iter().enumerate() {
        let mut from = active;
        if starts_piece(name, at) {
            if at < name.stem {
                from[0].plain |= 1;
            }
            if cell.is_letter() && at < name.stem {
                for (from, initial) in from.iter_mut().zip(ended.initial) {
                    from.plain |= initial;
                }
            }
            for (from, ended) in from[1..=most].iter_mut().zip(ended.anywhere) {
                from.plain |= ended;
            }
        }
        before(Layers { from, active });
        let skip = skips(name, at);
        for gaps in 0..=most {
            if from[gaps].all() == 0 {
                active[gaps] = Positions::default();
                if cell.word && cell.is_letter() || cell.class == Class::Ideograph {
                    ended.initial[gaps] = 0;
                }
                continue;
            }
            let (to, ends) = pattern.step(Typing::Mixed, cell, skip, from[gaps]);
            active[gaps] = to;
            ended.anywhere[gaps] |= to.all() & !1;
            if cell.word && cell.is_letter() {
                ended.initial[gaps] = to.all() & !1;
            } else if cell.class == Class::Ideograph {
                ended.initial[gaps] = 0;
            }
            let reached = to.all() & goal != 0;
            // Of an extension nothing may be missing: `xmd` does not mean `项目.docx`.
            let counts = at < name.stem || at + 1 == name.cells.len();
            if (reached || ends) && counts && found.as_ref().is_none_or(|found| gaps < found.gaps) {
                found = Some(Found {
                    gaps,
                    end: at,
                    complete: reached,
                });
            }
        }
        if found.as_ref().is_some_and(|found| found.gaps == 0) {
            break;
        }
    }
    found
}

pub fn find(pattern: &Pattern, name: &Name) -> Option<Found> {
    run(pattern, name, |_| {})
}

/// Marks the cells that the match covers.
pub fn mark(pattern: &Pattern, name: &Name, marks: &mut Marks) {
    let mut before = vec![];
    let Some(found) = run(pattern, name, |layers| before.push(layers)) else {
        return;
    };
    let step = |at: usize, gaps: usize, after: (usize, bool)| {
        let cell: &Cell = &name.cells[at];
        let from = before[at].from[gaps];
        pattern.back(Typing::Mixed, cell, skips(name, at), from, after)
    };
    let (mut at, mut gaps) = (found.end, found.gaps);
    let mut after = (pattern.units().len(), true);
    let mut last = None;
    if !found.complete {
        last = pattern.before_end(&name.cells[at], before[at].from[gaps]);
    }
    loop {
        // How the characters up to this one were typed: until here by their sound or as text.
        let typing = last.is_none().then_some(Typing::Mixed);
        let from = last
            .take()
            .or_else(|| step(at, gaps, after))
            .or_else(|| step(at, gaps, (after.0, !after.1)));
        let Some((position, spoken)) = from else {
            return;
        };
        let symbol = name.cells[at].is_symbol();
        if position != after.0 && !(symbol && pattern.units()[position] == SPACE) {
            marks.cells[at] = true;
            marks.explain(at, || {
                pattern.typed(typing, &name.cells[at], position..after.0)
            });
        }
        if position == 0 || at == 0 {
            return;
        }
        after = (position, spoken);
        let bit = 1_u64 << position;
        let active = before[at].active[gaps];
        if (if spoken { active.spoken } else { active.plain }) & bit != 0 {
            at -= 1;
            continue;
        }
        // The last place at which a piece ended with this position: first within the same
        // number of gaps, that is with the first letter of a word.
        let ends = |at: usize, gaps: usize| {
            let layers = before.get(at + 1).map(|next| next.active[gaps]);
            layers.is_some_and(|active| active.all() & bit != 0)
        };
        let is_initial = |at: usize| name.cells[at].word && name.cells[at].is_letter();
        // Only the word right before this one can have been left out but for its first letter.
        let initial = (is_initial(at) && at < name.stem)
            .then(|| {
                let words = |&at: &usize| name.cells[at].class != Class::Ideograph;
                (0..at).rev().take_while(words).find(|&at| is_initial(at))
            })
            .flatten();
        if let Some(initial) = initial.filter(|&initial| ends(initial, gaps)) {
            at = initial;
        } else if let Some(end) = (0..at).rev().find(|&at| gaps > 0 && ends(at, gaps - 1)) {
            (at, gaps) = (end, gaps - 1);
        } else {
            return;
        }
    }
}
