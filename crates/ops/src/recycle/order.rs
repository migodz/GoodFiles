//! Orders names as the listing of a folder does.

use gf_contracts::browse::ChineseCollation;
use std::ffi::OsStr;

/// Makes sort keys. Comparing the bytes of two keys gives the order of the names.
#[cfg(windows)]
pub struct Order {
    locale: windows::core::PCWSTR,
    buffer: Vec<u16>,
}

#[cfg(windows)]
impl Order {
    pub fn new(collation: ChineseCollation) -> Self {
        Self {
            locale: match collation {
                ChineseCollation::Pinyin => windows::core::w!("zh-CN"),
                ChineseCollation::Stroke => windows::core::w!("zh-CN_stroke"),
            },
            buffer: vec![0; 4096],
        }
    }

    pub fn key(&mut self, name: &OsStr) -> Vec<u8> {
        use windows::Win32::Foundation::LPARAM;
        use windows::Win32::Globalization::{LCMAP_SORTKEY, LCMapStringEx, SORT_DIGITSASNUMBERS};
        let name = crate::names::wide(name);
        if name.is_empty() {
            return vec![];
        }
        loop {
            // SAFETY: Windows writes at most as many bytes as the buffer has units, and reads
            // the name only as far as its length says.
            let length = unsafe {
                LCMapStringEx(
                    self.locale,
                    LCMAP_SORTKEY | SORT_DIGITSASNUMBERS.0,
                    &name,
                    Some(&mut self.buffer),
                    None,
                    None,
                    LPARAM(0),
                )
            };
            if length > 0 {
                let units = self.buffer.iter().flat_map(|unit| unit.to_le_bytes());
                return units.take(length as usize).collect();
            }
            // Enough for the longest path. Without an order of Windows any other has to do.
            if self.buffer.len() >= 1 << 20 {
                return name.iter().flat_map(|unit| unit.to_be_bytes()).collect();
            }
            self.buffer.resize(self.buffer.len() * 4, 0);
        }
    }
}

/// Only for development and tests: numbers count as numbers, everything else follows Unicode.
#[cfg(not(windows))]
pub struct Order;

#[cfg(not(windows))]
impl Order {
    pub fn new(_: ChineseCollation) -> Self {
        Self
    }

    pub fn key(&mut self, name: &OsStr) -> Vec<u8> {
        let text = name.to_string_lossy().to_lowercase();
        let mut key = vec![];
        let mut rest = text.as_str();
        while let Some(first) = rest.chars().next() {
            let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            if after.len() == rest.len() {
                let (character, after) = rest.split_at(first.len_utf8());
                key.extend(character.bytes());
                rest = after;
                continue;
            }
            let number = rest[..rest.len() - after.len()].trim_start_matches('0');
            // A longer number is a larger one.
            key.extend([b'0', number.len() as u8]);
            key.extend(number.bytes());
            rest = after;
        }
        key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_count_as_numbers_and_letter_case_does_not() {
        let mut order = Order::new(ChineseCollation::Pinyin);
        let mut names = ["b", "A10", "a9", "报告", "B1", "a 1"];
        names.sort_by_key(|name| order.key(name.as_ref()));
        assert_eq!(names, ["a 1", "a9", "A10", "b", "B1", "报告"]);
    }

    /// Wine does not know these orders.
    #[cfg(windows)]
    #[test]
    fn chinese_goes_by_pinyin_or_strokes() {
        if std::env::var_os("CI").is_none() {
            return;
        }
        let sorted = |collation| {
            let mut order = Order::new(collation);
            let mut names = ["一", "安", "中", "大"];
            names.sort_by_key(|name| order.key(name.as_ref()));
            names
        };
        assert_eq!(sorted(ChineseCollation::Pinyin), ["安", "大", "一", "中"]);
        assert_eq!(sorted(ChineseCollation::Stroke), ["一", "大", "中", "安"]);
    }
}
