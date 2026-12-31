//! TAR, plain and compressed, and single compressed files.

use super::pack::{Job, Output, rewind};
use super::text::Names;
use super::threads::{Blocks, Plan};
use super::{
    Entry, Filter, Input, Kind, MEMORY, MOST_ENTRIES, Side, Sink, Visit, copy, damaged, safe,
    stopped, system,
};
use crate::control::Control;
use ::tar::{Archive, Builder, EntryType, Header};
use bzip2::read::MultiBzDecoder;
use bzip2::{Action, Compress, Status};
use flate2::bufread::GzDecoder;
use flate2::write::GzEncoder;
use gf_contracts::ops::CompressionLevel;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use lzma_rust2::XzReader;
use std::cell::Cell;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::iter;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

/// How much data after the end of the entries is read to check the checksum at the very end.
const PADDING: u64 = 64 << 20;

/// How much may come before an entry: long names, additional fields and the places of the data in
/// a sparse file. The library keeps all of it in memory.
const EXTENSIONS: u64 = 4 << 20;

/// Everything in a TAR archive starts at a multiple of this.
const BLOCK: u64 = 512;

pub fn decoder<'a>(filter: Filter, file: impl Read + 'a) -> io::Result<Box<dyn Read + 'a>> {
    // Several compressed parts after each other are one file, as with the original tools.
    Ok(match filter {
        Filter::Gzip => Box::new(Gzip {
            part: Some(GzDecoder::new(BufReader::new(file))),
        }),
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

/// Reads the parts of a gzip file. Zeros at the end, which some downloads and all tapes have, are
/// ignored as by the original tool.
struct Gzip<R> {
    /// `None` at the end.
    part: Option<GzDecoder<R>>,
}

impl<R: BufRead> Read for Gzip<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while let Some(part) = &mut self.part {
            let length = part.read(buffer)?;
            if length > 0 || buffer.is_empty() {
                return Ok(length);
            }
            if let Some(mut file) = self.part.take().map(GzDecoder::into_inner)
                && !skip_zeros(&mut file)?
            {
                self.part = Some(GzDecoder::new(file));
            }
        }
        Ok(0)
    }
}

/// Returns whether nothing else follows.
fn skip_zeros(file: &mut impl BufRead) -> io::Result<bool> {
    loop {
        let data = file.fill_buf()?;
        if data.is_empty() {
            return Ok(true);
        }
        let zeros = data.iter().take_while(|byte| **byte == 0).count();
        let only_zeros = zeros == data.len();
        file.consume(zeros);
        if !only_zeros {
            return Ok(false);
        }
    }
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

/// The content of a compressed or plain TAR archive. Ends the reading before the library takes up
/// memory for more than [`EXTENSIONS`].
pub struct Stream<'a> {
    from: Box<dyn Read + 'a>,
    control: &'a Control,
    gate: Rc<Gate>,
}

#[derive(Default)]
pub struct Gate {
    position: Cell<u64>,
    end: Cell<u64>,
    /// There is no more data.
    ended: Cell<bool>,
}

impl Gate {
    /// Lets the content of an entry pass, which takes up `size` bytes from here, and the
    /// extensions of the next one.
    fn open(&self, size: u64) {
        let end = size.checked_next_multiple_of(BLOCK).unwrap_or(u64::MAX);
        let end = end.saturating_add(EXTENSIONS);
        self.end.set(self.position.get().saturating_add(end));
    }
}

impl Read for Stream<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // A decoder can produce gigabytes before it reads the file again.
        self.control.check().map_err(|_| stopped())?;
        let left = self.gate.end.get().saturating_sub(self.gate.position.get());
        if left == 0 {
            return Err(ErrorKind::InvalidData.into());
        }
        let most = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        let length = self.from.read(&mut buffer[..most])?;
        if length == 0 && !buffer.is_empty() {
            self.gate.ended.set(true);
        }
        self.gate
            .position
            .set(self.gate.position.get() + length as u64);
        Ok(length)
    }
}

impl<'a> Stream<'a> {
    pub fn new(from: Box<dyn Read + 'a>, control: &'a Control) -> (Self, Rc<Gate>) {
        let gate = Rc::new(Gate::default());
        gate.open(0);
        let stream = Self {
            from,
            control,
            gate: gate.clone(),
        };
        (stream, gate)
    }
}

