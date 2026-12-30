//! Groups of rows: which one an item belongs to, and in what order they follow each other.

use crate::folder::Folder;
use crate::sort::kind_place;
use crate::tags::Tags;
use gf_contracts::browse::{DateRange, GroupKey, GroupLabel, SizeRange, SortKey, ViewSpec};
use std::collections::HashMap;

/// Decides the group of every row. Groups are told apart by a number, which also is their
/// place.
pub struct Grouping<'a> {
    by: By<'a>,
    /// The rows are sorted by what groups them, in the other direction.
    turned: bool,
}

enum By<'a> {
    Modified(Dates),
    Kind,
    Size,
    Tag(&'a Tags),
    Initial(Initials),
}

/// Items about which nothing is known are last, in both directions.
const LAST: u32 = 1 << 16;

impl<'a> Grouping<'a> {
    pub fn new(view: &ViewSpec, tags: &'a Tags) -> Option<Self> {
        let key = view.group?;
        Some(Self {
            by: match key {
                GroupKey::Modified => By::Modified(Dates::now()),
                GroupKey::Kind => By::Kind,
                GroupKey::Size => By::Size,
                GroupKey::Tag => By::Tag(tags),
                GroupKey::Initial => By::Initial(Initials::default()),
            },
            // The newest group comes first, unless the oldest files do.
            turned: match key {
                GroupKey::Modified => view.sort == SortKey::Modified && !view.descending,
                GroupKey::Kind => view.sort == SortKey::Kind && view.descending,
                GroupKey::Size => view.sort == SortKey::Size && view.descending,
                GroupKey::Tag => view.sort == SortKey::Tag && view.descending,
                GroupKey::Initial => view.sort == SortKey::Name && view.descending,
            },
        })
    }

    pub fn place(&mut self, folder: &Folder, entry: u32) -> u32 {
        let i = entry as usize;
        let number = match &mut self.by {
            By::Modified(dates) => match dates.range(folder.modified_ms(i)) {
                DateRange::Unknown => LAST,
                range => range as u32,
            },
            By::Kind => kind_place(folder.kind(i)),
            By::Size => match size_range(folder.size(i)) {
                SizeRange::Unknown => LAST,
                range => range as u32,
            },
            By::Tag(tags) => tags.of(entry).first().copied().unwrap_or(LAST),
            By::Initial(initials) => match initials.of(folder.units(i)) {
                '#' => LAST,
                letter => letter as u32,
            },
        };
        if self.turned && number != LAST {
            LAST - 1 - number
        } else {
            number
        }
    }

    /// Name of the group that this entry is in.
    pub fn label(&mut self, folder: &Folder, entry: u32) -> GroupLabel {
        let i = entry as usize;
        match &mut self.by {
            By::Modified(dates) => GroupLabel::Modified(dates.range(folder.modified_ms(i))),
            By::Kind => GroupLabel::Kind(folder.kind(i)),
            By::Size => GroupLabel::Size(size_range(folder.size(i))),
            By::Tag(tags) => {
                let first = tags.of(entry).first();
                GroupLabel::Tag(first.and_then(|&at| tags.list.get(at as usize).cloned()))
            }
            By::Initial(initials) => GroupLabel::Initial(initials.of(folder.units(i)).to_string()),
        }
    }
}

fn size_range(size: Option<u64>) -> SizeRange {
    const MB: u64 = 1024 * 1024;
    match size {
        None => SizeRange::Unknown,
        Some(..MB) => SizeRange::Small,
        Some(size) if size < 100 * MB => SizeRange::Medium,
        Some(size) if size < 1024 * MB => SizeRange::Large,
        Some(_) => SizeRange::Huge,
    }
}

/// When the ranges begin, the latest first. A range ends where one before it begins.
struct Dates([(i64, DateRange); 8]);

/// Year, month and day.
type Day = (i64, u32, u32);

