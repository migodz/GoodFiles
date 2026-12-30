//! Signs with their places become lines, and lines become paragraphs.
//!
//! A program draws the lines of a page more or less in reading order, but not always the
//! signs of a line: spaces of another font come first, bold letters twice. So signs are
//! collected by the line on which they stand, and ordered by their place within it.

use super::script::{self, Direction, is_leftward, is_mark, is_wide};
use hayro_interpret::kurbo::{Point, Vec2};

/// A wider gap divides a line, such as that between two cells of a table.
const WIDEST_GAP: f64 = 3.0;
/// A gap without a space character that is this wide is one, as most programs write it.
const SPACE: f64 = 0.2;
/// Beside a Chinese character, where programs leave a small distance to Latin letters.
const WIDE_SPACE: f64 = 1.0;
/// Rows that are searched for the place of a sign that was drawn later. Drawings can have
/// very many.
const MOST_SEARCHED: usize = 256;

/// A line of text and where it lies, in points from the top left corner of the page.
pub struct Line {
    pub text: String,
    /// On the line on which the characters stand, or in its middle for vertical writing.
    pub start: Point,
    pub end: Point,
    /// Height of an em on the page.
    pub size: f64,
    /// Direction in which the text runs, of length one. To the right also for Arabic and
    /// Hebrew, whose text begins at the end.
    pub along: Vec2,
    pub vertical: bool,
    /// How many bytes of the text there are up to the end of each character, and how far that
    /// is from the start.
    pub ends: Vec<(u32, f32)>,
    direction: Direction,
    /// Something stands before it at the same height, or behind it.
    after_other: bool,
    before_other: bool,
}

/// What is drawn for one or a few characters.
pub struct Sign<'a> {
    pub text: &'a str,
    pub start: Point,
    pub end: Point,
    pub size: f64,
    pub along: Vec2,
    pub vertical: bool,
    /// The document says what it means, so it is not what one sees: a bracket in Hebrew text
    /// looks like the other one.
    pub given: bool,
}

impl Sign<'_> {
    /// Moves what follows by nothing that counts.
    fn is_narrow(&self) -> bool {
        (self.end - self.start).hypot() < 0.05 * self.size
    }
}

/// All signs that stand on one line, over the whole width of the page.
struct Row {
    origin: Point,
    along: Vec2,
    size: f64,
    vertical: bool,
    /// Reach of the signs, from the origin.
    from: f64,
    to: f64,
    /// Where the last sign stands.
    last: Point,
    signs: Vec<Placed>,
}

#[derive(Clone, Copy)]
struct Placed {
    /// Part of the text of the page.
    text: (u32, u32),
    from: f64,
    to: f64,
    kind: Kind,
    given: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Space,
    Wide,
    Digit,
    Other,
    /// Stands on another character.
    Mark,
}

#[derive(Default)]
pub struct Page {
    text: String,
    rows: Vec<Row>,
    /// The row to which the last sign was added.
    current: usize,
}

impl Page {
    pub fn add(&mut self, sign: &Sign) {
        let start = self.text.len();
        script::usual_forms(sign.text, &mut self.text);
        let added = &self.text[start..];
        let Some(first) = added.chars().next() else {
            return;
        };
        let kind = match first {
            _ if added.trim().is_empty() => Kind::Space,
            c if is_mark(c) && sign.is_narrow() => Kind::Mark,
            c if is_wide(c) => Kind::Wide,
            c if c.is_numeric() => Kind::Digit,
            _ => Kind::Other,
        };
        let text = (offset(start), offset(self.text.len()));
        let index = match self.rows.get(self.current) {
            Some(row) if row.continues(sign) => self.current,
            _ => self.row_around(sign).unwrap_or(self.rows.len()),
        };
        self.current = index;
        if index == self.rows.len() {
            self.rows.push(Row {
                origin: sign.start,
                along: sign.along,
                size: sign.size,
                vertical: sign.vertical,
                from: 0.0,
                to: 0.0,
                last: sign.start,
                signs: vec![],
            });
        }
        if let Some(row) = self.rows.get_mut(index) {
            row.add(sign, kind, text);
        }
    }

    /// The row in which a sign lies that was not drawn together with it.
    fn row_around(&self, sign: &Sign) -> Option<usize> {
        let rows = self.rows.iter().enumerate().rev().take(MOST_SEARCHED);
        rows.filter(|(_, row)| row.surrounds(sign))
            .map(|(index, _)| index)
            .next()
    }