pub fn read<'a>(
    open: &dyn Fn() -> Result<Input<'a>>,
    filter: Option<Filter>,
    control: &'a Control,
    visit: &mut dyn Visit,
) -> Result<()> {
    let start = || -> Result<(Archive<Stream<'a>>, Rc<Gate>)> {
        let file = open()?;
        let content = match filter {
            Some(filter) => decoder(filter, file).map_err(|e| failed(&e))?,
            None => Box::new(file),
        };
        let (stream, gate) = Stream::new(content, control);
        Ok((Archive::new(stream), gate))
    };
    let mut names = None;
    let (mut archive, gate) = start()?;
    for file in archive.entries().map_err(|e| failed(&e))? {
        let mut file = file.map_err(|e| failed(&e))?;
        control.check()?;
        let kind = file.header().entry_type();
        if kind == EntryType::XGlobalHeader {
            // Its records say something about other entries, and nothing that matters here.
            gate.open(file.size());
            continue;
        }
        let fields = Fields::of(&mut file);
        let stored = fields.stored(&file);
        gate.open(stored);
        let kind = match kind {
            EntryType::Regular | EntryType::Continuous | EntryType::GNUSparse => Kind::File,
            EntryType::Directory => Kind::Folder,
            _ => Kind::Special,
        };
        let raw = fields.name(&file);
        // TAR mostly has UTF-8, so a short name that is that and Chinese is not taken for Chinese as
        // in ZIP archives.
        let path = match str::from_utf8(&raw) {
            Ok(path) => safe::plain(path),
            Err(_) => {
                // All names are needed to recognize the encoding, so the archive is read twice.
                if names.is_none() {
                    let (archive, gate) = start()?;
                    names = Some(all_names(archive, &gate)?);
                }
                let names = names.as_ref();
                safe::plain(&names.map_or_else(String::new, |names| names.decode_western(&raw)))
            }
        };
        let size = fields.sparse.as_ref().map_or(file.size(), |s| s.size);
        let entry = Entry {
            // Old programs mark folders like this.
            kind: if kind == Kind::File && raw.ends_with(b"/") {
                Kind::Folder
            } else {
                kind
            },
            path,
            size: Some(size),
            modified: fields.modified.or_else(|| modified(file.header())),
            attributes: 0,
            encrypted: false,
        };
        let mut unread = true;
        visit.entry(&entry, &mut |to| {
            unread = false;
            let copied = match &fields.sparse {
                None => copy(&mut file, to),
                Some(sparse) if sparse.known => restore(&mut file, to, size),
                Some(_) => return Err(ErrorCode::Unsupported.into()),
            };
            match copied {
                Ok(copied) if copied == size => Ok(()),
                // The archive ends in the middle of the file.
                Ok(_) => Err(ErrorCode::Corrupt.into()),
                Err(Side::From(e) | Side::To(e)) => Err(failed(&e)),
            }
        })?;
        if unread {
            visit.skip(stored)?;
        }
    }
    if filter.is_none() && gate.ended.get() {
        // An empty block marks the end. Without it, files can be missing.
        return Err(ErrorCode::Corrupt.into());
    }
    if filter.is_some() {
        gate.open(PADDING);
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

fn all_names(mut archive: Archive<Stream<'_>>, gate: &Gate) -> Result<Names> {
    let entries = archive.entries().map_err(|e| failed(&e))?;
    // The caller finds the damage at the same place.
    let entries = entries.map_while(io::Result::ok).take(MOST_ENTRIES);
    let names = entries.map(|mut file| {
        if file.header().entry_type() == EntryType::XGlobalHeader {
            gate.open(file.size());
            return Vec::new();
        }
        let fields = Fields::of(&mut file);
        gate.open(fields.stored(&file));
        fields.name(&file)
    });
    Ok(Names::guess(names))
}

/// Additional fields of an entry, in the format that is called PAX.
#[derive(Default)]
struct Fields {
    /// Bytes in the archive, if they are not in the header. Read exactly as by the library: up to
    /// the first record that makes no sense, and only the first one with a size.
    size: Option<u64>,
    modified: Option<SystemTime>,
    sparse: Option<Sparse>,
}

/// A file whose long runs of zeros are left out, as GNU tar and the `tar` of Windows store it. The
/// library only knows the older way with a type of its own and would return the parts.
#[derive(Default)]
struct Sparse {
    /// Whether this is version 1.0. The two before it are only found in old archives.
    known: bool,
    size: u64,
    name: Option<Vec<u8>>,
}

impl Fields {
    fn of(file: &mut ::tar::Entry<'_, impl Read>) -> Self {
        let mut fields = Self::default();
        let Ok(Some(found)) = file.pax_extensions() else {
            return fields;
        };
        let mut version = [0; 2];
        let mut sized = false;
        for field in found {
            let Ok(field) = field else {
                sized = true;
                continue;
            };
            let (key, value) = (field.key_bytes(), field.value_bytes());
            let text = str::from_utf8(value).ok();
            let number = text.and_then(|text| text.parse::<u64>().ok());
            match key {
                b"size" if !sized => {
                    fields.size = number;
                    sized = true;
                }
                b"mtime" => fields.modified = text.and_then(parse_time),
                _ => {}
            }
            if let Some(key) = key.strip_prefix(b"GNU.sparse.") {
                let sparse = fields.sparse.get_or_insert_default();
                match key {
                    b"major" => version[0] = number.unwrap_or(0),
                    b"minor" => version[1] = number.unwrap_or(0),
                    b"name" => sparse.name = Some(value.to_owned()),
                    b"realsize" | b"size" => sparse.size = number.unwrap_or(0),
                    _ => {}
                }
                sparse.known = version == [1, 0];
            }
        }
        fields
    }

    /// Bytes that the content takes up in the archive. More than the library will pass over would
    /// let anything pass.
    fn stored(&self, file: &::tar::Entry<'_, impl Read>) -> u64 {
        if file.header().entry_type() != EntryType::GNUSparse {
            return file.size();
        }
        // The size is the one with all zeros there.
        self.size
            .unwrap_or_else(|| file.header().entry_size().unwrap_or(0))
    }

    fn name(&self, file: &::tar::Entry<'_, impl Read>) -> Vec<u8> {
        let name = self.sparse.as_ref().and_then(|sparse| sparse.name.clone());
        name.unwrap_or_else(|| file.path_bytes().into_owned())
    }
}

/// Writes a sparse file with all its zeros. Its content begins with the number of the parts, and
/// the place and size of each, one number in a line.
fn restore(from: &mut impl Read, to: &mut dyn Write, size: u64) -> std::result::Result<u64, Side> {
    let wrong = || Side::From(ErrorKind::InvalidData.into());
    let mut lines = Lines::default();
    let count = lines.number(from)?;
    if count > EXTENSIONS / 4 {
        return Err(wrong());
    }
    let mut parts = Vec::new();
    for _ in 0..count {
        parts.push((lines.number(from)?, lines.number(from)?));
    }
    // The data starts with the next block.
    let mut at = 0_u64;
    let zeros = |length, to: &mut dyn Write| copy(&mut io::repeat(0).take(length), to);
    for (start, length) in parts {
        let gap = start.checked_sub(at).ok_or_else(wrong)?;
        let end = start.checked_add(length).filter(|end| *end <= size);
        let end = end.ok_or_else(wrong)?;
        zeros(gap, to)?;
        if copy(&mut from.take(length), to)? != length {
            return Err(wrong());
        }
        at = end;
    }
    zeros(size - at, to)?;
    Ok(size)
}

/// Reads numbers in whole blocks.
#[derive(Default)]
struct Lines {
    block: Vec<u8>,
    at: usize,
}

impl Lines {
    fn number(&mut self, from: &mut impl Read) -> std::result::Result<u64, Side> {
        let wrong = || Side::From(ErrorKind::InvalidData.into());
        let mut number = 0_u64;
        loop {
            if self.at == self.block.len() {
                self.block.resize(BLOCK as usize, 0);
                self.at = 0;
                from.read_exact(&mut self.block).map_err(Side::From)?;
            }
            let byte = self.block[self.at];
            self.at += 1;
            number = match byte {
                b'\n' => return Ok(number),
                b'0'..=b'9' => number
                    .checked_mul(10)
                    .and_then(|number| number.checked_add(u64::from(byte - b'0')))
                    .ok_or_else(wrong)?,
                _ => return Err(wrong()),
            };
        }
    }
}

/// Whole seconds; a negative number has the same bits.
fn modified(header: &Header) -> Option<SystemTime> {
    system::from_unix(header.mtime().ok()?.cast_signed())
}

/// Seconds since 1970 with any number of decimal places, such as `-1.5`.
fn parse_time(text: &str) -> Option<SystemTime> {
    let (before, text) = match text.strip_prefix('-') {
        Some(text) => (true, text),
        None => (false, text),
    };
    let (seconds, fraction) = text.split_once('.').unwrap_or((text, ""));
    let digits = fraction.bytes().chain(iter::repeat(b'0')).take(9);
    let nanoseconds = digits.into_iter().try_fold(0_u32, |sum, digit| {
        Some(sum * 10 + char::from(digit).to_digit(10)?)
    })?;
    let distance = Duration::new(seconds.parse().ok()?, nanoseconds);
    if before {
        SystemTime::UNIX_EPOCH.checked_sub(distance)
    } else {
        SystemTime::UNIX_EPOCH.checked_add(distance)
    }
}

/// `None` if the header can hold the date: whole seconds from 1970 on.
fn exact_time(time: SystemTime) -> Option<String> {
    let (sign, distance) = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => ("", after),
        Err(before) => ("-", before.duration()),
    };
    let (seconds, fraction) = (distance.as_secs(), distance.subsec_nanos());
    if fraction > 0 {
        let text = format!("{sign}{seconds}.{fraction:09}");
        Some(text.trim_end_matches('0').to_owned())
    } else {
        (!sign.is_empty()).then(|| format!("{sign}{seconds}"))
    }
}

/// `notes.txt.gz` contains `notes.txt`.
pub fn read_single(
    archive: &Path,
    file: Input<'_>,
    filter: Filter,
    visit: &mut dyn Visit,
) -> Result<()> {
    let modified = file.file.get_ref().file().metadata();
    let modified = modified.and_then(|data| data.modified());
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
pub fn write<'a>(
    job: &Job<'_>,
    mut file: Output<'a>,
    filter: Option<Filter>,
) -> Result<Output<'a>> {
    loop {
        let writer = encoder(file, filter, job).map_err(|e| job.failed(&e))?;
        let (complete, writer) = write_once(job, writer)?;
        file = writer.end().map_err(|e| job.failed(&e))?;
        if complete {
            job.keep();
            return Ok(file);
        }
        rewind(&mut file).map_err(|e| job.failed(&e))?;
    }
}