impl Dates {
    fn now() -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_millis() as i64);
        Self::at(clock::day_of(now), clock::first_weekday(), clock::start_of)
    }

    /// `first_weekday` counts from Monday, which is 0. `start` tells when a day begins.
    fn at(today: Day, first_weekday: u32, start: impl Fn(Day) -> i64) -> Self {
        let number = day_number(today);
        let day = |back: i64| start(day_from_number(number - back));
        // 1970-01-01 was a Thursday.
        let weekday = (number + 3).rem_euclid(7);
        let into_week = (weekday - i64::from(first_weekday)).rem_euclid(7);
        let (year, month, _) = today;
        let last_month = if month == 1 {
            (year - 1, 12, 1)
        } else {
            (year, month - 1, 1)
        };
        Self([
            (day(-1), DateRange::Future),
            (day(0), DateRange::Today),
            (day(1), DateRange::Yesterday),
            (day(into_week), DateRange::ThisWeek),
            (day(into_week + 7), DateRange::LastWeek),
            (start((year, month, 1)), DateRange::ThisMonth),
            (start(last_month), DateRange::LastMonth),
            (start((year, 1, 1)), DateRange::ThisYear),
        ])
    }

    fn range(&self, time: Option<i64>) -> DateRange {
        let Some(time) = time else {
            return DateRange::Unknown;
        };
        let begun = self.0.iter().find(|(start, _)| time >= *start);
        begun.map_or(DateRange::Earlier, |(_, range)| *range)
    }
}

/// Days since 1970-01-01, in the calendar that is used today.
fn day_number((year, month, day): Day) -> i64 {
    // Years begin in March here, so that the leap day is the last one.
    let (month, day) = (i64::from(month), i64::from(day));
    let year = if month <= 2 { year - 1 } else { year };
    let of_era = year.rem_euclid(400);
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    year.div_euclid(400) * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn day_from_number(number: i64) -> Day {
    let number = number + 719_468;
    let of_era = number.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + number.div_euclid(146_097) * 400 + i64::from(month <= 2);
    (year, month as u32, day as u32)
}

/// The clock and the calendar of the user.
#[cfg(windows)]
mod clock {
    use super::{DAY_MS, Day, day_from_number, day_number};
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK};
    use windows::Win32::System::Time::{
        SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime,
    };
    use windows::core::PCWSTR;

    fn system_time(ms: i64) -> SYSTEMTIME {
        let (year, month, day) = day_from_number(ms.div_euclid(DAY_MS));
        let of_day = ms.rem_euclid(DAY_MS);
        SYSTEMTIME {
            wYear: year as u16,
            wMonth: month as u16,
            wDay: day as u16,
            wHour: (of_day / 3_600_000) as u16,
            wMinute: (of_day / 60_000 % 60) as u16,
            wSecond: (of_day / 1000 % 60) as u16,
            ..Default::default()
        }
    }

    pub fn day_of(ms: i64) -> Day {
        let utc = system_time(ms);
        let mut local = utc;
        // SAFETY: both structures live until the call returns.
        let _ = unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut local) };
        (
            i64::from(local.wYear),
            u32::from(local.wMonth),
            u32::from(local.wDay),
        )
    }

    pub fn start_of(day: Day) -> i64 {
        let local = system_time(day_number(day) * DAY_MS);
        let mut utc = local;
        // SAFETY: both structures live until the call returns.
        let _ = unsafe { TzSpecificLocalTimeToSystemTime(None, &local, &mut utc) };
        let days = day_number((
            i64::from(utc.wYear),
            u32::from(utc.wMonth),
            u32::from(utc.wDay),
        ));
        days * DAY_MS + i64::from(utc.wHour) * 3_600_000 + i64::from(utc.wMinute) * 60_000
    }

    pub fn first_weekday() -> u32 {
        let mut text = [0_u16; 4];
        // SAFETY: without a name this asks for the settings of the user; the buffer is as long
        // as its slice says.
        unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut text)) };
        char::from_u32(u32::from(text[0]))
            .and_then(|digit| digit.to_digit(7))
            .unwrap_or(0)
    }
}

/// Only for development: the clock of Greenwich, and weeks that begin on Monday.
#[cfg(not(windows))]
mod clock {
    use super::{DAY_MS, Day, day_from_number, day_number};

