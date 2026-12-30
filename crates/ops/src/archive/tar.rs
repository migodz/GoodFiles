//! TAR, plain and compressed, and single compressed files.

use super::pack::{Job, Output, rewind};
use super::text::Names;
use super::{Entry, Filter, Input, Kind, MEMORY, Side, Sink, Visit, copy, damaged, safe, system};
use crate::control::Control;
use ::tar::{Archive, Builder, EntryType, Header};
use bzip2::read::MultiBzDecoder;
use bzip2::write::BzEncoder;
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;
use gf_contracts::ops::CompressionLevel;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use lzma_rust2::{XzOptions, XzReader, XzWriterMt};
use std::io::{self, Read, Write};
use std::num::NonZeroU64;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// How much data after the end of the entries is read to check the checksum at the very end.
const PADDING: u64 = 64 << 20;

pub fn decoder<'a>(filter: Filter, file: impl Read + 'a) -> io::Result<Box<dyn Read + 'a>> {
    // Several compressed parts after each other are one file, as with the original tools.
    Ok(match filter {
        Filter::Gzip => Box::new(MultiGzDecoder::new(file)),
        Filter::Bzip2 => Box::new(MultiBzDecoder::new(file)),
        Filter::Xz => {
            let memory = u32::try_from(MEMORY >> 10).unwrap_or(u32::MAX);
            Box::new(XzReader::new_mem_limit(file, true, memory))
        }
        Filter::Zstd => {
            let mut decoder = zstd::Decoder::new(file)?;
            // 1 GB; the usual limit is 128 MB.
            decoder.window_log_max(30)?;
            Box::new(decoder)
        }
    })
}

/// Whether the data starts with the header of a TAR archive, which has a checksum.
pub fn starts(head: &[u8]) -> bool {
    let Ok(head) = <&[u8; 512]>::try_from(head) else {
        return false;
    };
    let header = Header::from_byte_slice(head);
    let sum: u32 = head[..148]
        .iter()
        .chain(&head[156..])
        .map(|b| u32::from(*b))
        .sum();
    // The checksum counts itself as eight spaces.
    header.cksum().is_ok_and(|stored| stored == sum + 8 * 32)
}

pub fn read<'a>(
    open: &dyn Fn() -> Result<Input<'a>>,
    filter: Option<Filter>,
    control: &Control,
    visit: &mut dyn Visit,
) -> Result<()> {
    let start = || -> Result<Box<dyn Read + 'a>> {
        let file = open()?;
        match filter {
            Some(filter) => decoder(filter, file).map_err(|e| failed(&e)),
            None => Ok(Box::new(file)),
        }
    };
    let mut names = None;
    let mut archive = Archive::new(start()?);
    for file in archive.entries().map_err(|e| failed(&e))? {
        let mut file = file.map_err(|e| failed(&e))?;
        control.check()?;
        let kind = match file.header().entry_type() {
            EntryType::Regular | EntryType::Continuous | EntryType::GNUSparse => Kind::File,
            EntryType::Directory => Kind::Folder,
            EntryType::XGlobalHeader => continue,
            _ => Kind::Special,
        };
        let raw = file.path_bytes().into_owned();
        let path = match str::from_utf8(&raw) {
            Ok(path) => path.to_owned(),
            Err(_) => {
                // All names are needed to recognize the encoding, so the archive is read twice.
                if names.is_none() {
                    names = Some(all_names(start()?)?);
                }
                names
                    .as_ref()
                    .map_or_else(String::new, |names: &Names| names.decode_western(&raw))
            }
        };
        let size = file.size();
        let entry = Entry {
            // Old programs mark folders like this.
            kind: if kind == Kind::File && raw.ends_with(b"/") {
                Kind::Folder
            } else {
                kind
            },
            path: safe::plain(&path),
            size: Some(size),
            modified: modified(&mut file),
            attributes: 0,
            encrypted: false,
        };
        visit.entry(&entry, &mut |to| match copy(&mut file, to) {
            Ok(copied) if copied == size => Ok(()),
            // The archive ends in the middle of the file.
            Ok(_) => Err(ErrorCode::Corrupt.into()),
            Err(Side::From(e) | Side::To(e)) => Err(failed(&e)),
        })?;
    }
    if filter.is_some() {
        let mut nowhere = Sink {
            write: &mut |_| control.check(),
            error: None,
        };
        let mut rest = archive.into_inner().take(PADDING);
        if let Err(Side::From(e) | Side::To(e)) = copy(&mut rest, &mut nowhere) {
            return Err(failed(&e));
        }
    }
    Ok(())
}

fn all_names(file: impl Read) -> Result<Names> {
    let mut names = Vec::new();
    for entry in Archive::new(file).entries().map_err(|e| failed(&e))? {
        // The caller finds the damage at the same place.
        let Ok(entry) = entry else { break };
        names.push(entry.path_bytes().into_owned());
    }
    Ok(Names::guess(names.iter().map(Vec::as_slice)))
}

fn modified(file: &mut ::tar::Entry<'_, impl Read>) -> Option<SystemTime> {
    let mut exact = None;
    if let Ok(Some(fields)) = file.pax_extensions() {
        for field in fields.flatten() {
            if field.key_bytes() == b"mtime" {
                exact = field.value().ok().and_then(|value| value.parse().ok());
            }
        }
    }
    if let Some(exact) = exact.and_then(|exact| Duration::try_from_secs_f64(exact).ok()) {
        return SystemTime::UNIX_EPOCH.checked_add(exact);
    }
    let seconds = file.header().mtime().ok()?;
    system::from_unix(i64::try_from(seconds).ok()?)
}

