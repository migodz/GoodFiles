//! Values as models read them.

use gf_contracts::{ErrorCode, FileKind, TimestampMs};

pub fn reason(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::NotFound => "it does not exist any more",
        ErrorCode::AccessDenied => "Windows denies access to it",
        ErrorCode::AlreadyExists => "another item already has this name",
        ErrorCode::InUse => "another application has it open",
        ErrorCode::InvalidName => "Windows does not allow this name",
        ErrorCode::PathTooLong => "the path is too long",
        ErrorCode::DiskFull => "the disk is full",
        ErrorCode::ReadOnly => "it is read-only",
        ErrorCode::Offline => "its location cannot be reached now",
        ErrorCode::OnlyInCloud => "its contents are in the cloud only, and are not downloaded",
        ErrorCode::Corrupt => "it is damaged",
        ErrorCode::TooLarge => "it is too large",
        ErrorCode::PasswordRequired => "it is protected by a password",
        ErrorCode::Unsupported => "its format is not supported",
        ErrorCode::Changed => "it was changed in the meantime",
        ErrorCode::Cancelled => "the user stopped it",
        _ => "an unexpected error occurred",
    }
}

pub fn kind(kind: FileKind) -> String {
    format!("{kind:?}").to_lowercase()
}

/// `2026-12-30T17:51:06Z`
pub fn time(ms: TimestampMs) -> String {
    let seconds = ms.div_euclid(1_000);
    let (day, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Days are counted from 1 March of year 0, in periods of 400 years.
    let day = day + 719_468;
    let (period, day) = (day.div_euclid(146_097), day.rem_euclid(146_097));
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    let year = year + period * 400 + next;
    let (hour, minute, second) = (rest / 3_600, rest / 60 % 60, rest % 60);
    format!("{year:04}-{month:02}-{date:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_as_dates() {
        for (ms, expected) in [
            (0, "1970-01-01T00:00:00Z"),
            (-1, "1969-12-31T23:59:59Z"),
            (951_827_696_000, "2000-02-29T12:34:56Z"),
            (1_798_675_199_999, "2026-12-30T23:59:59Z"),
            (4_107_542_400_000, "2100-03-01T00:00:00Z"),
        ] {
            assert_eq!(time(ms), expected);
        }
    }
}