    pub fn day_of(ms: i64) -> Day {
        day_from_number(ms.div_euclid(DAY_MS))
    }

    pub fn start_of(day: Day) -> i64 {
        day_number(day) * DAY_MS
    }

    pub fn first_weekday() -> u32 {
        0
    }
}

const DAY_MS: i64 = 86_400_000;

/// First letters of names. Chinese characters have the one of their pinyin, as Windows sorts
/// them, so that groups and rows agree about characters with several readings.
#[derive(Default)]
struct Initials {
    known: HashMap<u16, char>,
    #[cfg(windows)]
    bounds: Option<bounds::Bounds>,
}

impl Initials {
    /// Upper case, `#` for names that begin with anything else.
    fn of(&mut self, name: &[u16]) -> char {
        let Some(&unit) = name.first() else {
            return '#';
        };
        if let Some(ascii) = u8::try_from(unit).ok().filter(u8::is_ascii) {
            let letter = char::from(ascii.to_ascii_uppercase());
            return if letter.is_ascii_uppercase() {
                letter
            } else {
                '#'
            };
        }
        if let Some(&letter) = self.known.get(&unit) {
            return letter;
        }
        let letter = self.look_up(unit).unwrap_or('#');
        self.known.insert(unit, letter);
        letter
    }

    #[cfg(windows)]
    fn look_up(&mut self, unit: u16) -> Option<char> {
        let bounds = self.bounds.get_or_insert_with(bounds::Bounds::new);
        bounds.letter(unit)
    }

    #[cfg(not(windows))]
    fn look_up(&mut self, _: u16) -> Option<char> {
        None
    }
}

#[cfg(windows)]
mod bounds {
    use crate::sort::KeyWriter;
    use gf_contracts::browse::ChineseCollation;

    /// For every letter, the first characters that Windows sorts under it, see the "Windows 10
    /// Sorting Weight Table" of Microsoft. The letter begins at the lowest one, so that it
    /// also begins there where Windows leaves some out. No pinyin begins with I, U or V.
    const CHINESE: [(char, &str); 23] = [
        ('A', "吖阿"),
        ('B', "八丷仈"),
        ('C', "攃擦嚓"),
        ('D', "咑耷哒"),
        ('E', "妸妿"),
        ('F', "发沷発"),
        ('G', "旮伽呷"),
        ('H', "哈铪鉿"),
        ('J', "丌讥击"),
        ('K', "咔喀"),
        ('L', "㕇垃拉"),
        ('M', "呒呣妈"),
        ('N', "拏拿"),
        ('O', "噢哦讴"),
        ('P', "帊妑趴"),
        ('Q', "七迉沏"),
        ('R', "冄呥肰"),
        ('S', "仨挲撒"),
        ('T', "他它她"),
        ('W', "屲穵劸"),
        ('X', "夕兮"),
        ('Y', "丫压押"),
        ('Z', "帀匝迊"),
    ];

    /// The last characters with a pinyin; the letter Z ends at the highest one. Windows sorts
    /// characters without a pinyin after them.
    const LAST: &str = "做蓙飵糳咗";

    /// Sort keys at which the letters begin.
    pub struct Bounds {
        latin: Vec<(char, Vec<u8>)>,
        chinese: Vec<(char, Vec<u8>)>,
        chinese_end: Vec<u8>,
    }

    fn key(character: char) -> Vec<u8> {
        let mut units = [0; 2];
        let mut key = vec![];
        let units = character.encode_utf16(&mut units);
        KeyWriter::new(ChineseCollation::Pinyin).write(units, &mut key);
        key
    }

    impl Bounds {
        pub fn new() -> Self {
            Self {
                latin: ('A'..='Z')
                    .map(|letter| (letter, key(letter.to_ascii_lowercase())))
                    .collect(),
                chinese: CHINESE
                    .into_iter()
                    .map(|(letter, first)| {
                        let first = first.chars().map(key).min();
                        (letter, first.unwrap_or_default())
                    })
                    .collect(),
                chinese_end: LAST.chars().map(key).max().unwrap_or_default(),
            }
        }

