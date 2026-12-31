//! What archives need from Windows: local time, free space, attributes, and the mark of files
//! from the internet. Elsewhere there are stand-ins for development and tests.

use std::path::Path;
use std::time::{Duration, SystemTime};

pub const FOLDER: u32 = 0x10;
/// Read-only, hidden, system and archive. The others describe how a file is stored.
pub const KEPT: u32 = 0x27;
/// Hidden files in an archive would arrive without anyone noticing.
pub const HIDDEN: u32 = 0x6;

/// Windows counts 100 ns from 1601.
const TICKS: u64 = 10_000_000;
const TO_UNIX: u64 = 11_644_473_600;

pub fn from_ticks(ticks: u64) -> Option<SystemTime> {
    let since = Duration::from_secs(ticks / TICKS)
        + Duration::from_nanos(ticks % TICKS * (1_000_000_000 / TICKS));
    let unix = Duration::from_secs(TO_UNIX);
    if since >= unix {
        SystemTime::UNIX_EPOCH.checked_add(since - unix)
    } else {
        SystemTime::UNIX_EPOCH.checked_sub(unix - since)
    }
}

pub fn to_ticks(time: SystemTime) -> Option<u64> {
    let unix = Duration::from_secs(TO_UNIX);
    let since = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => unix.checked_add(after)?,
        Err(before) => unix.checked_sub(before.duration())?,
    };
    u64::try_from(since.as_nanos() / 100).ok()
}

pub fn from_unix(seconds: i64) -> Option<SystemTime> {
    let distance = Duration::from_secs(seconds.unsigned_abs());
    if seconds < 0 {
        SystemTime::UNIX_EPOCH.checked_sub(distance)
    } else {
        SystemTime::UNIX_EPOCH.checked_add(distance)
    }
}

/// A date without a time zone, as old formats store it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Date {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

