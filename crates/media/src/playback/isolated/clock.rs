//! Times without a time zone, as cameras write them.

/// A time on a clock on the wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millisecond: u16,
}

impl Local {
    /// `2024:07:01 18:30:15`; some programs write other separators.
    pub fn read(text: &str) -> Option<Self> {
        let mut parts = text
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse::<u16>().ok());
        let mut next = || parts.next().flatten();
        let year = next()?;
        let small = |number: Option<u16>| number.and_then(|number| u8::try_from(number).ok());
        let time = Self {
            year,
            month: small(next())?,
            day: small(next())?,
            hour: small(next())?,
            minute: small(next())?,
            second: small(next()).unwrap_or(0),
            millisecond: 0,
        };
        time.is_valid().then_some(time)
    }

    /// A camera whose clock was never set writes zeros.
    fn is_valid(self) -> bool {
        let leap = self.year.is_multiple_of(4)
            && (!self.year.is_multiple_of(100) || self.year.is_multiple_of(400));
        let days = match self.month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return false,
        };
        (1800..=9999).contains(&self.year)
            && (1..=days).contains(&self.day)
            && self.hour < 24
            && self.minute < 60
            && self.second < 60
    }

    /// Milliseconds since 1970, as if the clock showed UTC.
    pub fn as_utc(self) -> f64 {
        // Years begin in March here, so that the day that is sometimes missing is the last.
        let month = i64::from(self.month);
        let year = i64::from(self.year) - i64::from(month < 3);
        let days_before_month = (153 * ((month + 9) % 12) + 2) / 5;
        let days = 365 * year + year / 4 - year / 100 + year / 400 + days_before_month;
        let days = days + i64::from(self.day) - 1 - 719_468;
        let seconds = (days * 24 + i64::from(self.hour)) * 60 + i64::from(self.minute);
        let seconds = seconds * 60 + i64::from(self.second);
        (seconds * 1000 + i64::from(self.millisecond)) as f64
    }
}

/// Minutes east of Greenwich, from text such as `+08:00`.
pub fn zone(text: &str) -> Option<f64> {
    let text = text.trim();
    if text == "Z" {
        return Some(0.0);
    }
    let (sign, rest) = match text.as_bytes().first()? {
        b'+' => (1.0, &text[1..]),
        b'-' => (-1.0, &text[1..]),
        _ => return None,
    };
    let (hours, minutes) = rest.split_once(':')?;
    let (hours, minutes): (u8, u8) = (hours.parse().ok()?, minutes.parse().ok()?);
    (hours < 15 && minutes < 60).then(|| sign * (f64::from(hours) * 60.0 + f64::from(minutes)))
}

/// Takes the clock for one of this computer, with the rules that held on that day.
#[cfg(windows)]
pub fn to_utc(local: Local) -> Option<f64> {
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::System::Time::TzSpecificLocalTimeToSystemTimeEx;
    let clock = SYSTEMTIME {
        wYear: local.year,
        wMonth: local.month.into(),
        wDayOfWeek: 0,
        wDay: local.day.into(),
        wHour: local.hour.into(),
        wMinute: local.minute.into(),
        wSecond: local.second.into(),
        wMilliseconds: local.millisecond,
    };
    let mut utc = SYSTEMTIME::default();
    // SAFETY: Both structures live through the call; without a time zone the current one is
    // used.
    unsafe { TzSpecificLocalTimeToSystemTimeEx(None, &clock, &mut utc) }.ok()?;
    let small = |number: u16| u8::try_from(number).ok();
    let utc = Local {
        year: utc.wYear,
        month: small(utc.wMonth)?,
        day: small(utc.wDay)?,
        hour: small(utc.wHour)?,
        minute: small(utc.wMinute)?,
        second: small(utc.wSecond)?,
        millisecond: utc.wMilliseconds,
    };
    Some(utc.as_utc())
}

/// Other systems only run the tests, for which the clock shows UTC.
#[cfg(not(windows))]
pub fn to_utc(local: Local) -> Option<f64> {
    Some(local.as_utc())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_counted_from_1970() {
        for (text, expected) in [
            ("1970:01:01 00:00:00", Some(0.0)),
            ("2000:02:29 12:00:00", Some(951_825_600_000.0)),
            ("2024-07-01T18:30:15", Some(1_719_858_615_000.0)),
            ("1969:12:31 23:59:59", Some(-1000.0)),
            ("2100:03:01 00:00:00", Some(4_107_542_400_000.0)),
            ("0000:00:00 00:00:00", None),
            ("2023:02:29 12:00:00", None),
            ("2024:13:01 12:00:00", None),
            ("    :  :     :  :  ", None),
            ("2024:07:01", None),
        ] {
            assert_eq!(Local::read(text).map(Local::as_utc), expected, "{text}");
        }
    }

    #[test]
    fn zones_are_minutes() {
        for (text, expected) in [
            ("+08:00", Some(480.0)),
            ("-03:30", Some(-210.0)),
            ("Z", Some(0.0)),
            ("   :  ", None),
            ("", None),
            ("+99:00", None),
        ] {
            assert_eq!(zone(text), expected, "{text}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_time_zone_of_this_computer_is_used() {
        let local = Local::read("2024:07:01 18:30:15").unwrap();
        let hours = (local.as_utc() - to_utc(local).unwrap()) / 3_600_000.0;
        assert!((-12.0..=14.0).contains(&hours), "{hours}");
    }
}
