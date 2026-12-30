//! Contents of archives.
//!
//! 7z, RAR and TAR are read by another module. It gives its entries to [`Listing`], and
//! [`super::Format`] says which files are meant.

use crate::text::Stop;
use crate::text::zipped::Archive;
use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8};
use gf_contracts::TimestampMs;
use gf_contracts::media::{ArchiveEntry, Preview};
use zip::read::ZipFileEntry;

const MOST_ENTRIES: usize = 10_000;
/// Of the JSON text, roughly; paths may have up to 64 KB.
const MOST_BYTES: usize = 8 << 20;

/// Collects the entries of an archive, of whatever format.
#[derive(Default)]
pub struct Listing {
    entries: Vec<ArchiveEntry>,
    truncated: bool,
    items: u32,
    bytes: f64,
    path_bytes: usize,
    /// Extracting needs a password.
    pub encrypted: bool,
}

impl Listing {
    /// Adds an entry in the order of the archive. Only the first ones are kept, all are counted.
    pub fn add(&mut self, path: &str, folder: bool, size: u64, modified_ms: Option<TimestampMs>) {
        self.items = self.items.saturating_add(1);
        self.bytes += size as f64;
        self.path_bytes = self.path_bytes.saturating_add(100 + path.len());
        if self.entries.len() >= MOST_ENTRIES || self.path_bytes > MOST_BYTES {
            self.truncated = true;
            return;
        }
        self.entries.push(ArchiveEntry {
            path: path.replace('\\', "/").trim_end_matches('/').to_owned(),
            folder,
            size: size as f64,
            modified_ms,
        });
    }

    pub fn finish(self) -> Preview {
        Preview::Archive {
            entries: self.entries,
            truncated: self.truncated,
            total_items: self.items,
            total_bytes: self.bytes,
            encrypted: self.encrypted,
        }
    }
}

pub fn read_zip(archive: &Archive, alive: &dyn Fn()) -> Result<Preview, Stop> {
    let encoding = encoding_of_names(archive);
    let mut listing = Listing::default();
    for index in 0..archive.len() {
        if index.is_multiple_of(1024) {
            alive();
        }
        let entry = archive.by_index_data(index)?;
        let raw = entry.name_raw();
        let name = match is_utf8(&entry) || raw.is_ascii() {
            true => String::from_utf8_lossy(raw),
            false => encoding.decode_without_bom_handling(raw).0,
        };
        let folder = name.ends_with(['/', '\\']);
        listing.encrypted |= entry.encrypted();
        listing.add(&name, folder, entry.size(), modified(&entry));
    }
    Ok(listing.finish())
}

/// Most programs for Windows store names in the encoding of the system without saying which.
/// All names together tell more than each of them.
fn encoding_of_names(archive: &Archive) -> &'static Encoding {
    const SAMPLE: usize = 256 << 10;
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let Ok(entry) = archive.by_index_data(index) else {
            continue;
        };
        if !is_utf8(&entry) && !entry.name_raw().is_ascii() {
            names.extend(entry.name_raw());
            names.push(b'\n');
        }
        if names.len() > SAMPLE {
            break;
        }
    }
    if std::str::from_utf8(&names).is_ok() {
        return UTF_8;
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(&names, true);
    detector.guess(None, Utf8Detection::Deny)
}

fn is_utf8(entry: &ZipFileEntry) -> bool {
    const UTF_8_NAMES: u16 = 1 << 11;
    entry.flags().as_u16() & UTF_8_NAMES != 0
}

/// An archive holds the time as the clock of whoever packed the file showed it. It is taken for
/// the clock of this computer, as Windows does.
fn modified(entry: &ZipFileEntry) -> Option<TimestampMs> {
    let time = entry.last_modified()?;
    let days = super::days_from_civil(time.year().into(), time.month(), time.day())?;
    let clock = [time.hour(), time.minute(), time.second()];
    let [hours, minutes, seconds] = clock.map(i64::from);
    let ms = (((days * 24 + hours) * 60 + minutes) * 60 + seconds) * 1000;
    Some(from_local(ms))
}

/// A time of the clock on the wall, given as if it were UTC.
#[cfg(windows)]
fn from_local(ms: TimestampMs) -> TimestampMs {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime,
    };
    // Windows counts in units of 100 ns from the year 1601.
    const EPOCH_MS: i64 = 11_644_473_600_000;
    let ticks = (ms + EPOCH_MS).unsigned_abs() * 10_000;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut local, mut utc) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let mut result = FILETIME::default();
    // SAFETY: All pointers are to values that live until the calls have returned.
    let converted = unsafe {
        FileTimeToSystemTime(&file, &mut local)
            .and_then(|()| TzSpecificLocalTimeToSystemTime(None, &local, &mut utc))
            .and_then(|()| SystemTimeToFileTime(&utc, &mut result))
    };
    let ticks = u64::from(result.dwHighDateTime) << 32 | u64::from(result.dwLowDateTime);
    converted.map_or(ms, |()| (ticks / 10_000).cast_signed() - EPOCH_MS)
}

/// Other systems only run the tests.
#[cfg(not(windows))]
fn from_local(ms: TimestampMs) -> TimestampMs {
    ms
}