        pub fn letter(&self, unit: u16) -> Option<char> {
            let character = char::from_u32(u32::from(unit))?;
            let key = key(character);
            let bounds = match unit {
                0x3007 | 0x3400..0xA000 | 0xF900..0xFB00 if key <= self.chinese_end => {
                    &self.chinese
                }
                // Letters with accents, and the wide ones.
                0xC0..0x250 | 0x1E00..0x1F00 | 0xFF21..0xFF5B if character.is_alphabetic() => {
                    &self.latin
                }
                _ => return None,
            };
            let begun = bounds.iter().rfind(|(_, first)| *first <= key)?;
            Some(begun.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_through_leap_years() {
        for (day, number) in [
            ((1970, 1, 1), 0),
            ((1969, 12, 31), -1),
            ((2000, 2, 29), 11_016),
            ((2026, 12, 30), 20_817),
            ((2100, 3, 1), 47_541),
        ] {
            assert_eq!(day_number(day), number);
            assert_eq!(day_from_number(number), day);
        }
    }

    /// In a zone nine hours ahead of Greenwich.
    fn range(today: Day, first_weekday: u32, at: Day, hour: i64) -> DateRange {
        let start = |day: Day| day_number(day) * DAY_MS - 9 * 3_600_000;
        let dates = Dates::at(today, first_weekday, start);
        dates.range(Some(start(at) + hour * 3_600_000))
    }

    #[test]
    fn a_date_is_in_the_nearest_range_that_holds_it() {
        // A Wednesday.
        let today = (2026, 12, 30);
        for (at, hour, expected) in [
            ((2026, 12, 31), 0, DateRange::Future),
            ((2026, 12, 30), 23, DateRange::Today),
            ((2026, 12, 30), 0, DateRange::Today),
            ((2026, 12, 29), 23, DateRange::Yesterday),
            ((2026, 12, 28), 0, DateRange::ThisWeek),
            ((2026, 12, 27), 23, DateRange::LastWeek),
            ((2026, 12, 21), 0, DateRange::LastWeek),
            ((2026, 12, 1), 0, DateRange::ThisMonth),
            ((2026, 11, 1), 0, DateRange::LastMonth),
            ((2026, 1, 1), 0, DateRange::ThisYear),
            ((2025, 12, 31), 23, DateRange::Earlier),
        ] {
            assert_eq!(range(today, 0, at, hour), expected, "{at:?} {hour}");
        }
        // Weeks that begin on Sunday.
        assert_eq!(range(today, 6, (2026, 12, 27), 0), DateRange::ThisWeek);
        assert_eq!(range(today, 6, (2026, 12, 26), 0), DateRange::LastWeek);
        // A week reaches into the month and the year before.
        let today = (2027, 1, 2);
        assert_eq!(range(today, 0, (2026, 12, 28), 0), DateRange::ThisWeek);
        assert_eq!(range(today, 0, (2026, 12, 21), 0), DateRange::LastWeek);
        assert_eq!(range(today, 0, (2026, 12, 20), 0), DateRange::LastMonth);
        assert_eq!(range(today, 0, (2026, 11, 30), 0), DateRange::Earlier);
        // Yesterday on the first day of a week.
        assert_eq!(
            range((2026, 12, 28), 0, (2026, 12, 27), 5),
            DateRange::Yesterday
        );
        let dates = Dates::now();
        assert_eq!(dates.range(None), DateRange::Unknown);
        assert_eq!(dates.range(Some(i64::MAX)), DateRange::Future);
        assert_eq!(dates.range(Some(0)), DateRange::Earlier);
    }

    #[test]
    fn sizes_are_in_the_ranges_of_the_contract() {
        const MB: u64 = 1024 * 1024;
        for (size, expected) in [
            (0, SizeRange::Small),
            (MB - 1, SizeRange::Small),
            (MB, SizeRange::Medium),
            (100 * MB - 1, SizeRange::Medium),
            (100 * MB, SizeRange::Large),
            (1024 * MB - 1, SizeRange::Large),
            (1024 * MB, SizeRange::Huge),
            (u64::MAX, SizeRange::Huge),
        ] {
            assert_eq!(size_range(Some(size)), expected, "{size}");
        }
        assert_eq!(size_range(None), SizeRange::Unknown);
    }

    #[test]
    fn a_name_begins_with_a_letter_or_not() {
        let mut initials = Initials::default();
        for (name, letter) in [("readme", 'R'), ("Zebra", 'Z'), ("1a", '#'), ("_a", '#')] {
            let units: Vec<u16> = name.encode_utf16().collect();
            assert_eq!(initials.of(&units), letter, "{name}");
        }
        assert_eq!(initials.of(&[]), '#');
        assert_eq!(initials.of(&[0xD83D]), '#');
    }

    #[cfg(windows)]
    #[test]
    fn chinese_names_are_under_the_initial_of_their_pinyin() {
        let mut initials = Initials::default();
        let expected = [
            ('A', "吖阿安奥"),
            ('B', "八北笔"),
            ('C', "攃擦嚓重采长财错"),
            ('D', "大档电"),
            ('E', "鹅二恩"),
            ('F', "发封付"),
            ('G', "旮归工"),
            ('H', "哈画合"),
            ('J', "机计决"),
            ('K', "咔卡客库扩"),
            ('L', "㕇垃拉旅论掠"),
            ('M', "呒妈秒目穆"),
            ('N', "拿年女"),
            ('O', "噢哦欧沤"),
            ('P', "帊妑趴拍普曝"),
            ('Q', "七秋群裙"),
            ('R', "冄冉呥然日软弱"),
            ('S', "撒设素"),
            ('T', "他图推"),
            ('W', "挖文五"),
            ('X', "西项学"),
            ('Y', "压样印"),
            ('Z', "杂照作糳咗"),
            // Without a pinyin.
            ('#', "\u{FA10}\u{FA6B}"),
            ('E', "éÈＥ"),
        ];
        let mut wrong = vec![];
        for (letter, characters) in expected {
            for unit in characters.encode_utf16() {
                let found = initials.of(&[unit]);
                // The first reading of these is another one in some versions of Windows.
                let several = [0x91CD, 0x957F].contains(&unit);
                if found != letter && !several {
                    wrong.push((char::from_u32(u32::from(unit)), found));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Which characters have a pinyin depends on the version of Windows: 乤 and 囕 have none in
    /// the older ones. The groups follow the order of the version that sorts the rows.
    #[cfg(windows)]
    #[test]
    fn chinese_characters_are_in_the_same_order_as_their_groups() {
        use crate::sort::KeyWriter;
        use gf_contracts::browse::ChineseCollation;
        let mut writer = KeyWriter::new(ChineseCollation::Pinyin);
        let mut all: Vec<(Vec<u8>, u16)> = (0x3400..0xA000)
            .chain(0xF900..0xFB00)
            .filter(|&unit| char::from_u32(u32::from(unit)).is_some_and(char::is_alphabetic))
            .map(|unit| {
                let mut key = vec![];
                writer.write(&[unit], &mut key);
                (key, unit)
            })
            .collect();
        all.sort_unstable();
        let mut initials = Initials::default();
        let mut letters: Vec<char> = all.iter().map(|(_, unit)| initials.of(&[*unit])).collect();
        letters.dedup();
        // Characters that Windows does not know at all come before the others.
        let letters = String::from_iter(letters);
        let known = letters.trim_start_matches('#');
        assert_eq!(known, "ABCDEFGHJKLMNOPQRSTWXYZ#");
    }

    /// The clock of the user, compared with what Windows says itself.
    #[cfg(windows)]
    #[test]
    fn a_day_begins_at_midnight_of_the_user() {
        let now = 1_798_621_200_000;
        let today = clock::day_of(now);
        let start = clock::start_of(today);
        assert!((0..25 * 3_600_000).contains(&(now - start)), "{start}");
        assert_eq!(clock::day_of(start), today);
        assert_ne!(clock::day_of(start - 1000), today);
        assert!(clock::first_weekday() < 7);
    }
}
