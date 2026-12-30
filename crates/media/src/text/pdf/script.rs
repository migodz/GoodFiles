//! What differs between scripts: which way they run, which characters stand on others, and
//! which forms of a character mean the same.

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Chinese and Japanese are written without spaces.
pub fn is_wide(c: char) -> bool {
    matches!(c, '\u{2E80}'..='\u{A4CF}' | '\u{F900}'..='\u{FAFF}' | '\u{FE30}'..='\u{FE4F}'
        | '\u{FF00}'..='\u{FF60}' | '\u{20000}'..='\u{3FFFF}' | '\u{2014}' | '\u{2018}'..='\u{201D}')
}

#[expect(dead_code, reason = "the previews need it")]
pub fn wide_end(text: &str) -> bool {
    text.chars().next_back().is_some_and(is_wide)
}

/// Stands on the character before it, such as an accent or a Thai vowel.
pub fn is_mark(c: char) -> bool {
    c > '\u{02FF}' && is_combining_mark(c)
}

/// Written from right to left: Hebrew, Arabic and the scripts between them.
pub fn is_leftward(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}')
        && !is_number(c)
}

fn is_number(c: char) -> bool {
    matches!(c, '0'..='9' | '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}')
}

/// Adds text with the characters that people type instead of forms that only fonts need, such
/// as those of Arabic letters within a word, joined letters, punctuation for vertical writing,
/// and radicals, which many programs write for common Chinese characters.
pub fn usual_forms(text: &str, to: &mut String) {
    /// For vertical writing, from U+FE10.
    const UPRIGHT: &str = "，、。：；！？〖〗…";
    /// From U+FE35.
    const BRACKETS: &str = "（）｛｝〔〕【】《》〈〉「」『』";
    let nth = |list: &str, c: char, first: char| list.chars().nth(c as usize - first as usize);
    /// Which fonts for Thai on Windows have a second time, shifted, from U+F700.
    const THAI: &str = "\u{E10}\u{E34}\u{E35}\u{E36}\u{E37}\u{E48}\u{E49}\u{E4A}\u{E4B}\u{E4C}\
        \u{E48}\u{E49}\u{E4A}\u{E4B}\u{E4C}\u{E0D}\u{E31}\u{E4D}\u{E47}\u{E48}\u{E49}\u{E4A}\
        \u{E4B}\u{E4C}\u{E38}\u{E39}\u{E3A}";
    for c in text.chars() {
        match c {
            // Visible, unlike in other formats: a program that divides words leaves out those
            // that do not show.
            '\u{AD}' => to.push('-'),
            '\u{2F00}'..='\u{2FD5}' | '\u{FB00}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}' => {
                to.extend(c.nfkc().filter(|c| *c != ' '))
            }
            '\u{FE10}'..='\u{FE19}' => to.extend(nth(UPRIGHT, c, '\u{FE10}')),
            '\u{FE35}'..='\u{FE44}' => to.extend(nth(BRACKETS, c, '\u{FE35}')),
            '\u{F700}'..='\u{F71A}' => to.extend(nth(THAI, c, '\u{F700}')),
            c => to.push(c),
        }
    }
}

