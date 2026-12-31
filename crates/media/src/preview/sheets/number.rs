//! Number formats of Excel, such as `#,##0.00;[Red]-#,##0.00`, for the usual cases.

use std::fmt::Write;

/// Longer codes are not from Excel, which allows 255 characters.
const LONGEST: usize = 1024;
/// Digits after the point; Excel allows 30.
const MOST_DECIMALS: usize = 30;

/// A number or a point in time, as the workbook stores it.
#[derive(Clone, Copy)]
pub enum Value {
    Number(f64),
    Time(Time),
}

#[derive(Clone, Copy, Default)]
pub struct Time {
    /// Days since the beginning of 1900 or 1904, for durations.
    pub days: f64,
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub ms: u32,
}

/// The code of a built-in format whose look depends on the region, or `None` for the others.
/// Those of the Chinese edition of Excel, because the workbook does not say which it was.
pub fn regional(id: u32) -> Option<&'static str> {
    Some(match id {
        14 => "yyyy/m/d",
        22 => "yyyy/m/d h:mm",
        27 | 36 | 50 | 52 | 57 => "yyyy\"年\"m\"月\"",
        28 | 29 | 51 | 53 | 54 | 58 => "m\"月\"d\"日\"",
        30 => "m-d-yy",
        31 => "yyyy\"年\"m\"月\"d\"日\"",
        32 => "h\"时\"mm\"分\"",
        33 => "h\"时\"mm\"分\"ss\"秒\"",
        34 | 55 => "上午/下午h\"时\"mm\"分\"",
        35 | 56 => "上午/下午h\"时\"mm\"分\"ss\"秒\"",
        _ => return None,
    })
}

#[derive(Debug, PartialEq, Clone)]
enum Part {
    Literal(String),
    /// `0`, `#` or `?`.
    Digit(char),
    Point,
    Comma,
    Percent,
    /// Whether a positive exponent has a sign.
    Exponent(bool),
    Slash,
    General,
    Text,
    /// Letter in lower case and how often it stands there; `n` for minutes.
    Date(char, usize),
    /// Hours, minutes or seconds that do not start again at 24 or 60.
    Elapsed(char, usize),
    /// Before and after noon.
    Noon(&'static str, &'static str),
}

struct Section {
    parts: Vec<Part>,
    /// Operator and limit, as in `[>=100]`.
    condition: Option<(String, f64)>,
}

/// A format code that has been read.
pub struct Format(Vec<Section>);

impl Format {
    pub fn new(code: &str) -> Self {
        let code = &code[..code.floor_char_boundary(LONGEST)];
        let mut sections = Vec::new();
        let mut rest = code;
        loop {
            let (section, after) = read_section(rest);
            sections.push(section);
            match after {
                Some(after) if sections.len() < 4 => rest = after,
                _ => return Self(sections),
            }
        }
    }

    /// As Excel shows the value in a column that is wide enough.
    pub fn show(&self, value: Value) -> String {
        let number = match value {
            Value::Number(number) => number,
            Value::Time(time) => time.days,
        };
        let Some((section, unsigned)) = self.section(number) else {
            return general(number);
        };
        let shown = match value {
            _ if section
                .parts
                .iter()
                .any(|part| matches!(part, Part::General)) =>
            {
                let number = if unsigned { number.abs() } else { number };
                let show = |part: &Part| match part {
                    Part::General => general(number),
                    Part::Literal(text) => text.clone(),
                    _ => String::new(),
                };
                section.parts.iter().map(show).collect()
            }
            Value::Time(time) if section.is_time() => show_time(&section.parts, &time),
            _ => {
                let sign = if number < 0.0 && !unsigned { "-" } else { "" };
                let text = show_number(&section.parts, number.abs());
                // Nothing but zeros has no sign.
                match text.contains(|c| matches!(c, '1'..='9')) {
                    true => format!("{sign}{text}"),
                    false => text,
                }
            }
        };
        shown.trim().to_owned()
    }

