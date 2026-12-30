//! Days in the time zone of the user.

use gf_contracts::TimestampMs;
use std::time::{SystemTime, UNIX_EPOCH};

const DAY: i64 = 86_400_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    pub fn today() -> Self {
        Self::on(now())
    }

    /// `None` for a time that no file can have.
    pub fn of(time: TimestampMs) -> Option<Self> {
        // From 1601 to 9999, with a day at both ends for the time zone.
        let valid = (-11_644_387_200_000..253_402_214_400_000).contains(&time);
        valid.then(|| Self::on(time))
    }

    fn on(time: TimestampMs) -> Self {
        Self::from_days((time + system::offset(time)).div_euclid(DAY))
    }

    /// Written as 2026-10-18. `None` for a day that does not exist.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.trim().splitn(3, '-');
        let date = Self {
            year: parts.next()?.parse().ok()?,
            month: parts.next()?.parse().ok()?,
            day: parts.next()?.parse().ok()?,
        };
        let exists = (1601..=9999).contains(&date.year)
            && (1..=12).contains(&date.month)
            && Self::from_days(date.days()) == date;
        exists.then_some(date)
    }

    /// Midnight at its beginning.
    pub fn start(self) -> TimestampMs {
        let local = self.days() * DAY;
        // The offset of the wrong side of a change of the clocks is off by an hour; the second
        // step corrects it.
        let near = local - system::offset(local);
        local - system::offset(near)
    }

    pub fn next(self) -> Self {
        Self::from_days(self.days() + 1)
    }

    pub fn weekday(self) -> &'static str {
        const NAMES: [&str; 7] = [
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
        ];
        NAMES[self.days().rem_euclid(7) as usize]
    }

    /// Since 1970. The year begins in March here, so that the leap day is its last.
    fn days(self) -> i64 {
        let (month, day) = (i64::from(self.month), i64::from(self.day));
        let year = i64::from(self.year) - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let of_era = year.rem_euclid(400);
        let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
    }

    fn from_days(days: i64) -> Self {
        let days = days + 719_468;
        let era = days.div_euclid(146_097);
        let of_era = days.rem_euclid(146_097);
        let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let month = (5 * of_year + 2) / 153;
        let day = of_year - (153 * month + 2) / 5 + 1;
        let month = if month < 10 { month + 3 } else { month - 9 };
        Self {
            year: (year + era * 400 + i64::from(month <= 2)) as i32,
            month: month as u32,
            day: day as u32,
        }
    }
}

impl std::fmt::Display for Date {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

fn now() -> TimestampMs {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |time| time.as_millis() as i64)
}

#[cfg(windows)]
mod system {
    use gf_contracts::TimestampMs;
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    };

    /// From 1601 to 1970, in milliseconds.
    const EPOCH: i64 = 11_644_473_600_000;

    /// What the clock of the user is ahead of UTC at this time, in milliseconds.
    pub fn offset(time: TimestampMs) -> i64 {
        local(time).map_or(0, |local| local - time)
    }

    fn local(time: TimestampMs) -> Option<TimestampMs> {
        let ticks = u64::try_from(time.checked_add(EPOCH)?)
            .ok()?
            .checked_mul(10_000)?;
        let from = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let (mut utc, mut there) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        let mut to = FILETIME::default();
        // SAFETY: All pointers are to values that live during the calls.
        unsafe {
            FileTimeToSystemTime(&from, &mut utc).ok()?;
            SystemTimeToTzSpecificLocalTime(None, &utc, &mut there).ok()?;
            SystemTimeToFileTime(&there, &mut to).ok()?;
        }
        let ticks = u64::from(to.dwHighDateTime) << 32 | u64::from(to.dwLowDateTime);
        Some(i64::try_from(ticks / 10_000).ok()? - EPOCH)
    }
}

#[cfg(not(windows))]
mod system {
    pub fn offset(_: gf_contracts::TimestampMs) -> i64 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_and_written() {
        for (text, days, weekday) in [
            ("1970-01-01", 0, "Thursday"),
            ("2000-02-29", 11_016, "Tuesday"),
            ("2026-12-30", 20_817, "Wednesday"),
            ("1969-12-31", -1, "Wednesday"),
        ] {
            let date = Date::parse(text).unwrap();
            assert_eq!(date.days(), days);
            assert_eq!(Date::from_days(days), date);
            assert_eq!(date.weekday(), weekday);
            assert_eq!(date.to_string(), text);
        }
        let last = Date::parse("2026-12-31").unwrap();
        assert_eq!(last.next().to_string(), "2027-01-01");
    }

    #[test]
    fn days_that_do_not_exist_are_refused() {
        for text in ["2026-02-29", "2026-13-01", "2026-04-31", "0-1-1", "x", ""] {
            assert_eq!(Date::parse(text), None, "{text}");
        }
        for time in [i64::MIN, -11_644_473_600_000, 253_402_300_800_000, i64::MAX] {
            assert_eq!(Date::of(time), None, "{time}");
        }
    }

    #[test]
    fn a_day_begins_at_midnight_of_the_user() {
        for text in ["2026-01-15", "2026-07-15"] {
            let date = Date::parse(text).unwrap();
            assert_eq!(Date::of(date.start()), Some(date));
            assert_eq!(Date::of(date.start() - 1).unwrap().next(), date);
        }
    }
}
