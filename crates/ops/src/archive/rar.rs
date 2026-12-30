//! RAR 4 and 5, only for reading. The library contains no code of unRAR, whose licence forbids
//! some uses, and cannot decrypt.

use super::system::{self, Date};
use super::text::Names;
use super::{Entry, Kind, MEMORY, MOST_ENTRIES, Visit, damaged, safe};
use crate::control::Control;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use rar_reader::{Archive, EntryKind, Error, HostOs, Limits, NameEncoding};
use std::path::Path;
use std::time::{Duration, SystemTime};

pub fn read(archive: &Path, control: &Control, visit: &mut dyn Visit) -> Result<()> {
    let mut limits = Limits::default();
    limits.max_memory = MEMORY;
    limits.max_entries = u32::try_from(MOST_ENTRIES).unwrap_or(u32::MAX);
    // Counted where the data is written.
    limits.max_entry_size = u64::MAX;
    limits.max_total_size = u64::MAX;
    limits.max_ratio = u64::MAX;
    let mut archive = Archive::open_path(archive, limits).map_err(|e| failed(&e))?;

    let unnamed = |entry: &&rar_reader::Entry| entry.name_encoding == NameEncoding::CodePage;
    let raw = archive.entries().iter().filter(unnamed);
    let names = Names::guess(raw.map(|entry| entry.raw_name.as_slice()));
    let entries: Vec<Entry> = archive
        .entries()
        .iter()
        .map(|entry| {
            let decoded = unnamed(&entry).then(|| names.decode(&entry.raw_name));
            let windows = matches!(entry.host_os, HostOs::Windows | HostOs::MsDos);
            Entry {
                path: safe::plain(&decoded.flatten().unwrap_or_else(|| entry.name.clone())),
                kind: match entry.kind {
                    EntryKind::File => Kind::File,
                    EntryKind::Directory => Kind::Folder,
                    _ => Kind::Special,
                },
                size: Some(entry.size),
                modified: entry.modified.and_then(time),
                attributes: if windows {
                    entry.attributes & system::KEPT
                } else {
                    0
                },
                encrypted: entry.encrypted,
            }
        })
        .collect();
    for (index, entry) in entries.iter().enumerate() {
        control.check()?;
        visit.entry(entry, &mut |to| {
            let result = archive.extract(index, to);
            result.map(drop).map_err(|e| failed(&e))
        })?;
    }
    Ok(())
}

/// RAR 5 stores UTC, RAR 4 the local time.
fn time(date: rar_reader::DateTime) -> Option<SystemTime> {
    let fields = Date {
        year: u16::try_from(date.year).ok()?,
        month: date.month.into(),
        day: date.day.into(),
        hour: date.hour.into(),
        minute: date.minute.into(),
        second: date.second.into(),
    };
    let time = if date.utc {
        system::from_utc(fields)
    } else {
        system::from_local(fields)
    };
    time?.checked_add(Duration::from_nanos(date.nanosecond.into()))
}

fn failed(error: &Error) -> ErrorInfo {
    match error {
        Error::Io(e) | Error::Output(e) => damaged(e),
        Error::Unsupported(_) => ErrorCode::Unsupported.into(),
        Error::Limit(_) => ErrorCode::TooLarge.into(),
        // Another part of the archive is not next to this one.
        Error::MissingVolume(_) | Error::NotFirstVolume => ErrorCode::NotFound.into(),
        _ => ErrorCode::Corrupt.into(),
    }
}
