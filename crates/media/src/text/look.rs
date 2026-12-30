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
    /// Such as 2026年3月5日. Tells whether months and days have two digits.
    ChineseDate(bool),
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
            match shown.contains('年') && shown.contains('月') && shown.contains('日') {
                true => Self::ChineseDate(kept.contains("mm")),
                false => Self::Date,
            }
        } else if kept.contains(['h', 's']) {
            Self::Time
        } else if kept.contains('m') {
            Self::Date
        } else {
            Digits::of(&signs).map_or(Self::Plain, Self::Number)
        }
    }

    /// Of the formats that a file does not describe, by their numbers.
    pub fn built_in(number: u16) -> Self {
        let digits = |decimals, grouped, percent| {
            Self::Number(Digits {
                whole: 1,
                least: decimals,
                most: decimals,
                grouped,
                percent,
                ..Digits::default()
            })
        };
        match number {
            1 => digits(0, false, false),
            2 => digits(2, false, false),
            3 | 37 | 38 => digits(0, true, false),
            4 | 39 | 40 => digits(2, true, false),
            9 => digits(0, false, true),
            10 => digits(2, false, true),
            14..=17 | 22 | 27..=31 | 36 | 50..=54 | 57 | 58 => Self::Date,
            18..=21 | 32..=35 | 45 | 47 | 55 | 56 => Self::Time,
            46 => Self::Duration,
            _ => Self::Plain,
        }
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
    /// `None` for what is not simple: fractions, powers of ten, digits divided by other
    /// characters, and thousands instead of ones.
    fn of(signs: &[Sign]) -> Option<Self> {
        let is_digit = |sign: &Sign| !sign.1 && matches!(sign.0, '0' | '#' | '?');
        let is_part = |sign: &Sign| is_digit(sign) || !sign.1 && matches!(sign.0, '.' | ',');
        let start = signs.iter().position(is_digit)?;
        let (before, rest) = signs.split_at(start);
        let count = rest.iter().take_while(|sign| is_part(sign)).count();
        let (number, after) = rest.split_at(count);
        if after.iter().any(is_part) {
            return None;
        }
        let number: String = number.iter().map(|sign| sign.0).collect();
        let (whole, decimals) = number.split_once('.').unwrap_or((&number, ""));
        if whole.ends_with(',') || decimals.contains([',', '.']) {
            return None;
        }
        let zeros = |digits: &str| digits.chars().filter(|c| *c == '0').count();
        let affix = |signs: &[Sign]| {
            let shown = signs.iter().map(|sign| sign.0);
            let shown: Vec<char> = shown.filter(|c| !c.is_whitespace()).collect();
            // `@`, `e` and `/` have a meaning of their own.
            let special = |sign: &Sign| !sign.1 && matches!(sign.0, '@' | 'e' | '/');
            let mut affix = Affix::default();
            affix.get_mut(..shown.len())?.copy_from_slice(&shown);
            (!signs.iter().any(special)).then_some(affix)
        };
        Some(Self {
            before: affix(before)?,
            after: affix(after)?,
            whole: u8::try_from(zeros(whole)).ok()?,
            least: u8::try_from(zeros(decimals)).ok()?,
            most: u8::try_from(decimals.len()).ok()?,
            grouped: whole.contains(','),
            percent: signs.contains(&('%', false)),
        })
    }

    fn write(self, number: f64, to: &mut String) {
        let number = if self.percent { number * 100.0 } else { number };
        // Programs round what they show, in which 1.005 is not a little less than that.
        let number = number * (1.0 + 1e-15);
        let digits = format!("{:.*}", self.most.min(15).into(), number.abs());
        let (whole, decimals) = digits.split_once('.').unwrap_or((&digits, ""));
        let least = decimals.len().min(self.least.into());
        let (fixed, open) = decimals.split_at(least);
        let decimals = [fixed, open.trim_end_matches('0')].concat();
        if number < 0.0 && digits.contains(|c| matches!(c, '1'..='9')) {
            to.push('-');
        }
        let affix = |affix: Affix| affix.into_iter().filter(|c| *c != '\0');
        to.extend(affix(self.before));
        let zeros = usize::from(self.whole).saturating_sub(whole.len());
        for index in 0..zeros + whole.len() {
            if self.grouped && index > 0 && (zeros + whole.len() - index).is_multiple_of(3) {
                to.push(',');
            }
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
            Look::ChineseDate(true) => write!(cells, "{year}年{month:02}月{day:02}日 "),
            Look::ChineseDate(false) => write!(cells, "{year}年{month}月{day}日 "),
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
            ("0.00%;[Red]-0.00%", -0.125, "-12.50%"),
            ("00000", 42.0, "00042"),
            ("0.00", -0.001, "0.00"),
            // Not simple.
            ("0.00E+00", 12345.0, "12345"),
            ("# ?/?", 0.5, "0.5"),
            ("0,", 12345.0, "12345"),
            ("000-0000", 5_551_234.0, "5551234"),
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