/// Joins the Thai vowel am, which programs divide so that a tone mark fits between its parts.
pub fn join_parts<T>(signs: &mut [(&str, T)]) {
    const RING: &str = "\u{0E4D}";
    const AA: &str = "\u{0E32}";
    for index in 0..signs.len() {
        let [(ring, _), rest @ ..] = &mut signs[index..] else {
            return;
        };
        if *ring != RING {
            continue;
        }
        let tone = rest.first().is_some_and(|(text, _)| text.contains(is_mark));
        if let Some((end, _)) = rest.get_mut(usize::from(tone))
            && *end == AA
        {
            *end = "\u{0E33}";
            *ring = "";
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Direction {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Leftward,
    Rightward,
    Number,
    /// Joins two numbers when it stands between them.
    Separator,
    Neutral,
}

fn class_of(text: &str) -> Class {
    match text.chars().next() {
        Some(c) if is_leftward(c) => Class::Leftward,
        Some(c) if is_number(c) || c == '%' => Class::Number,
        Some('.' | ',' | ':' | '/' | '-') => Class::Separator,
        Some(c) if c.is_alphanumeric() => Class::Rightward,
        _ => Class::Neutral,
    }
}

/// Brings the signs of a line from the order in which they are seen, from left to right, into
/// the order in which they are read. This undoes the Unicode Bidirectional Algorithm as far as
/// a line without its paragraph allows. Marks follow the character on which they stand.
///
/// `given` tells whether a text is already what it means.
pub fn reorder<'a, T: Copy>(
    signs: &[(&'a str, T)],
    given: impl Fn(&T) -> bool,
) -> (Vec<(&'a str, T)>, Direction) {
    // Each character with its marks.
    let mut groups = Vec::new();
    let mut rest = signs;
    while let Some((first, after)) = rest.split_first() {
        let marks = after
            .iter()
            .take_while(|(text, _)| text.chars().all(is_mark));
        let (group, next) = rest.split_at(1 + marks.count());
        groups.push((group, class_of(first.0)));
        rest = next;
    }
    let classes: Vec<Class> = groups.iter().map(|(_, class)| *class).collect();
    let direction = direction_of(&classes);
    let levels = levels(&classes, direction);
    let mut order: Vec<usize> = (0..groups.len()).collect();
    for level in 1..=2 {
        for run in order.chunk_by_mut(|&a, &b| (levels[a] >= level) == (levels[b] >= level)) {
            if run.first().is_some_and(|&first| levels[first] >= level) {
                run.reverse();
            }
        }
    }
    let mut read = Vec::with_capacity(signs.len());
    for index in order {
        for &(text, place) in groups[index].0 {
            let text = if levels[index] == 1 && !given(&place) {
                mirrored(text)
            } else {
                text
            };
            read.push((text, place));
        }
    }
    (read, direction)
}

/// The direction of the paragraph to which the line belongs, as it seems.
fn direction_of(classes: &[Class]) -> Direction {
    let strong = |class: &&Class| matches!(class, Class::Leftward | Class::Rightward);
    let mut strong = classes.iter().filter(strong);
    let count = |wanted| classes.iter().filter(|class| **class == wanted).count();
    let more = match count(Class::Leftward) > count(Class::Rightward) {
        true => Direction::Left,
        false => Direction::Right,
    };
    match (strong.next(), strong.next_back()) {
        (Some(Class::Leftward), Some(Class::Leftward)) => Direction::Left,
        (Some(Class::Rightward), Some(Class::Rightward)) => Direction::Right,
        _ => more,
    }
}

/// How often each character changed its place: 1 for text from right to left, 2 for what
/// runs to the right within it, such as every number.
fn levels(classes: &[Class], direction: Direction) -> Vec<u8> {
    let base = u8::from(direction == Direction::Left);
    let strong = |class: Class| matches!(class, Class::Leftward | Class::Rightward);
    // Whether the next character with a direction is one that runs to the left.
    let mut leftward = false;
    let mut before_leftward: Vec<bool> = classes
        .iter()
        .rev()
        .map(|&class| {
            if strong(class) {
                leftward = class == Class::Leftward;
            }
            leftward
        })
        .collect();
    before_leftward.reverse();
    let mut after_leftward = false;
    let mut levels = Vec::with_capacity(classes.len());
    for (&class, before_leftward) in classes.iter().zip(before_leftward) {
        if strong(class) {
            after_leftward = class == Class::Leftward;
        }
        levels.push(match class {
            Class::Leftward => 1,
            Class::Rightward => base * 2,
            Class::Number if direction == Direction::Left => 2,
            Class::Number => 2 * u8::from(after_leftward && before_leftward),
            _ => base,
        });
    }
    let weak = |class: &Class| matches!(class, Class::Neutral | Class::Separator);
    let mut index = 0;
    while index < classes.len() {
        let end = index
            + classes[index..]
                .iter()
                .take_while(|class| weak(class))
                .count();
        if end > index && index > 0 && end < classes.len() {
            let (before, after) = (classes[index - 1], classes[end]);
            let (low, high) = (levels[index - 1], levels[end]);
            let numbers = (before, after) == (Class::Number, Class::Number);
            let decimal = numbers && classes[index..end] == [Class::Separator];
            let level = if low == 2 && high == 2 && (decimal || !numbers) {
                2
            } else {
                low.min(high).min(1)
            };
            levels[index..end].fill(level);
        }
        index = end + 1;
    }
    levels
}

/// Brackets are named by what they do, not by how they look.
fn mirrored(text: &str) -> &str {
    match text {
        "(" => ")",
        ")" => "(",
        "[" => "]",
        "]" => "[",
        "{" => "}",
        "}" => "{",
        "<" => ">",
        ">" => "<",
        "«" => "»",
        "»" => "«",
        text => text,
    }
}