    /// Text goes through the fourth section, if there is one, such as `@"："`.
    pub fn show_text(&self, text: &str) -> String {
        let section = self
            .0
            .iter()
            .find(|section| section.parts.contains(&Part::Text));
        let Some(section) = section else {
            return text.to_owned();
        };
        let show = |part: &Part| match part {
            Part::Text => text.to_owned(),
            Part::Literal(literal) => literal.clone(),
            _ => String::new(),
        };
        section
            .parts
            .iter()
            .map(show)
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    /// The section for a number, and whether it shows negative numbers without a sign because
    /// it is only for them.
    fn section(&self, number: f64) -> Option<(&Section, bool)> {
        let sections = &self.0;
        if sections.iter().any(|section| section.condition.is_some()) {
            let fits = |section: &&Section| match &section.condition {
                None => true,
                Some((operator, limit)) => match operator.as_str() {
                    ">" => number > *limit,
                    ">=" => number >= *limit,
                    "<" => number < *limit,
                    "<=" => number <= *limit,
                    "<>" => number != *limit,
                    _ => number == *limit,
                },
            };
            return sections.iter().find(fits).map(|section| (section, false));
        }
        let numbers = match sections.len() {
            4 => 3,
            count => count,
        };
        match numbers {
            1 => sections.first().map(|section| (section, false)),
            _ if number < 0.0 => sections.get(1).map(|section| (section, true)),
            3 if number == 0.0 => sections.get(2).map(|section| (section, false)),
            _ => sections.first().map(|section| (section, false)),
        }
    }
}

impl Section {
    fn is_time(&self) -> bool {
        self.parts
            .iter()
            .any(|part| matches!(part, Part::Date(..) | Part::Elapsed(..) | Part::Noon(..)))
    }
}

/// Reads up to the next `;` and returns what follows it.
fn read_section(code: &str) -> (Section, Option<&str>) {
    let mut section = Section {
        parts: vec![],
        condition: None,
    };
    let mut rest = code;
    let mut literal = String::new();
    let mut after = None;
    while let Some(c) = rest.chars().next() {
        let next = &rest[c.len_utf8()..];
        let lower = c.to_ascii_lowercase();
        let starts = |word: &str| {
            let start = rest.get(..word.len());
            start.is_some_and(|start| start.eq_ignore_ascii_case(word))
        };
        let mut part = None;
        match c {
            ';' => {
                after = Some(next);
                break;
            }
            '"' => {
                let (text, end) = next.split_once('"').unwrap_or((next, ""));
                literal.push_str(text);
                rest = end;
                continue;
            }
            '\\' | '!' => {
                literal.extend(next.chars().next());
                rest = next
                    .get(next.chars().next().map_or(0, char::len_utf8)..)
                    .unwrap_or("");
                continue;
            }
            // A space as wide as the next character, and a character that fills the column.
            '_' | '*' => {
                if c == '_' {
                    literal.push(' ');
                }
                rest = next
                    .get(next.chars().next().map_or(0, char::len_utf8)..)
                    .unwrap_or("");
                continue;
            }
            '[' => {
                let (inside, end) = next.split_once(']').unwrap_or((next, ""));
                rest = end;
                let letter = inside.chars().next().unwrap_or(' ').to_ascii_lowercase();
                if let Some(currency) = inside.strip_prefix('$') {
                    literal.push_str(currency.split('-').next().unwrap_or(""));
                } else if let Some(limit) = condition(inside) {
                    section.condition = Some(limit);
                } else if matches!(letter, 'h' | 'm' | 's')
                    && inside.chars().all(|c| c.eq_ignore_ascii_case(&letter))
                {
                    push(
                        &mut section.parts,
                        &mut literal,
                        Part::Elapsed(letter, inside.len()),
                    );
                }
                continue;
            }
            _ if starts("general") => {
                part = Some((Part::General, "general".len()));
            }
            _ if starts("am/pm") => part = Some((Part::Noon("AM", "PM"), 5)),
            _ if starts("a/p") => part = Some((Part::Noon("A", "P"), 3)),
            _ if rest.starts_with("上午/下午") => {
                part = Some((Part::Noon("上午", "下午"), "上午/下午".len()));
            }
            '0' | '#' | '?' => part = Some((Part::Digit(c), 1)),
            '.' => part = Some((Part::Point, 1)),
            ',' => part = Some((Part::Comma, 1)),
            '%' => part = Some((Part::Percent, 1)),
            '/' => part = Some((Part::Slash, 1)),
            '@' => part = Some((Part::Text, 1)),
            _ if starts("e+") || starts("e-") => {
                part = Some((Part::Exponent(rest.as_bytes().get(1) == Some(&b'+')), 2));
            }
            _ if matches!(lower, 'y' | 'm' | 'd' | 'h' | 's' | 'a' | 'e' | 'g' | 'b') => {
                let run = rest
                    .chars()
                    .take_while(|c| c.eq_ignore_ascii_case(&lower))
                    .count();
                part = Some((Part::Date(lower, run), run));
            }
            _ => literal.push(c),
        }
        match part {
            Some((part, length)) => {
                push(&mut section.parts, &mut literal, part);
                rest = rest.get(length..).unwrap_or("");
            }
            None => rest = next,
        }
    }
    if !literal.is_empty() {
        section.parts.push(Part::Literal(literal));
    }
    find_minutes(&mut section.parts);
    (section, after)
}

fn push(parts: &mut Vec<Part>, literal: &mut String, part: Part) {
    if !literal.is_empty() {
        parts.push(Part::Literal(std::mem::take(literal)));
    }
    parts.push(part);
}

fn condition(text: &str) -> Option<(String, f64)> {
    let end = text.find(|c| !matches!(c, '<' | '>' | '='))?;
    let (operator, limit) = text.split_at(end);
    (!operator.is_empty()).then_some((operator.to_owned(), limit.trim().parse().ok()?))
}

/// `m` stands for minutes after hours and before seconds, otherwise for months.
fn find_minutes(parts: &mut [Part]) {
    let letters: Vec<(usize, char)> = parts
        .iter()
        .enumerate()
        .filter_map(|(at, part)| match part {
            Part::Date(letter, _) | Part::Elapsed(letter, _) => Some((at, *letter)),
            _ => None,
        })
        .collect();
    for (index, &(at, letter)) in letters.iter().enumerate() {
        let before = index.checked_sub(1).and_then(|before| letters.get(before));
        let after = letters.get(index + 1);
        if letter == 'm'
            && (before.is_some_and(|(_, letter)| *letter == 'h')
                || after.is_some_and(|(_, letter)| *letter == 's'))
            && let Some(Part::Date(letter, _)) = parts.get_mut(at)
        {
            *letter = 'n';
        }
    }
}

fn show_time(parts: &[Part], time: &Time) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    const CHINESE_DAYS: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];
    let twelve = parts.iter().any(|part| matches!(part, Part::Noon(..)));
    let weekday = || {
        let days = crate::preview::days_from_civil(time.year, time.month as u8, time.day as u8);
        // The first of January 1970 was a Thursday.
        (days.unwrap_or(0) + 3).rem_euclid(7) as usize
    };
    let hour = match (twelve, time.hour) {
        (false, hour) => hour,
        (true, 0 | 12) => 12,
        (true, hour) => hour % 12,
    };
    let mut text = String::new();
    // Digits after the point of the seconds.
    let mut fraction = 0;
    let mut decimals = parts.iter().peekable();
    while let Some(part) = decimals.next() {
        // Writing to a string cannot fail.
        let _ = match part {
            Part::Literal(literal) => write!(text, "{literal}"),
            Part::Slash => write!(text, "/"),
            Part::Comma => write!(text, ","),
            Part::Noon(before, after) => {
                write!(text, "{}", if time.hour < 12 { before } else { after })
            }
            Part::Point if matches!(decimals.peek(), Some(Part::Digit(_))) => {
                fraction = 100;
                write!(text, ".")
            }
            Part::Point => write!(text, "."),
            Part::Digit(_) if fraction > 0 => {
                let digit = time.ms / fraction % 10;
                fraction /= 10;
                write!(text, "{digit}")
            }
            Part::Elapsed(unit, width) => {
                let per_day = match unit {
                    'h' => 24.0,
                    'm' => 1440.0,
                    _ => 86400.0,
                };
                // Values such as 1.9999999 come from the way in which times are stored.
                let count = (time.days * per_day + 1e-6).floor();
                write!(text, "{count:0width$}")
            }
            Part::Date(letter, count) => match (letter, count) {
                ('y', 1 | 2) => write!(text, "{:02}", time.year % 100),
                ('y' | 'e', _) => write!(text, "{}", time.year),
                ('m', 1) => write!(text, "{}", time.month),
                ('m', 2) => write!(text, "{:02}", time.month),
                ('m', count) => {
                    let name = MONTHS
                        .get(time.month.saturating_sub(1) as usize)
                        .unwrap_or(&"");
                    let length = match count {
                        3 => 3,
                        5 => 1,
                        _ => name.len(),
                    };
                    write!(text, "{}", name.get(..length).unwrap_or(name))
                }
                ('d', 1) => write!(text, "{}", time.day),
                ('d', 2) => write!(text, "{:02}", time.day),
                ('d', 3) => write!(text, "{}", &DAYS[weekday()][..3]),
                ('d', _) => write!(text, "{}", DAYS[weekday()]),
                ('a', 3) => write!(text, "{}", CHINESE_DAYS[weekday()]),
                ('a', _) => write!(text, "星期{}", CHINESE_DAYS[weekday()]),
                ('h', 1) => write!(text, "{hour}"),
                ('h', _) => write!(text, "{hour:02}"),
                ('n', 1) => write!(text, "{}", time.minute),
                ('n', _) => write!(text, "{:02}", time.minute),
                ('s', 1) => write!(text, "{}", time.second),
                ('s', _) => write!(text, "{:02}", time.second),
                _ => Ok(()),
            },
            _ => Ok(()),
        };
    }
    text
}

