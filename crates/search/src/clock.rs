//! Days in the time zone of the computer.

use gf_contracts::TimestampMs;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub year: i32,
    /// From 1.
    pub month: u32,
    pub day: u32,
}

impl Day {
    /// Nothing for days that do not exist.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        let date = Self { year, month, day };
        let real = (1601..=9999).contains(&year) && (1..=12).contains(&month);
        (real && (1..=31).contains(&day) && Self::from_number(date.number()) == date)
            .then_some(date)
    }

    /// Days since 1970-01-01.
    pub fn number(self) -> i64 {
        // The year begins in March here, so that the leap day is the last one.
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let month = (i64::from(self.month) + 9) % 12;
        let in_year = (153 * month + 2) / 5 + i64::from(self.day) - 1;
        let leap = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
        year * 365 + leap + in_year - 719_468
    }

    pub fn from_number(number: i64) -> Self {
        let days = number + 719_468;
        let era = days.div_euclid(146_097);
        let in_era = days.rem_euclid(146_097);
        let years = (in_era - in_era / 1460 + in_era / 36_524 - in_era / 146_096) / 365;
        let in_year = in_era - (365 * years + years / 4 - years / 100);
        let month = (5 * in_year + 2) / 153;
        let day = (in_year - (153 * month + 2) / 5 + 1) as u32;
        let month = if month < 10 { month + 3 } else { month - 9 } as u32;
        Self {
            year: (era * 400 + years + i64::from(month <= 2)) as i32,
            month,
            day,
        }
    }

    pub fn plus(self, days: i64) -> Self {
        Self::from_number(self.number() + days)
    }

    /// 0 for Monday.
    pub fn weekday(self) -> i64 {
        (self.number() + 3).rem_euclid(7)
    }
}

/// When a day begins here.
#[cfg(windows)]
pub fn start(day: Day) -> TimestampMs {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
    let local = SYSTEMTIME {
        wYear: day.year as u16,
        wMonth: day.month as u16,
        wDay: day.day as u16,
        ..Default::default()
    };
    let (mut utc, mut time) = (SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: the structures live until the calls return.
    let known = unsafe {
        TzSpecificLocalTimeToSystemTime(None, &local, &mut utc)
            .and_then(|()| SystemTimeToFileTime(&utc, &mut time))
    };
    if known.is_err() {
        return day.number() * 86_400_000;
    }
    let ticks = i64::from(time.dwHighDateTime) << 32 | i64::from(time.dwLowDateTime);
    // From 100 ns since 1601.
    ticks / 10_000 - 11_644_473_600_000
}

#[cfg(windows)]
pub fn today() -> Day {
    // SAFETY: takes nothing.
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    Day {
        year: i32::from(now.wYear),
        month: u32::from(now.wMonth),
        day: u32::from(now.wDay),
    }
}

/// Other systems are only used for development; UTC will do.
#[cfg(not(windows))]
pub fn start(day: Day) -> TimestampMs {
    day.number() * 86_400_000
}

#[cfg(not(windows))]
pub fn today() -> Day {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    Day::from_number(now.map_or(0, |now| now.as_secs() / 86_400) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_numbers_agree() {
        let day = |year, month, day| Day { year, month, day };
        for (date, number, weekday) in [
            (day(1970, 1, 1), 0, 3),
            (day(2000, 2, 29), 11_016, 1),
            (day(2026, 12, 30), 20_817, 2),
        ] {
            assert_eq!((date.number(), date.weekday()), (number, weekday));
        }
        let mut before = day(1899, 12, 31);
        for number in before.number() + 1..day(2101, 1, 1).number() {
            let date = Day::from_number(number);
            assert_eq!(date.number(), number);
            assert!(date > before && Day::new(date.year, date.month, date.day).is_some());
            before = date;
        }
        for (year, month, day) in [(2026, 2, 29), (2026, 13, 1), (2026, 4, 31), (2026, 1, 0)] {
            assert_eq!(Day::new(year, month, day), None);
        }
    }

    #[test]
    fn a_day_begins_within_a_day_of_utc() {
        let day = today();
        let apart = start(day) - day.number() * 86_400_000;
        assert!(apart.abs() <= 14 * 3_600_000, "{apart}");
        let length = start(day.plus(1)) - start(day);
        // Not where daylight saving time begins or ends today.
        assert!((23..=25).contains(&(length / 3_600_000)), "{length}");
    }
}