/// `notes.txt.gz` contains `notes.txt`.
pub fn read_single(
    archive: &Path,
    file: Input<'_>,
    filter: Filter,
    visit: &mut dyn Visit,
) -> Result<()> {
    let modified = file
        .file
        .get_ref()
        .file
        .metadata()
        .and_then(|data| data.modified());
    let mut content = decoder(filter, file).map_err(|e| failed(&e))?;
    let name = archive.file_stem().unwrap_or(archive.as_os_str());
    let entry = Entry {
        path: name.to_string_lossy().into_owned(),
        kind: Kind::File,
        size: None,
        modified: modified.ok(),
        attributes: 0,
        encrypted: false,
    };
    visit.entry(&entry, &mut |to| match copy(&mut content, to) {
        Ok(_) => Ok(()),
        Err(Side::From(e) | Side::To(e)) => Err(failed(&e)),
    })
}

fn failed(error: &io::Error) -> ErrorInfo {
    match error.kind() {
        io::ErrorKind::OutOfMemory => ErrorCode::TooLarge.into(),
        _ => damaged(error),
    }
}

/// The size of a file comes before its content, and compressed data cannot be taken back. So when
/// a file fails halfway, everything is packed again without it.
pub fn write(job: &Job<'_>, mut file: Output, filter: Option<Filter>) -> Result<Output> {
    loop {
        let writer = encoder(file, filter, job.level).map_err(|e| job.failed(&e))?;
        let (complete, writer) = write_once(job, writer)?;
        file = writer.end().map_err(|e| job.failed(&e))?;
        if complete {
            job.keep();
            return Ok(file);
        }
        rewind(&mut file).map_err(|e| job.failed(&e))?;
    }
}

fn write_once(job: &Job<'_>, writer: Box<dyn Encoder>) -> Result<(bool, Box<dyn Encoder>)> {
    let mut archive = Builder::new(writer);
    let mut complete = true;
    for (index, item) in job.items.iter().enumerate() {
        job.check()?;
        if job.is_failed(index) {
            continue;
        }
        let mut header = Header::new_gnu();
        let source = if item.folder {
            None
        } else {
            match job.source(index) {
                Some(source) => Some(source),
                None => continue,
            }
        };
        let stat = source.as_ref().map_or(item.stat, |source| source.stat);
        let since = stat
            .modified
            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok());
        header.set_mtime(since.map_or(0, |since| since.as_secs()));
        header.set_size(stat.size);
        let result = if let Some(source) = source {
            header.set_entry_type(EntryType::Regular);
            header.set_mode(0o644);
            archive.append_data(&mut header, &item.name, source)
        } else {
            header.set_entry_type(EntryType::Directory);
            header.set_mode(0o755);
            archive.append_data(&mut header, format!("{}/", item.name), io::empty())
        };
        if let Err(e) = result {
            job.leave_out(|| e)?;
            complete = false;
            break;
        }
    }
    let writer = archive.into_inner().map_err(|e| job.failed(&e))?;
    Ok((complete, writer))
}

trait Encoder: Write {
    fn end(self: Box<Self>) -> io::Result<Output>;
}

impl Encoder for Output {
    fn end(self: Box<Self>) -> io::Result<Output> {
        Ok(*self)
    }
}

impl Encoder for GzEncoder<Output> {
    fn end(self: Box<Self>) -> io::Result<Output> {
        self.finish()
    }
}

impl Encoder for BzEncoder<Output> {
    fn end(self: Box<Self>) -> io::Result<Output> {
        self.finish()
    }
}

impl Encoder for XzWriterMt<Output> {
    fn end(self: Box<Self>) -> io::Result<Output> {
        self.finish()
    }
}

impl Encoder for zstd::Encoder<'static, Output> {
    fn end(self: Box<Self>) -> io::Result<Output> {
        self.finish()
    }
}

/// Only gzip can store data without compressing it; the others use their fastest level.
fn encoder(
    file: Output,
    filter: Option<Filter>,
    level: CompressionLevel,
) -> io::Result<Box<dyn Encoder>> {
    let choose = |[store, fast, normal, best]: [u32; 4]| match level {
        CompressionLevel::Store => store,
        CompressionLevel::Fast => fast,
        CompressionLevel::Normal => normal,
        CompressionLevel::Best => best,
    };
    Ok(match filter {
        None => Box::new(file),
        Some(Filter::Gzip) => {
            let level = flate2::Compression::new(choose([0, 1, 6, 9]));
            Box::new(GzEncoder::new(file, level))
        }
        Some(Filter::Bzip2) => {
            let level = bzip2::Compression::new(choose([1, 1, 6, 9]));
            Box::new(BzEncoder::new(file, level))
        }
        Some(Filter::Xz) => {
            let mut options = XzOptions::with_preset(choose([0, 1, 5, 9]));
            options.set_block_size(NonZeroU64::new(16 << 20));
            // The best level needs about 700 MB for each thread.
            let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
            let threads = cores.min(if level == CompressionLevel::Best {
                2
            } else {
                8
            });
            let threads = u32::try_from(threads).unwrap_or(1);
            Box::new(XzWriterMt::new(file, options, threads)?)
        }
        Some(Filter::Zstd) => {
            let level = i32::try_from(choose([1, 1, 3, 17])).unwrap_or(3);
            Box::new(zstd::Encoder::new(file, level)?)
        }
    })
}