/// Digits of a positive number, rounded as a person does: 2.675 becomes 2.68, although the
/// computer stores a little less than that. Returns those before and after the point.
fn digits(number: f64, decimals: usize) -> (String, String) {
    // Excel counts with 15 digits.
    let exact = format!("{number:.14e}");
    let (mantissa, exponent) = exact.split_once('e').unwrap_or(("0", "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let mut digits: Vec<u8> = mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| b - b'0')
        .collect();
    // Number of digits that stay; the one after them decides.
    let point = exponent + 1;
    let keep = point.saturating_add(decimals as i32);
    if keep < 0 {
        digits = vec![];
    } else if (keep as usize) < digits.len() {
        let up = digits[keep as usize] >= 5;
        digits.truncate(keep as usize);
        if up {
            let carried = digits.iter_mut().rev().all(|digit| {
                *digit = (*digit + 1) % 10;
                *digit == 0
            });
            if carried {
                digits.insert(0, 1);
                return split(&digits, point + 1, decimals);
            }
        }
    }
    split(&digits, point, decimals)
}

/// `point` is the number of digits before the point.
fn split(digits: &[u8], point: i32, decimals: usize) -> (String, String) {
    let digit = |at: i32| {
        let digit = usize::try_from(at).ok().and_then(|at| digits.get(at));
        char::from(b'0' + digit.copied().unwrap_or(0))
    };
    let whole = (0..point).map(digit).collect();
    (whole, (point..point + decimals as i32).map(digit).collect())
}

fn show_number(parts: &[Part], mut number: f64) -> String {
    if parts.contains(&Part::Slash) && parts.iter().any(|part| matches!(part, Part::Digit(_))) {
        return show_fraction(parts, number);
    }
    let exponent_at = parts
        .iter()
        .position(|part| matches!(part, Part::Exponent(_)));
    let (mantissa, scale) = parts.split_at(exponent_at.unwrap_or(parts.len()));
    let point = mantissa.iter().position(|part| *part == Part::Point);
    let (whole_parts, decimal_parts) = mantissa.split_at(point.unwrap_or(mantissa.len()));
    let is_digit = |part: &&Part| matches!(part, Part::Digit(_));
    let decimals = decimal_parts
        .iter()
        .filter(is_digit)
        .count()
        .min(MOST_DECIMALS);
    let places = whole_parts.iter().filter(is_digit).count();

    let percents = parts.iter().filter(|part| **part == Part::Percent).count();
    number *= 100_f64.powi(percents.min(5) as i32);
    // Commas after the last digit divide by a thousand each, those between digits group.
    let last = mantissa
        .iter()
        .rposition(|part| matches!(part, Part::Digit(_)));
    let trailing = mantissa.iter().skip(last.map_or(0, |last| last + 1));
    let thousands = trailing.take_while(|part| **part == Part::Comma).count();
    number /= 1000_f64.powi(thousands.min(10) as i32);
    let first = whole_parts
        .iter()
        .position(|part| matches!(part, Part::Digit(_)));
    let last = whole_parts
        .iter()
        .rposition(|part| matches!(part, Part::Digit(_)));
    let grouped = first
        .zip(last)
        .is_some_and(|(first, last)| whole_parts[first..last].contains(&Part::Comma));

    let mut exponent = 0;
    if exponent_at.is_some() && number > 0.0 {
        let step = places.max(1) as i32;
        exponent = number.log10().floor() as i32;
        let size = number;
        let scaled = |exponent: i32| size / 10_f64.powi(exponent);
        // Rounding can make 9.99 a 10.
        let (whole, _) = digits(scaled(exponent), decimals);
        exponent += i32::from(whole.len() > 1);
        exponent = exponent.div_euclid(step) * step;
        number = scaled(exponent);
    }
    let (whole, fraction) = digits(number, decimals);
    let whole = whole.trim_start_matches('0');
    let mut text = show_whole(whole_parts, whole, places, grouped);
    show_decimals(decimal_parts, &fraction, &mut text);
    if let Some((Part::Exponent(plus), scale)) = scale.split_first() {
        text.push('E');
        if exponent < 0 {
            text.push('-');
        } else if *plus {
            text.push('+');
        }
        let width = scale
            .iter()
            .filter(|part| **part == Part::Digit('0'))
            .count();
        let _ = write!(text, "{:0width$}", exponent.unsigned_abs());
        text.extend(scale.iter().filter_map(|part| match part {
            Part::Literal(literal) => Some(literal.as_str()),
            _ => None,
        }));
    }
    text
}

/// From the right, as every place takes one digit and the first all that are left.
fn show_whole(parts: &[Part], whole: &str, places: usize, grouped: bool) -> String {
    let mut pieces: Vec<String> = Vec::new();
    let mut rest = whole;
    let mut left = places;
    let mut written = 0;
    let mut put = |digit: char, piece: &mut String| {
        if grouped && written > 0 && written % 3 == 0 {
            piece.insert(0, ',');
        }
        piece.insert(0, digit);
        written += 1;
    };
    for part in parts.iter().rev() {
        let mut piece = String::new();
        match part {
            Part::Literal(literal) => piece.push_str(literal),
            Part::Percent => piece.push('%'),
            Part::Digit(kind) => {
                left -= 1;
                let count = if left == 0 {
                    rest.len()
                } else {
                    rest.len().min(1)
                };
                let (before, taken) = rest.split_at(rest.len() - count);
                rest = before;
                for digit in taken.chars().rev() {
                    put(digit, &mut piece);
                }
                match kind {
                    '0' if taken.is_empty() => put('0', &mut piece),
                    '?' if taken.is_empty() => piece.push(' '),
                    _ => {}
                }
            }
            _ => {}
        }
        pieces.push(piece);
    }
    // A code such as `.00` shows what stands before the point nevertheless.
    if places == 0 && parts.is_empty() {
        pieces.push(whole.to_owned());
    }
    pieces.into_iter().rev().collect()
}

fn show_decimals(parts: &[Part], fraction: &str, text: &mut String) {
    let mut digits = fraction.chars();
    for part in parts {
        match part {
            Part::Point => text.push('.'),
            Part::Literal(literal) => text.push_str(literal),
            Part::Percent => text.push('%'),
            Part::Digit(kind) => {
                let zeros = digits.as_str().bytes().all(|digit| digit == b'0');
                let digit = digits.next().unwrap_or('0');
                match kind {
                    '#' if zeros => {}
                    '?' if zeros => text.push(' '),
                    _ => text.push(digit),
                }
            }
            _ => {}
        }
    }
}

/// `# ?/?` with the nearest fraction, `# ?/8` with this one.
fn show_fraction(parts: &[Part], number: f64) -> String {
    let slash = parts
        .iter()
        .position(|part| *part == Part::Slash)
        .unwrap_or(0);
    let below = &parts[slash + 1..];
    let fixed: String = below
        .iter()
        .map_while(|part| match part {
            Part::Literal(text) => Some(text.trim()),
            Part::Digit('0') => Some("0"),
            _ => None,
        })
        .collect();
    let width = below
        .iter()
        .filter(|part| matches!(part, Part::Digit(_)))
        .count();
    let has_whole = parts[..slash]
        .iter()
        .any(|part| matches!(part, Part::Literal(text) if text.contains(' ')));
    let whole = if has_whole { number.trunc() } else { 0.0 };
    let rest = number - whole;
    let error = |below: u32| {
        let above = (rest * f64::from(below)).round();
        (rest - above / f64::from(below)).abs()
    };
    let below = match fixed.parse::<u32>() {
        Ok(below @ 1..=100_000) => below,
        _ => {
            let most = 10_u32.pow(width.clamp(1, 3) as u32);
            let mut best = 1;
            for below in 2..most {
                if error(below) + 1e-12 < error(best) {
                    best = below;
                }
            }
            best
        }
    };
    let above = (rest * f64::from(below)).round();
    if above >= f64::from(below) && has_whole {
        return format!("{}", whole + 1.0);
    }
    match (above == 0.0, whole == 0.0) {
        (true, _) => format!("{whole}"),
        (false, true) => format!("{above}/{below}"),
        (false, false) => format!("{whole} {above}/{below}"),
    }
}

/// The format "General": up to 11 characters.
pub fn general(number: f64) -> String {
    let size = number.abs();
    let sign = if number < 0.0 { "-" } else { "" };
    if size == 0.0 || !size.is_finite() {
        return "0".to_owned();
    }
    if size < 1e11 {
        let before = if size < 1.0 {
            1
        } else {
            size.log10().floor() as usize + 1
        };
        let decimals = 10_usize.saturating_sub(before);
        let (whole, fraction) = digits(size, decimals);
        let whole = whole.trim_start_matches('0');
        let whole = if whole.is_empty() { "0" } else { whole };
        let fraction = fraction.trim_end_matches('0');
        // Too many zeros at the beginning would hide what the number is.
        if size >= 1e-4 || fraction.trim_start_matches('0').len() >= 5 || is_short(size, decimals) {
            let point = if fraction.is_empty() { "" } else { "." };
            return format!("{sign}{whole}{point}{fraction}");
        }
    }
    let format = Format::new("0.#####E+00");
    let text = format.show(Value::Number(size));
    format!("{sign}{}", text.replace(".E", "E"))
}

/// Whether the decimals show the number completely.
fn is_short(number: f64, decimals: usize) -> bool {
    let (_, fraction) = digits(number, decimals);
    let shown = format!("0.{fraction}").parse::<f64>().unwrap_or(0.0);
    (shown - number).abs() < number * 1e-9
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_as_in_excel() {
        for (code, number, expected) in [
            ("General", 1234.5, "1234.5"),
            ("General", 0.1 + 0.2, "0.3"),
            ("General", 100.0 / 3.0, "33.33333333"),
            ("General", -13_812_345_678.0, "-13812345678"),
            ("General", 1_234_567_890_123.0, "1.23457E+12"),
            ("General", 0.000_012, "0.000012"),
            ("General", 0.000_000_123_456_789, "1.23457E-07"),
            ("0", 2.5, "3"),
            ("0.00", 2.675, "2.68"),
            ("0.00", 1.005, "1.01"),
            ("0.00", -0.001, "0.00"),
            ("0.00", 9.999, "10.00"),
            ("#,##0", 1_234_567.0, "1,234,567"),
            ("#,##0.00", -1234.5, "-1,234.50"),
            ("#,##0", 0.0, "0"),
            ("#,###", 0.0, ""),
            ("0%", 0.125, "13%"),
            ("0.00%", 0.12345, "12.35%"),
            ("0.0#", 1.5, "1.5"),
            ("0.0#", 1.0, "1.0"),
            ("000", 7.0, "007"),
            ("000-0000-0000", 13_812_345_678.0, "138-1234-5678"),
            ("0.00E+00", 12345.0, "1.23E+04"),
            ("0.00E+00", 0.000_999_9, "1.00E-03"),
            ("##0.0E+0", 12345.0, "12.3E+3"),
            ("#,##0,", 1_234_567.0, "1,235"),
            ("0.0,,\"M\"", 12_345_678.0, "12.3M"),
            ("0\"万\"", 5.0, "5万"),
            ("\"¥\"#,##0.00", 99.9, "¥99.90"),
            ("[$¥-804]#,##0.00", 1234.0, "¥1,234.00"),
            ("[$€-407]#,##0.00", -3.0, "-€3.00"),
            ("#,##0.00_);[Red](#,##0.00)", -5.0, "(5.00)"),
            ("0.00;-0.00;\"无\"", 0.0, "无"),
            (
                "_ * #,##0.00_ ;_ * -#,##0.00_ ;_ * \"-\"??_ ;_ @_ ",
                0.0,
                "-",
            ),
            (
                "_ * #,##0.00_ ;_ * -#,##0.00_ ;_ * \"-\"??_ ;_ @_ ",
                -8.5,
                "-8.50",
            ),
            ("[>=1000]0.0,\"k\";0", 1500.0, "1.5k"),
            ("[>=1000]0.0,\"k\";0", 15.0, "15"),
            ("# ?/?", 2.5, "2 1/2"),
            ("# ??/??", 0.333_333_333, "1/3"),
            ("# ?/8", 1.375, "1 3/8"),
            (".00", 0.5, ".50"),
            ("", 1.0, "1"),
        ] {
            assert_eq!(
                Format::new(code).show(Value::Number(number)),
                expected,
                "{code}"
            );
        }
    }

    #[test]
    fn times_look_as_in_excel() {
        let time = Time {
            days: 1.500_694_444_444,
            year: 2026,
            month: 1,
            day: 7,
            hour: 15,
            minute: 4,
            second: 9,
            ms: 250,
        };
        for (code, expected) in [
            ("yyyy/m/d", "2026/1/7"),
            ("yyyy-mm-dd hh:mm:ss", "2026-01-07 15:04:09"),
            ("yyyy\"年\"m\"月\"d\"日\"", "2026年1月7日"),
            ("d-mmm-yy", "7-Jan-26"),
            ("mmmm d, yyyy", "January 7, 2026"),
            ("ddd dddd", "Wed Wednesday"),
            ("[$-804]aaaa", "星期三"),
            ("h:mm AM/PM", "3:04 PM"),
            ("上午/下午h\"时\"mm\"分\"", "下午3时04分"),
            ("mm:ss.0", "04:09.2"),
            ("[h]:mm:ss", "36:04:09"),
            ("m/d/yy h:mm", "1/7/26 15:04"),
            ("General", "1.500694444"),
        ] {
            assert_eq!(
                Format::new(code).show(Value::Time(time)),
                expected,
                "{code}"
            );
        }
    }

    #[test]
    fn text_goes_through_its_section() {
        assert_eq!(Format::new("0;0;0;\"编号\"@").show_text("甲"), "编号甲");
        assert_eq!(Format::new("0.00").show_text("甲"), "甲");
    }

    #[test]
    fn damaged_codes_do_not_fail() {
        for code in [
            "\"",
            "\\",
            "_",
            "[",
            "[h",
            "0.0.0",
            "E+",
            "0E+",
            "/",
            "?/?",
            "%%%%%%%%%",
            ";;;;;",
            "[>=]",
            ",",
            "年\\月",
        ] {
            for number in [0.0, -1.5, 1e300, f64::MIN_POSITIVE, 1e-300] {
                Format::new(code).show(Value::Number(number));
                Format::new(code).show(Value::Time(Time {
                    days: number,
                    ..Time::default()
                }));
            }
        }
        Format::new(&"0".repeat(5000)).show(Value::Number(1.0));
    }
}