#[cfg(windows)]
mod imp {
    use super::{Date, from_ticks, to_ticks};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::time::SystemTime;
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::Globalization::{GetACP, GetUserDefaultLCID, GetUserDefaultUILanguage};
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAGS_AND_ATTRIBUTES, GetDiskFreeSpaceExW, SetFileAttributesW,
    };
    use windows::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
        TzSpecificLocalTimeToSystemTime,
    };
    use windows::core::PCWSTR;

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    fn system_time(date: Date) -> SYSTEMTIME {
        SYSTEMTIME {
            wYear: date.year,
            wMonth: date.month,
            wDay: date.day,
            wHour: date.hour,
            wMinute: date.minute,
            wSecond: date.second,
            ..SYSTEMTIME::default()
        }
    }

    /// In the time zone of this computer, with the daylight saving time of that date.
    pub fn from_local(date: Date) -> Option<SystemTime> {
        let local = system_time(date);
        let mut utc = SYSTEMTIME::default();
        // SAFETY: All pointers are to live values of the right type; `None` is the current zone.
        unsafe { TzSpecificLocalTimeToSystemTime(None, &raw const local, &raw mut utc) }.ok()?;
        exact(utc)
    }

    pub fn from_utc(date: Date) -> Option<SystemTime> {
        exact(system_time(date))
    }

    fn exact(utc: SYSTEMTIME) -> Option<SystemTime> {
        let mut time = FILETIME::default();
        // SAFETY: As in `from_local`.
        unsafe { SystemTimeToFileTime(&raw const utc, &raw mut time) }.ok()?;
        from_ticks(u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime))
    }

    pub fn to_local(time: SystemTime) -> Option<Date> {
        let ticks = to_ticks(time)?;
        let time = FILETIME {
            dwHighDateTime: u32::try_from(ticks >> 32).ok()?,
            dwLowDateTime: u32::try_from(ticks & 0xFFFF_FFFF).ok()?,
        };
        let mut utc = SYSTEMTIME::default();
        let mut local = SYSTEMTIME::default();
        // SAFETY: As in `from_local`.
        unsafe {
            FileTimeToSystemTime(&raw const time, &raw mut utc).ok()?;
            SystemTimeToTzSpecificLocalTime(None, &raw const utc, &raw mut local).ok()?;
        }
        Some(Date {
            year: local.wYear,
            month: local.wMonth,
            day: local.wDay,
            hour: local.wHour,
            minute: local.wMinute,
            second: local.wSecond,
        })
    }

    pub fn space(folder: &Path) -> Option<super::Space> {
        let folder = wide(folder);
        let (mut free, mut total) = (0, 0);
        // SAFETY: The path ends with a zero, and the pointers are to live numbers.
        unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(folder.as_ptr()),
                Some(&raw mut free),
                Some(&raw mut total),
                None,
            )
        }
        .ok()?;
        Some(super::Space { free, total })
    }

    pub fn memory() -> Option<u64> {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).ok()?,
            ..Default::default()
        };
        // SAFETY: The structure is live and knows its size.
        unsafe { GlobalMemoryStatusEx(&raw mut status) }.ok()?;
        // The second one includes the page file, and is less when others have reserved memory.
        Some(status.ullAvailPhys.min(status.ullAvailPageFile))
    }

    pub fn set_attributes(path: &Path, attributes: u32) {
        let path = wide(path);
        // SAFETY: The path ends with a zero. A failure leaves the usual attributes.
        let _ = unsafe {
            SetFileAttributesW(PCWSTR(path.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(attributes))
        };
    }

    pub fn attributes(data: &std::fs::Metadata) -> u32 {
        std::os::windows::fs::MetadataExt::file_attributes(data) & super::KEPT
    }

    /// The language that names without a stated encoding are most likely in, as a domain.
    pub fn language() -> Option<&'static [u8]> {
        // SAFETY: These functions take no arguments.
        let (page, display, region) = unsafe {
            (
                GetACP(),
                GetUserDefaultUILanguage(),
                GetUserDefaultLCID() as u16,
            )
        };
        // The code page is that of the computer, and says nothing when it is UTF-8 or Western.
        super::of_code_page(page)
            .or_else(|| super::of_language(display))
            .or_else(|| super::of_language(region))
    }

    fn mark_of(path: &Path) -> std::path::PathBuf {
        let mut path = path.as_os_str().to_owned();
        path.push(":Zone.Identifier");
        path.into()
    }

    /// Browsers mark downloads, and Windows warns before it opens them.
    pub fn mark(archive: &Path) -> Option<Vec<u8>> {
        use std::io::Read;
        let mut mark = Vec::new();
        let stream = std::fs::File::open(mark_of(archive)).ok()?;
        stream.take(64 << 10).read_to_end(&mut mark).ok()?;
        Some(mark)
    }

    pub fn set_mark(file: &Path, mark: &[u8]) {
        // Only NTFS and ReFS can store it.
        let _ = std::fs::write(mark_of(file), mark);
    }

    /// Opens a folder in a way that allows changing its dates.
    pub fn open_folder(path: &Path) -> std::io::Result<std::fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES,
        };
        std::fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(path)
    }

    /// Opens a file for packing. Others cannot change it in the meantime, unless one of them has
    /// it open already.
    pub fn open_source(path: &Path) -> std::io::Result<std::fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::{FILE_FLAG_SEQUENTIAL_SCAN, FILE_SHARE_READ};
        const SHARING_VIOLATION: i32 = 32;
        let mut options = std::fs::OpenOptions::new();
        options.read(true).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN.0);
        match options.clone().share_mode(FILE_SHARE_READ.0).open(path) {
            Err(e) if e.raw_os_error() == Some(SHARING_VIOLATION) => options.open(path),
            result => result,
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{Date, from_unix};
    use std::fs::{File, Metadata};
    use std::path::Path;
    use std::time::SystemTime;

    const DAY: i64 = 86_400;

    /// Local time is UTC here.
    pub use from_utc as from_local;

    pub fn from_utc(date: Date) -> Option<SystemTime> {
        let (month, day) = (i64::from(date.month), i64::from(date.day));
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        // Counts from March, so that the leap day comes last.
        let year = i64::from(date.year) - i64::from(month <= 2);
        let days = 365 * year + year / 4 - year / 100
            + year / 400
            + (153 * ((month + 9) % 12) + 2) / 5
            + day
            - 719_469;
        let hours = i64::from(date.hour) * 60 + i64::from(date.minute);
        from_unix(days * DAY + hours * 60 + i64::from(date.second))
    }

    pub fn to_local(time: SystemTime) -> Option<Date> {
        let seconds = time.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
        let day = SystemTime::UNIX_EPOCH;
        let clock = u16::try_from(seconds % 86_400 / 2).ok()?;
        // The stand-in searches; nothing depends on its speed.
        let start = day + std::time::Duration::from_secs(seconds - seconds % 86_400);
        (1970..2108)
            .flat_map(|year| (1..=12).map(move |month| (year, month)))
            .rev()
            .find_map(|(year, month)| {
                let mut date = Date {
                    year,
                    month,
                    day: 1,
                    ..Date::default()
                };
                let since = start.duration_since(from_local(date)?).ok()?;
                date.day = 1 + u16::try_from(since.as_secs() / 86_400).ok()?;
                date.hour = clock / 1800;
                date.minute = clock / 30 % 60;
                date.second = clock % 30 * 2;
                Some(date)
            })
    }

    pub fn space(_folder: &Path) -> Option<super::Space> {
        None
    }

    pub fn memory() -> Option<u64> {
        let info = std::fs::read_to_string("/proc/meminfo").ok()?;
        let line = info.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?;
        let number = line.trim().strip_suffix(" kB")?;
        Some(number.parse::<u64>().ok()? << 10)
    }

    pub fn set_attributes(_path: &Path, _attributes: u32) {}

    pub fn attributes(_data: &Metadata) -> u32 {
        0
    }

    pub fn language() -> Option<&'static [u8]> {
        None
    }

    pub fn mark(_archive: &Path) -> Option<Vec<u8>> {
        None
    }

    pub fn set_mark(_file: &Path, _mark: &[u8]) {}

    pub fn open_folder(path: &Path) -> std::io::Result<File> {
        File::open(path)
    }

    pub fn open_source(path: &Path) -> std::io::Result<File> {
        File::open(path)
    }
}

pub use imp::*;

#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "only used on Windows and in tests")
)]
pub fn of_code_page(page: u32) -> Option<&'static [u8]> {
    match page {
        932 => Some(b"jp"),
        936 => Some(b"cn"),
        949 => Some(b"kr"),
        950 => Some(b"tw"),
        _ => None,
    }
}

/// From the number of a language of Windows: ten bits for the language, six for the variant.
#[cfg_attr(
    not(windows),
    allow(dead_code, reason = "only used on Windows and in tests")
)]
pub fn of_language(language: u16) -> Option<&'static [u8]> {
    match (language & 0x3FF, language >> 10) {
        // Taiwan, Hong Kong, Macau, and traditional Chinese in general.
        (0x04, 1 | 3 | 5 | 31) => Some(b"tw"),
        (0x04, _) => Some(b"cn"),
        (0x11, _) => Some(b"jp"),
        (0x12, _) => Some(b"kr"),
        _ => None,
    }
}

/// Bytes on a drive.
#[derive(Debug, Clone, Copy)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

/// Sets the date of a finished folder. A failure leaves today's date.
pub fn set_modified(folder: &Path, modified: SystemTime) {
    if let Ok(folder) = open_folder(folder) {
        let _ = folder.set_modified(modified);
    }
}
