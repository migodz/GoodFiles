//! How a workbook shows its numbers, as far as people search for that.

use super::sheets::Row;
use calamine::{ExcelDateTime, ExcelDateTimeType};
use std::fmt::Write;

/// Characters before or after a number, such as `¥`. Longer ones are rare.
type Affix = [char; 4];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Look {
    #[default]
    Plain,
    Number(Digits),
    /// A day, with the time if it has one.
    Date,
    /// Such as 2026年3月5日 or, without a part of it, 2026年3月 and 3月5日.
    ChineseDate {
        year: bool,
        day: bool,
        /// Digits of the month and of the day, at least.
        widths: (usize, usize),
    },
    Time,
    /// Hours that go on after 24.
    Duration,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Digits {
    before: Affix,
    after: Affix,
    /// Filled up with zeros to this length.
    whole: u8,
    /// Decimals that are always shown, and those that are shown unless they are zero.
    least: u8,
    most: u8,
    /// Thousands are divided by commas.
    grouped: bool,
    percent: bool,
    /// Characters within the number, such as those of a telephone number, each with how many
    /// digits follow.
    within: [Option<(char, u8)>; 4],
}

/// A character of a format code, and whether it stands for itself.
type Sign = (char, bool);

/// The part of a format code for positive numbers. `None` for hours that go on after 24.
fn signs_of(code: &str) -> Option<Vec<Sign>> {
    let mut code = code.chars();
    let mut signs = Vec::new();
    while let Some(c) = code.next() {
        match c {
            ';' => break,
            '"' => signs.extend(code.by_ref().take_while(|c| *c != '"').map(|c| (c, true))),
            '\\' => signs.extend(code.next().map(|c| (c, true))),
            // A space as wide as the next character, or that character again and again.
            '_' | '*' => {
                code.next();
            }
            '[' => {
                let inner: String = code.by_ref().take_while(|c| *c != ']').collect();
                if let Some(currency) = inner.strip_prefix('$') {
                    // The number of a language follows.
                    let currency = currency.split('-').next().unwrap_or("");
                    signs.extend(currency.chars().map(|c| (c, true)));
                } else if matches!(
                    &*inner.to_ascii_lowercase(),
                    "h" | "hh" | "m" | "mm" | "s" | "ss"
                ) {
                    return None;
                }
                // Others are colors and conditions.
            }
            c => signs.push((c.to_ascii_lowercase(), false)),
        }
    }
    Some(signs)
}

impl Look {
    /// From the code of a number format, such as `0.0%` or `yyyy-mm-dd`.
    pub fn of(code: &str) -> Self {
        let Some(signs) = signs_of(code) else {
            return Self::Duration;
        };
        let kept: String = signs
            .iter()
            .filter(|sign| !sign.1)
            .map(|sign| sign.0)
            .collect();
        let shown: String = signs.iter().map(|sign| sign.0).collect();
        if kept.contains("general") {
            Self::Plain
        } else if kept.contains(['y', 'd']) || kept.contains("mmm") {
            let (year, day) = (shown.contains('年'), shown.contains('日'));
            // Other letters `m` stand for minutes.
            let width = |mark: char, letter: char| {
                let before = signs.iter().take_while(|sign| sign.0 != mark);
                let count = before.fold(0, |count, sign| match *sign == (letter, false) {
                    true => count + 1,
                    false => 0,
                });
                count.min(2)
            };
            let is_whole = kept.contains('y') == year && kept.contains('d') == day;
            match shown.contains('月') && (year || day) && is_whole {
                true => Self::ChineseDate {
                    year,
                    day,
                    widths: (width('月', 'm'), width('日', 'd')),
                },
                false => Self::Date,
            }
        } else if kept.contains(['h', 's']) {
            Self::Time
        } else if kept.contains('m') {
            Self::Date
        } else {
            // Other numbers are divided in another way, or not at all.
            let is_for_some = ["[<", "[>", "[="].iter().any(|start| code.contains(start));
            Digits::of(&signs)
                .filter(|digits| !is_for_some || digits.within[0].is_none())
                .map_or(Self::Plain, Self::Number)
        }
    }

    /// Of the formats that a file does not describe, by their numbers. Some of them depend on
    /// the language of the program, which nobody knows: they have no sign for the currency, and
    /// show the whole date where some languages show a part of it or the time.
    pub fn built_in(number: u16) -> Self {
        Self::of(match number {
            1 => "0",
            2 => "0.00",
            3 | 5 | 6 | 37 | 38 | 41 | 42 => "#,##0",
            4 | 7 | 8 | 39 | 40 | 43 | 44 => "#,##0.00",
            9 => "0%",
            10 => "0.00%",
            14..=17 | 22 | 27..=31 | 34..=36 | 50..=58 => "yyyy-mm-dd",
            18..=21 | 32 | 33 | 45 | 47 => "h:mm:ss",
            46 => "[h]:mm:ss",
            _ => "General",
        })
    }

    /// For a number of which the workbook says that it is a time.
    pub fn of_time(self) -> Self {
        match self {
            Self::Plain | Self::Number(_) => Self::Date,
            time => time,
        }
    }

    pub fn is_time(self) -> bool {
        !matches!(self, Self::Plain | Self::Number(_))
    }
}

impl Digits {
    /// `None` for what is not simple: fractions, powers of ten and thousands instead of ones.
    fn of(signs: &[Sign]) -> Option<Self> {
        let is_digit = |sign: &Sign| !sign.1 && matches!(sign.0, '0' | '#' | '?');
        let is_part = |sign: &Sign| is_digit(sign) || !sign.1 && matches!(sign.0, '.' | ',');
        // `@`, `e` and `/` have a meaning of their own.
        let special = |sign: &Sign| !sign.1 && matches!(sign.0, '@' | 'e' | '/');
        if signs.iter().any(special) {
            return None;
        }
        let start = signs.iter().position(is_digit)?;
        let end = signs.iter().rposition(is_part)? + 1;
        let (before, number, after) = (&signs[..start], &signs[start..end], &signs[end..]);
        let mut within = [None; 4];
        let others = number.iter().enumerate().filter(|(_, sign)| !is_part(sign));
        for (count, (at, sign)) in others.enumerate() {
            let follow = number[at..].iter().filter(|sign| is_digit(sign)).count();
            *within.get_mut(count)? = Some((sign.0, u8::try_from(follow).ok()?));
        }
        let number: String = number.iter().filter(|s| is_part(s)).map(|s| s.0).collect();
        if within[0].is_some() && number.contains(['.', ',']) {
            return None;
        }
        let (whole, decimals) = number.split_once('.').unwrap_or((&number, ""));
        if whole.ends_with(',') || decimals.contains([',', '.']) {
            return None;
        }
        let zeros = |digits: &str| digits.chars().filter(|c| *c == '0').count();
        let affix = |signs: &[Sign]| {
            let shown = signs.iter().map(|sign| sign.0);
            let shown: Vec<char> = shown.filter(|c| !c.is_whitespace()).collect();
            let mut affix = Affix::default();
            affix.get_mut(..shown.len())?.copy_from_slice(&shown);
            Some(affix)
        };
        Some(Self {
            before: affix(before)?,
            after: affix(after)?,
            whole: u8::try_from(zeros(whole)).ok()?,
            least: u8::try_from(zeros(decimals)).ok()?,
            most: u8::try_from(decimals.len()).ok()?,
            grouped: whole.contains(','),
            percent: signs.contains(&('%', false)),
            within,
        })
    }

    fn write(self, number: f64, to: &mut String) {
        let (whole, decimals) = self.round(number.abs());
        let (whole, decimals) = (whole.as_str(), decimals.as_str());
        let least = decimals.len().min(self.least.into());
        let (fixed, open) = decimals.split_at(least);
        let decimals = [fixed, open.trim_end_matches('0')].concat();
        if number < 0.0 && [whole, &decimals].concat().contains(|c| c != '0') {
            to.push('-');
        }
        let affix = |affix: Affix| affix.into_iter().filter(|c| *c != '\0');
        to.extend(affix(self.before));
        let zeros = usize::from(self.whole).saturating_sub(whole.len());
        for index in 0..zeros + whole.len() {
            let follow = zeros + whole.len() - index;
            if self.grouped && index > 0 && follow.is_multiple_of(3) {
                to.push(',');
            }
            let within = self.within.iter().flatten();
            let within = within.filter(|(_, at)| index > 0 && usize::from(*at) == follow);
            to.extend(within.map(|(c, _)| c));
            let digit = index.checked_sub(zeros).and_then(|at| whole.get(at..=at));
            to.push_str(digit.unwrap_or("0"));
        }
        if !decimals.is_empty() {
            to.push('.');
            to.push_str(&decimals);
        }
        to.extend(affix(self.after));
        to.push(' ');
    }

    /// The digits before and after the point. Programs round what they show, which is 15
    /// digits, in which 1.005 is not a little less than that.
    fn round(self, number: f64) -> (String, String) {
        let shown = format!("{number:.14e}");
        let (digits, exponent) = shown.split_once('e').unwrap_or((&shown, "0"));
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let digits = digits.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0');
        // Zeros take the place of what is not there, before and after the 15 digits.
        let is_percent = self.percent && number != 0.0;
        let point = exponent + 1 + if is_percent { 2 } else { 0 };
        let missing = usize::try_from(1 - point).unwrap_or(0);
        let mut digits: Vec<u8> = std::iter::repeat_n(0, missing).chain(digits).collect();
        let point = usize::try_from(point).unwrap_or(0).max(1);
        let kept = point + usize::from(self.most.min(15));
        let up = digits.get(kept).is_some_and(|next| *next >= 5);
        digits.resize(kept, 0);
        let mut carry = up;
        for digit in digits.iter_mut().rev() {
            if !carry {
                break;
            }
            carry = *digit == 9;
            *digit = if carry { 0 } else { *digit + 1 };
        }
        let mut text: String = if carry { "1".into() } else { String::new() };
        text.extend(digits.iter().map(|digit| char::from(b'0' + digit)));
        let decimals = text.split_off(point + usize::from(carry));
        (text, decimals)
    }
}

pub fn write_number(number: f64, look: Look, from_1904: bool, row: &mut Row) {
    const LONGEST_EXACT: usize = 16;
    /// Programs show no more digits.
    const MOST_EXACT: f64 = 1e15;
    let cells = &mut row.cells;
    match look {
        Look::Number(digits) if number.abs() < MOST_EXACT => digits.write(number, cells),
        Look::Plain | Look::Number(_) => {
            let start = cells.len();
            // Writing to a string cannot fail.
            let _ = write!(cells, "{number} ");
            // Programs show 15 digits, so that 4.11 is not 4.1100000000000003.
            if cells.len() - start > LONGEST_EXACT
                && let Ok(shown) = format!("{number:.14e}").parse::<f64>()
            {
                cells.truncate(start);
                let _ = write!(cells, "{shown} ");
            }
        }
        look => {
            let kind = match look {
                Look::Duration => ExcelDateTimeType::TimeDelta,
                _ => ExcelDateTimeType::DateTime,
            };
            write_time(&ExcelDateTime::new(number, kind, from_1904), look, cells);
        }
    }
}

pub fn write_time(time: &ExcelDateTime, look: Look, cells: &mut String) {
    let days = time.as_f64();
    if look == Look::Duration {
        let seconds = (days * 86_400.0).round();
        let sign = if seconds < 0.0 { "-" } else { "" };
        let seconds = seconds.abs() as u64;
        let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
        let _ = write!(cells, "{sign}{hours}:{minutes:02}:{:02} ", seconds % 60);
        return;
    }
    let (year, month, day, hour, minute, second, _) = time.to_ymd_hms_milli();
    // A time without a day is less than one.
    if look != Look::Time && !(0.0..1.0).contains(&days) {
        let _ = match look {
            Look::ChineseDate {
                year: has_year,
                day: has_day,
                widths: (month_width, day_width),
            } => {
                if has_year {
                    let _ = write!(cells, "{year}年");
                }
                let _ = write!(cells, "{month:0month_width$}月");
                if has_day {
                    let _ = write!(cells, "{day:0day_width$}日");
                }
                write!(cells, " ")
            }
            _ => write!(cells, "{year}-{month:02}-{day:02} "),
        };
        if (hour, minute) == (0, 0) {
            return;
        }
    }
    let _ = write!(cells, "{hour:02}:{minute:02}");
    if look == Look::Time && second > 0 {
        let _ = write!(cells, ":{second:02}");
    }
    cells.push(' ');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_as_in_the_program() {
        const DAY: f64 = 46086.0;
        for (code, number, shown) in [
            ("General", 0.1 + 0.2, "0.3"),
            ("General", 4.11, "4.11"),
            ("0", 4.6, "5"),
            ("0.00", 1.005, "1.01"),
            ("0.0#", 1.5, "1.5"),
            ("0.###", 2.0, "2"),
            ("#,##0", 9_876_543.0, "9,876,543"),
            ("#,##0", 123.0, "123"),
            ("#,##0.00_);[Red](#,##0.00)", -1234.5, "-1,234.50"),
            (r##""¥"#,##0.00"##, 1_234_567.5, "¥1,234,567.50"),
            ("[$¥-804]#,##0.00", 1_234_567.5, "¥1,234,567.50"),
            (r"\¥#,##0.00;\¥\-#,##0.00", -5.0, "-¥5.00"),
            ("[$US$-409]#,##0", 1000.0, "US$1,000"),
            (
                r##"_ "¥"* #,##0.00_ ;_ "¥"* \-#,##0.00_ ;_ @_ "##,
                8.0,
                "¥8.00",
            ),
            (r#"0.0"元""#, 7.25, "7.3元"),
            ("0%", 0.12, "12%"),
            ("0%", 0.0, "0%"),
            ("0.0#%", -0.0, "0.0%"),
            ("0%", 0.001, "0%"),
            ("0.00%", 0.00005, "0.01%"),
            ("0.00%;[Red]-0.00%", -0.125, "-12.50%"),
            ("00000", 42.0, "00042"),
            ("0.00", -0.001, "0.00"),
            ("0.00", 0.005, "0.01"),
            ("0.00", 9.999, "10.00"),
            ("0", 0.4, "0"),
            ("0", 0.0004, "0"),
            ("0.0%", 0.99999, "100.0%"),
            // All of the 15 digits that a program keeps.
            ("0", 862_345_678_901_234.0, "862345678901234"),
            ("0", 510_105_491_231_002.0, "510105491231002"),
            ("0", 999_999_999_999_999.0, "999999999999999"),
            ("#,##0", 999_999_999_999_999.0, "999,999,999,999,999"),
            ("#,##0.00", 6_789_012_345_678.12, "6,789,012,345,678.12"),
            // Divided by other characters.
            ("000-0000-0000", 13_800_000_000.0, "138-0000-0000"),
            ("000-0000", 5_551_234.0, "555-1234"),
            (r"000\-00\-0000", 12_345_678.0, "012-34-5678"),
            (r"#\ ##0", 1234.0, "1 234"),
            (r"#\ ##0", 123.0, "123"),
            (r"(###)\ ###\-####", 2_155_551_234.0, "(215) 555-1234"),
            // Not simple.
            ("0.00E+00", 12345.0, "12345"),
            ("# ?/?", 0.5, "0.5"),
            ("0,", 12345.0, "12345"),
            (
                "[<=9999999]###-####;(###) ###-####",
                2_155_551_234.0,
                "2155551234",
            ),
            ("@", 5.0, "5"),
            ("%", 5.0, "5"),
            ("\"", 5.0, "5"),
            ("", 5.0, "5"),
            (r#""a long name" 0"#, 5.0, "5"),
            // Times.
            (r#"yyyy"年"m"月"d"日""#, DAY, "2026年3月5日"),
            (
                r#"yyyy"年"mm"月"dd"日";@"#,
                DAY + 0.5,
                "2026年03月05日 12:00",
            ),
            (r#"m"月"d"日";@"#, DAY, "3月5日"),
            // The second `mm` are minutes.
            (
                r#"yyyy"年"m"月"d"日" h"时"mm"分""#,
                DAY + 0.75,
                "2026年3月5日 18:00",
            ),
            (r#"h:mm m"月"dd"日""#, DAY, "3月05日"),
            (r#"[$-804]mm"月"dd"日""#, DAY, "03月05日"),
            (r#"yyyy"年"m"月";@"#, DAY, "2026年3月"),
            ("[$-804]yyyy/m/d h:mm", DAY + 0.75, "2026-03-05 18:00"),
            ("mm-yy", DAY, "2026-03-05"),
            ("yyyy-mm-dd", 0.75, "18:00"),
            ("h:mm AM/PM", 0.5, "12:00"),
            ("[h]:mm:ss", 1.5, "36:00:00"),
        ] {
            let mut row = Row::default();
            write_number(number, Look::of(code), false, &mut row);
            assert_eq!(row.cells.trim(), shown, "{code}");
        }
    }

    /// Nearly every program writes only the number of these.
    #[test]
    fn built_in_formats_look_as_in_the_program() {
        let expected = |number| match number {
            1 => "46087",
            2 => "46086.50",
            3 | 5 | 6 | 37 | 38 | 41 | 42 => "46,087",
            4 | 7 | 8 | 39 | 40 | 43 | 44 => "46,086.50",
            9 => "4608650%",
            10 => "4608650.00%",
            14..=17 | 22 | 27..=31 | 34..=36 | 50..=58 => "2026-03-05 12:00",
            18..=21 | 32 | 33 | 45 | 47 => "12:00",
            46 => "1106076:00:00",
            _ => "46086.5",
        };
        for number in 0..100 {
            let mut row = Row::default();
            write_number(46_086.5, Look::built_in(number), false, &mut row);
            assert_eq!(row.cells.trim(), expected(number), "{number}");
        }
        for (number, value, shown) in [
            (9, 0.12, "12%"),
            (10, 0.125, "12.50%"),
            (10, 1.0, "100.00%"),
            (31, 46_086.0, "2026-03-05"),
            (55, 46_086.0, "2026-03-05"),
            (9, 0.0, "0%"),
            (10, 0.0, "0.00%"),
        ] {
            let mut row = Row::default();
            write_number(value, Look::built_in(number), false, &mut row);
            assert_eq!(row.cells.trim(), shown);
        }
    }

    #[test]
    fn no_number_and_no_format_does_harm() {
        let long = "0".repeat(1000);
        for number in [f64::NAN, f64::INFINITY, -1e300, 1e300, 1e14, -0.0] {
            for code in ["yyyy", "h:mm", "[h]", "0%", "#,##0.000", &long, "0.00\"元"] {
                write_number(number, Look::of(code), true, &mut Row::default());
            }
            for look in 0..64 {
                write_number(number, Look::built_in(look), true, &mut Row::default());
            }
        }
    }
}