fn write_once<'a>(
    job: &Job<'_>,
    writer: Box<dyn Encoder<'a> + 'a>,
) -> Result<(bool, Box<dyn Encoder<'a> + 'a>)> {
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
        if let Some(exact) = stat.modified.and_then(exact_time)
            && let Err(e) = archive.append_pax_extensions([("mtime", exact.as_bytes())])
        {
            job.leave_out(|| e)?;
        }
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

trait Encoder<'a>: Write {
    fn end(self: Box<Self>) -> io::Result<Output<'a>>;
}

impl<'a> Encoder<'a> for Output<'a> {
    fn end(self: Box<Self>) -> io::Result<Output<'a>> {
        Ok(*self)
    }
}

impl<'a> Encoder<'a> for GzEncoder<Output<'a>> {
    fn end(self: Box<Self>) -> io::Result<Output<'a>> {
        self.finish()
    }
}

/// Writes bzip2. The one of the library still compresses and writes what it has taken when it is
/// dropped, for which somebody who cancels would have to wait.
struct Bzip2<W> {
    raw: Compress,
    out: W,
    /// Not written yet.
    ready: Vec<u8>,
}

impl<W: Write> Bzip2<W> {
    fn new(out: W, level: u32) -> Self {
        Self {
            raw: Compress::new(bzip2::Compression::new(level), 0),
            out,
            ready: Vec::with_capacity(64 << 10),
        }
    }

