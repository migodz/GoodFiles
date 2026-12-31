//! The order of names, the same as in folders and in Windows.

use gf_contracts::browse::ChineseCollation;

/// Bytes that compare like the names they come from.
#[cfg(windows)]
pub fn sort_key(name: &str, collation: ChineseCollation) -> Vec<u8> {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Globalization::{
        LCMAP_SORTKEY, LCMapStringEx, NORM_IGNORECASE, SORT_DIGITSASNUMBERS,
    };
    use windows::core::{PCWSTR, w};
    let locale: PCWSTR = match collation {
        ChineseCollation::Pinyin => w!("zh-CN"),
        ChineseCollation::Stroke => w!("zh-CN_stroke"),
    };
    let units: Vec<u16> = name.encode_utf16().collect();
    if units.is_empty() {
        return vec![];
    }
    let flags = LCMAP_SORTKEY | NORM_IGNORECASE.0 | SORT_DIGITSASNUMBERS.0;
    let map = |target: Option<&mut [u16]>| {
        // SAFETY: the name and the target live until the call returns. With this flag the
        // length of the target counts as bytes, so only half of it is used.
        unsafe { LCMapStringEx(locale, flags, &units, target, None, None, LPARAM(0)) }
    };
    let mut target = vec![0_u16; map(None).max(0) as usize];
    let written = map(Some(&mut target));
    let mut key: Vec<u8> = target.into_iter().flat_map(u16::to_ne_bytes).collect();
    key.truncate(written.max(0) as usize);
    key
}

/// Other systems are only used for development.
#[cfg(not(windows))]
pub fn sort_key(name: &str, _collation: ChineseCollation) -> Vec<u8> {
    name.to_lowercase().into_bytes()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn names_are_sorted_as_in_folders() {
        for (collation, names) in [
            (
                ChineseCollation::Pinyin,
                [
                    "a2.txt", "A10.txt", "b.txt", "阿姨", "图 2", "图 10", "一月", "重要",
                ],
            ),
            (
                ChineseCollation::Stroke,
                [
                    "a2.txt", "A10.txt", "b.txt", "一月", "阿姨", "图 2", "图 10", "重要",
                ],
            ),
        ] {
            let keys = names.map(|name| sort_key(name, collation));
            assert!(keys.is_sorted(), "{keys:?}");
        }
        let key = |name| sort_key(name, ChineseCollation::Pinyin);
        assert_eq!(key("Report.TXT"), key("report.txt"));
        assert!(key("").is_empty());
    }
}