    /// In the order in which they were written.
    pub fn lines(self) -> Vec<Line> {
        let mut lines: Vec<Line> = Vec::new();
        for row in self.rows {
            for line in row.lines(&self.text) {
                if !lines.last_mut().is_some_and(|last| last.grow_down(&line)) {
                    lines.push(line);
                }
            }
        }
        lines
    }
}

fn offset(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

impl Row {
    /// Whether the sign stands on this line, wherever that is. The line may rise a little.
    fn continues(&self, sign: &Sign) -> bool {
        // Raised and lowered characters stay in the line.
        self.along.dot(sign.along) > 0.99
            && self.vertical == sign.vertical
            && (sign.start - self.last).cross(self.along).abs() < 0.5 * self.size.max(sign.size)
    }

    fn surrounds(&self, sign: &Sign) -> bool {
        let step = sign.start - self.origin;
        let margin = 0.3 * sign.size;
        self.along.dot(sign.along) > 0.99
            && self.vertical == sign.vertical
            && step.cross(self.along).abs() < 0.25 * self.size.min(sign.size)
            && (self.from - margin..self.to + margin).contains(&step.dot(self.along))
    }

    fn add(&mut self, sign: &Sign, kind: Kind, text: (u32, u32)) {
        let from = (sign.start - self.origin).dot(self.along);
        let to = from + (sign.end - sign.start).dot(self.along).max(0.0);
        self.last = sign.start;
        if self.signs.is_empty() || from < self.from {
            self.from = from;
        }
        self.to = self.to.max(to);
        if kind != Kind::Space {
            self.size = self.size.max(sign.size);
        }
        self.signs.push(Placed {
            text,
            from,
            to,
            kind,
            given: sign.given,
        });
    }

    fn lines(mut self, text: &str) -> Vec<Line> {
        self.sort(text);
        self.widen();
        let spread = self.spread();
        let mut lines: Vec<Line> = Vec::new();
        let mut signs = self.signs.as_slice();
        while !signs.is_empty() {
            let mut end = signs.first().map_or(0.0, |sign| sign.to);
            let wide = signs.windows(2).position(|pair| {
                end = pair[0].to.max(end);
                pair[1].from - end > WIDEST_GAP * self.size && !spread
            });
            let (part, rest) = signs.split_at(wide.map_or(signs.len(), |at| at + 1));
            signs = rest;
            if part.iter().any(|sign| sign.kind != Kind::Space) {
                lines.push(self.line(part, text, spread));
            }
        }
        let count = lines.len();
        for (index, line) in lines.iter_mut().enumerate() {
            line.after_other = index > 0;
            line.before_other = index + 1 < count;
        }
        if lines.iter().all(|line| line.direction == Direction::Left) {
            lines.reverse();
        }
        lines
    }

    /// Orders the signs by their places, with marks after the characters on which they stand,
    /// and leaves out those that were drawn twice.
    fn sort(&mut self, text: &str) {
        let part = |sign: &Placed| text.get(sign.text.0 as usize..sign.text.1 as usize);
        let ordered = self
            .signs
            .windows(2)
            .all(|pair| pair[0].from <= pair[1].from && pair[1].kind != Kind::Mark);
        if !ordered {
            let mut keys = Vec::with_capacity(self.signs.len());
            let mut base = 0.0;
            for (index, sign) in self.signs.iter().enumerate() {
                let mark = sign.kind == Kind::Mark;
                if !mark {
                    base = sign.from;
                }
                let leftward = mark && part(sign).is_some_and(|mark| mark.contains(is_leftward));
                let key = if leftward {
                    self.under(index).unwrap_or(base)
                } else {
                    base
                };
                keys.push((key, mark, *sign));
            }
            keys.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            self.signs.clear();
            self.signs.extend(keys.into_iter().map(|(.., sign)| sign));
        }
        let mut kept: Vec<Placed> = Vec::with_capacity(self.signs.len());
        for sign in &self.signs {
            let near = |other: &&Placed| {
                let width = (other.to - other.from) / 2.0;
                let limit = match width > 0.0 {
                    true => width.min(0.12 * self.size),
                    false => 0.12 * self.size,
                };
                (sign.from - other.from).abs() < limit
            };
            let again = kept.iter().rev().take(6).filter(near);
            if !again.into_iter().any(|other| part(other) == part(sign)) {
                kept.push(*sign);
            }
        }
        self.signs = kept;
    }

    /// Where the character begins on which a mark stands. In writing from right to left the
    /// mark may be drawn before it, so its place decides.
    fn under(&self, mark: usize) -> Option<f64> {
        const NEAR: usize = 8;
        let place = self.signs.get(mark)?.from;
        let end = self.signs.len().min(mark + NEAR);
        let around = self.signs.get(mark.saturating_sub(NEAR)..end)?;
        let found = around
            .iter()
            .find(|sign| sign.kind != Kind::Mark && sign.from <= place && place < sign.to);
        found.map(|sign| sign.from)
    }

    /// Gives a width to characters whose font does not tell it, so that the distance to the
    /// next one is not taken for a space.
    fn widen(&mut self) {
        for sign in &mut self.signs {
            if sign.to <= sign.from && sign.kind != Kind::Mark {
                sign.to = sign.from
                    + self.size
                        * match sign.kind {
                            Kind::Wide => 1.0,
                            Kind::Space => 0.0,
                            _ => 0.6,
                        };
            }
        }
    }

    /// Gaps between characters without a space.
    fn gaps(signs: &[Placed]) -> impl Iterator<Item = (f64, Kind, Kind)> {
        let base = signs.iter().filter(|sign| sign.kind != Kind::Mark);
        let next = base.clone().skip(1);
        base.zip(next)
            .filter(|(sign, next)| sign.kind != Kind::Space && next.kind != Kind::Space)
            .map(|(sign, next)| (next.from - sign.to, sign.kind, next.kind))
    }

    /// Whether the line consists of Chinese characters that are spread over it evenly, as in a
    /// heading. The gaps are then no spaces, however wide they are.
    fn spread(&self) -> bool {
        const WIDEST: f64 = 8.0;
        let count = self.signs.len();
        let wide = self.signs.iter().all(|sign| sign.kind == Kind::Wide);
        if count < 3 || !wide {
            return false;
        }
        let (least, most) = Self::gaps(&self.signs)
            .fold((f64::MAX, f64::MIN), |(least, most), (gap, ..)| {
                (least.min(gap), most.max(gap))
            });
        most < WIDEST * self.size && most - least < 0.25 * self.size
    }

    /// The distance that was added between all letters, as in a heading.
    fn spacing(&self, signs: &[Placed]) -> f64 {
        const WIDEST: f64 = 0.8;
        let mut least = f64::MAX;
        let mut count = 0;
        let mut letters = false;
        for (gap, before, after) in Self::gaps(signs) {
            least = least.min(gap);
            count += 1;
            letters |= before == Kind::Other && after == Kind::Other;
        }
        // Figures that stand apart are numbers of their own.
        if count >= 3 && letters && least < WIDEST * self.size {
            least.max(0.0)
        } else {
            0.0
        }
    }

    fn line(&self, signs: &[Placed], text: &str, spread: bool) -> Line {
        let part = |sign: &Placed| {
            let part = text.get(sign.text.0 as usize..sign.text.1 as usize);
            part.unwrap_or("")
        };
        let from = signs.first().map_or(0.0, |sign| sign.from);
        let spacing = self.spacing(signs);
        // Each with the end of its place and whether its text was given, together with the spaces that were not drawn.
        let mut seen: Vec<(&str, (f64, bool))> = Vec::with_capacity(signs.len() + signs.len() / 4);
        let mut before = Kind::Space;
        let mut end = from;
        for sign in signs {
            if sign.kind != Kind::Mark {
                let least = match before == Kind::Wide || sign.kind == Kind::Wide {
                    true => WIDE_SPACE,
                    false => SPACE,
                };
                if before != Kind::Space
                    && sign.kind != Kind::Space
                    && !spread
                    && sign.from - end - spacing > least * self.size
                {
                    seen.push((" ", (sign.from, false)));
                }
                before = sign.kind;
            }
            end = sign.to.max(end);
            seen.push((part(sign), (end, sign.given)));
        }
        let mut direction = Direction::Right;
        if seen.iter().any(|(text, _)| text.contains(is_leftward)) {
            (seen, direction) = script::reorder(&seen, |&(_, given)| given);
        }
        script::join_parts(&mut seen);
        let place = |distance: f64| self.origin + self.along * distance;
        let mut line = Line {
            text: String::with_capacity(seen.iter().map(|(text, _)| text.len()).sum()),
            start: place(from),
            end: place(end),
            size: self.size,
            along: self.along,
            vertical: self.vertical,
            ends: Vec::with_capacity(seen.len()),
            direction,
            after_other: false,
            before_other: false,
        };
        for (text, (end, _)) in seen {
            line.text.push_str(text);
            line.ends
                .push((offset(line.text.len()), (end - from) as f32));
        }
        line
    }
}

impl Line {
    pub fn length(&self) -> f64 {
        (self.end - self.start).dot(self.along)
    }

    /// Whether the next line belongs to the same paragraph: directly below, of the same size,
    /// and not after a line that ends early.
    pub fn goes_on_with(&self, next: &Self) -> bool {
        let below = Vec2::new(-self.along.y, self.along.x);
        let step = next.start - self.start;
        let distance = step.dot(below);
        let (length, next_length) = (self.length(), next.length());
        let shift = step.dot(self.along);
        let indent = match (self.direction, next.direction) {
            (Direction::Left, Direction::Left) => length - shift - next_length,
            _ => shift,
        };
        self.along.dot(next.along) > 0.99
            && (0.85..1.18).contains(&(next.size / self.size))
            && distance > 0.8 * self.size
            && distance < 2.0 * self.size
            // An indented line begins a paragraph; the first line itself is indented.
            && (-3.0 * self.size..0.8 * self.size).contains(&indent)
            && length > 0.75 * next_length
            // Another cell of a table, whose text is only a little lower.
            && shift < length
            && -shift < next_length
            && !(self.after_other && shift < -0.8 * self.size)
            && (self.after_other || self.before_other || !next.before_other)
    }

    /// A single Chinese character as a column of its own, which runs down.
    fn as_column(&self) -> Option<Self> {
        let mut signs = self.text.chars();
        if !signs.next().is_some_and(is_wide) || signs.next().is_some() {
            return None;
        }
        let along = Vec2::new(-self.along.y, self.along.x);
        // The middle of the character lies above the line on which it stands.
        let middle = self.start + self.along * (self.length() / 2.0) - along * (0.38 * self.size);
        Some(Self {
            text: self.text.clone(),
            start: middle - along * (self.size / 2.0),
            end: middle + along * (self.size / 2.0),
            along,
            vertical: true,
            ends: vec![(offset(self.text.len()), self.size as f32)],
            ..*self
        })
    }

    /// Adds the next line if it continues vertical writing whose characters were placed one by
    /// one, among which Latin letters lie on their side.
    fn grow_down(&mut self, next: &Self) -> bool {
        const WIDEST: f64 = 0.9;
        let apart = |line: &Self| line.after_other || line.before_other;
        if apart(self) || apart(next) {
            return false;
        }
        let column = if self.vertical {
            None
        } else {
            self.as_column()
        };
        let added = if next.vertical {
            None
        } else {
            next.as_column()
        };
        if added.is_none() && column.is_none() && !(self.vertical && !next.vertical) {
            return false;
        }
        let first = column.as_ref().unwrap_or(self);
        let second = added.as_ref().unwrap_or(next);
        let step = second.start - first.end;
        let gap = step.dot(first.along);
        if first.along.dot(second.along) < 0.99
            || !(0.85..1.18).contains(&(second.size / first.size))
            || step.cross(first.along).abs() > 0.6 * first.size
            || !(-0.4 * first.size..WIDEST * first.size).contains(&gap)
        {
            return false;
        }
        let shift = (second.start - first.start).dot(first.along) as f32;
        let before = offset(first.text.len());
        let ends = second.ends.iter();
        let ends: Vec<_> = ends
            .map(|(bytes, end)| (before + bytes, shift + end))
            .collect();
        let (text, end) = (second.text.clone(), second.end);
        if let Some(column) = column {
            *self = column;
        }
        self.text.push_str(&text);
        self.ends.extend(ends);
        self.end = end;
        self.vertical = true;
        true
    }
}

/// Text of the paragraphs that the lines form.
pub fn paragraphs(lines: &[Line]) -> Vec<String> {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut last: Option<&Line> = None;
    for line in lines {
        match (paragraphs.last_mut(), last) {
            (Some(paragraph), Some(last)) if last.goes_on_with(line) => {
                join(paragraph, &line.text);
            }
            _ => paragraphs.push(line.text.clone()),
        }
        last = Some(line);
    }
    paragraphs
}

/// Adds a line that continues a paragraph.
fn join(paragraph: &mut String, line: &str) {
    let line = line.trim_start();
    let next = line.chars().next().unwrap_or(' ');
    let written = paragraph.trim_end().len();
    let spaced = written < paragraph.len();
    paragraph.truncate(written);
    let mut end = paragraph.chars().rev();
    match (end.next(), end.next()) {
        // A word divided at the end of the line.
        (Some('-'), Some(before)) if before.is_alphabetic() && next.is_lowercase() => {
            paragraph.pop();
        }
        (Some(last), _) if is_wide(last) && is_wide(next) => {}
        // Between Chinese and Latin, writers differ.
        (Some(last), _) if (is_wide(last) || is_wide(next)) && !spaced => {}
        _ => paragraph.push(' '),
    }
    paragraph.push_str(line);
}