    /// Returns how much was taken, and whether the end is written.
    fn step(&mut self, data: &[u8], action: Action) -> io::Result<(usize, bool)> {
        let before = self.raw.total_in();
        let status = self.raw.compress_vec(data, &mut self.ready, action)?;
        let taken = usize::try_from(self.raw.total_in() - before).unwrap_or(data.len());
        self.out.write_all(&self.ready)?;
        self.ready.clear();
        Ok((taken, matches!(status, Status::StreamEnd)))
    }
}

impl<W: Write> Write for Bzip2<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        loop {
            let (taken, _) = self.step(data, Action::Run)?;
            if taken > 0 || data.is_empty() {
                return Ok(taken);
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

impl<'a> Encoder<'a> for Bzip2<Output<'a>> {
    fn end(mut self: Box<Self>) -> io::Result<Output<'a>> {
        while !self.step(&[], Action::Finish)?.1 {}
        Ok(self.out)
    }
}

impl<'a> Encoder<'a> for Blocks<Output<'a>> {
    fn end(self: Box<Self>) -> io::Result<Output<'a>> {
        self.finish()
    }
}

impl<'a> Encoder<'a> for zstd::Encoder<'static, Output<'a>> {
    fn end(self: Box<Self>) -> io::Result<Output<'a>> {
        self.finish()
    }
}

/// Only gzip can store data without compressing it; the others use their fastest level.
fn encoder<'a>(
    file: Output<'a>,
    filter: Option<Filter>,
    job: &Job<'_>,
) -> io::Result<Box<dyn Encoder<'a> + 'a>> {
    let choose = |[store, fast, normal, best]: [u32; 4]| match job.level {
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
        Some(Filter::Bzip2) => Box::new(Bzip2::new(file, choose([1, 1, 6, 9]))),
        Some(Filter::Xz) => {
            // With the headers of the files.
            let bytes = job.size() + 2 * BLOCK * job.items.len() as u64;
            let plan = Plan::new(choose([0, 1, 5, 9]), 16 << 20, 8, bytes);
            Box::new(Blocks::new(file, plan, job.signals.clone()))
        }
        Some(Filter::Zstd) => {
            let level = i32::try_from(choose([1, 1, 3, 17])).unwrap_or(3);
            Box::new(zstd::Encoder::new(file, level)?)
        }
    })
}
