//! RAR 4 and 5, only for reading. The library contains no code of unRAR, whose licence forbids
//! some uses, and cannot decrypt.

use super::steady::Steady;
use super::system::{self, Date};
use super::text::Names;
use super::{BUFFER, Entry, Kind, MEMORY, MOST_ENTRIES, Visit, damaged, discard, safe};
use crate::control::Control;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use rar_reader::{Archive, EntryKind, Error, HostOs, Limits, Method, NameEncoding, volume_path};
use std::io::{self, BufReader, ErrorKind};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// How much may be decoded again in one archive after files with a wrong checksum. The library
/// does this without asking whether the operation was cancelled.
const REPEAT: u64 = 1 << 30;

pub fn read(
    archive: &Path,
    (control, patient): (&Control, bool),
    visit: &mut dyn Visit,
) -> Result<()> {
    let mut limits = Limits::default();
    limits.max_memory = MEMORY;
    limits.max_entries = u32::try_from(MOST_ENTRIES).unwrap_or(u32::MAX);
    // Counted where the data is written.
    limits.max_entry_size = u64::MAX;
    limits.max_total_size = u64::MAX;
    limits.max_ratio = u64::MAX;
    let open = |path: &Path| {
        let file = Steady::open(path, control, patient)?;
        Ok(BufReader::with_capacity(BUFFER, file))
    };
    let first = open(archive).map_err(|e: io::Error| damaged(&e))?;
    let next = |number| {
        let Some(path) = volume_path(archive, number) else {
            return Ok(None);
        };
        match open(&path) {
            Ok(file) => Ok(Some(file)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    };
    let mut archive = Archive::with_volumes(first, next, limits).map_err(|e| failed(&e))?;

    let entries = entries(archive.entries());
    let chains = chains(&archive, &entries, visit);
    let mut again = REPEAT;
    // Why the entries that continue this one cannot be decoded.
    let mut lost: Option<Lost> = None;
    for (index, (entry, chain)) in entries.iter().zip(chains).enumerate() {
        control.check()?;
        if chain.starts {
            lost = None;
        }
        let mut unread = true;
        visit.entry(entry, &mut |to| {
            unread = false;
            match &lost {
                _ if !chain.part => {}
                Some(Lost::Damaged(error)) => return Err(error.clone()),
                Some(Lost::Checksum) if chain.before > again => {
                    return Err(ErrorCode::Corrupt.into());
                }
                // Starts at the beginning of the chain.
                Some(Lost::Checksum) => again -= chain.before,
                None => {}
            }
            let result = archive.extract(index, to);
            if chain.part {
                lost = result.as_ref().err().map(Lost::after);
            } else if result.is_err() && lost.is_none() {
                // The library forgets the chain too.
                lost = Some(Lost::Checksum);
            }
            result.map(drop).map_err(|e| failed(&e))
        })?;
        // The library would do this on its own, but neither stop nor wait.
        if unread && chain.needed && lost.is_none() {
            let result = discard(control, visit, |nowhere| archive.extract(index, nowhere))?;
            lost = result.as_ref().err().map(Lost::after);
        }
    }
    Ok(())
}

enum Lost {
    /// Only the content of one entry is wrong; what follows may be fine.
    Checksum,
    Damaged(ErrorInfo),
}

impl Lost {
    fn after(error: &Error) -> Self {
        match error {
            Error::ChecksumMismatch => Self::Checksum,
            error => Self::Damaged(failed(error)),
        }
    }
}

/// Place of an entry among those that can only be decoded one after the other.
#[derive(Clone, Copy, Default)]
struct Chain {
    /// The entry belongs to a chain. Only compressed files of a solid archive do.
    part: bool,
    /// It is the first one.
    starts: bool,
    /// A later entry that is wanted needs this one.
    needed: bool,
    /// Size of the entries before this one.
    before: u64,
}

fn chains<R>(archive: &Archive<R>, entries: &[Entry], visit: &dyn Visit) -> Vec<Chain> {
    let mut chains = vec![Chain::default(); entries.len()];
    if !archive.is_solid() {
        return chains;
    }
    let takes_part = |entry: &rar_reader::Entry| {
        entry.is_file() && entry.method != Method::Store && entry.packed_size > 0
    };
    let mut before = 0_u64;
    for (chain, entry) in chains.iter_mut().zip(archive.entries()) {
        if !takes_part(entry) {
            continue;
        }
        chain.part = true;
        chain.starts = !entry.solid;
        if chain.starts {
            before = 0;
        }
        chain.before = before;
        before = before.saturating_add(entry.size);
    }
    let mut wanted = false;
    for (index, entry) in archive.entries().iter().enumerate().rev() {
        if takes_part(entry) {
            chains[index].needed = wanted;
            wanted = entry.solid && (wanted || visit.wants(&entries[index].path));
        }
    }
    chains
}

fn entries(found: &[rar_reader::Entry]) -> Vec<Entry> {
    let unnamed = |entry: &&rar_reader::Entry| entry.name_encoding == NameEncoding::CodePage;
    let raw = found.iter().filter(unnamed);
    let names = Names::guess(raw.map(|entry| entry.raw_name.as_slice()));
    let entry = |entry: &rar_reader::Entry| {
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
    };
    found.iter().map(entry).collect()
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
