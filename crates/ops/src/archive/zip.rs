//! ZIP, with Zip64, AES-256 and the older ZipCrypto (only for reading).

use super::pack::{Job, Output, kept};
use super::system::{self, Date};
use super::text::Names;
use super::{Entry, Input, Kind, MEMORY, MOST_ENTRIES, Side, Summed, Visit, copy, damaged, safe};
use ::zip::result::ZipError;
use ::zip::write::{FullFileOptions, SimpleFileOptions};
use ::zip::{AesMode, CompressionMethod, DateTime, System, ZipArchive, ZipWriter};
use gf_contracts::ops::CompressionLevel;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use lzma_rust2::{LzmaReader, XzReader, lzma_get_memory_usage_by_props};
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::time::SystemTime;

pub fn read<'a>(
    open: &dyn Fn() -> Result<Input<'a>>,
    password: Option<&str>,
    visit: &mut dyn Visit,
) -> Result<()> {
    read_with(open, password, system::language(), visit)
}

pub fn read_with<'a>(
    open: &dyn Fn() -> Result<Input<'a>>,
    password: Option<&str>,
    language: Option<&'static [u8]>,
    visit: &mut dyn Visit,
) -> Result<()> {
    let mut archive = ZipArchive::new(open()?).map_err(failed)?;
    if archive.len() > MOST_ENTRIES {
        return Err(ErrorCode::TooLarge.into());
    }
    let index = Index::read(&mut open()?, archive.central_directory_start());
    let unmarked = (0..archive.len()).filter_map(|number| {
        let file = archive.by_index_data(number).ok()?;
        let marked = index.is_marked(file.central_header_start(), file.name_raw());
        (!marked).then(|| file.name_raw().to_owned())
    });
    let names = Names::guess_with(unmarked, language);
    // ZipCrypto accepts one of 256 wrong passwords. Once a checksum was right, the password is.
    let mut proven = false;
    for number in 0..archive.len() {
        let file = archive.by_index_data(number).map_err(failed)?;
        let marked = index.is_marked(file.central_header_start(), file.name_raw());
        let name = match names.decode(file.name_raw()) {
            Some(name) if !marked => name,
            _ => file.name().map_err(failed)?.into_owned(),
        };
        let more = index.more.get(&file.central_header_start());
        let entry = Entry {
            kind: if file.is_symlink() {
                Kind::Special
            } else if file.is_dir() || name.ends_with(['/', '\\']) {
                Kind::Folder
            } else {
                Kind::File
            },
            path: safe::plain(&name),
            size: Some(file.size()),
            modified: more
                .and_then(|more| more.modified)
                .or_else(|| local(file.last_modified()?)),
            attributes: file.external_attributes() & system::KEPT,
            encrypted: file.encrypted(),
        };
        let aes = more.is_some_and(|more| more.aes);
        let method = file.compression();
        let dictionary = matches!(method, CompressionMethod::Lzma | CompressionMethod::Xz);
        visit.entry(&entry, &mut |to| {
            if dictionary && !entry.encrypted {
                return unpack_lzma(&mut archive, number, to);
            }
            if dictionary {
                available()?;
            }
            let password = password.filter(|_| entry.encrypted).map(str::as_bytes);
            let mut content = match password {
                Some(password) => archive.by_index_decrypt(number, password),
                None => archive.by_index(number),
            }
            .map_err(failed)?;
            match copy(&mut content, to) {
                Ok(_) => {
                    proven |= entry.encrypted;
                    Ok(())
                }
                Err(Side::From(_)) if entry.encrypted && !aes && !proven => {
                    Err(ErrorCode::PasswordRequired.into())
                }
                Err(Side::From(e) | Side::To(e)) => Err(damaged(&e)),
            }
        })?;
    }
    for name in index.repeated {
        let entry = Entry {
            path: safe::plain(&names.decode_western(&name)),
            kind: Kind::File,
            size: None,
            modified: None,
            attributes: 0,
            encrypted: false,
        };
        visit.entry(&entry, &mut |_| Err(ErrorCode::AlreadyExists.into()))?;
    }
    Ok(())
}

/// The library gives these methods as much memory as the archive asks for.
fn unpack_lzma(
    archive: &mut ZipArchive<Input<'_>>,
    number: usize,
    to: &mut dyn Write,
) -> Result<()> {
    let mut raw = archive.by_index_raw(number).map_err(failed)?;
    let (method, size, sum) = (raw.compression(), raw.size(), raw.crc32());
    let most = u32::try_from(MEMORY >> 10).unwrap_or(u32::MAX);
    let decoder: Box<dyn Read + '_> = if method == CompressionMethod::Xz {
        Box::new(XzReader::new_mem_limit(raw, false, most))
    } else {
        // Version of the program, length of the properties, properties.
        let mut head = [0; 9];
        raw.read_exact(&mut head).map_err(|e| damaged(&e))?;
        let [_, _, 5, 0, properties, dictionary @ ..] = head else {
            return Err(ErrorCode::Corrupt.into());
        };
        // More than the size of the file is of no use.
        let dictionary = u64::from(u32::from_le_bytes(dictionary)).min(size);
        let dictionary = u32::try_from(dictionary).unwrap_or(u32::MAX);
        let needed = lzma_get_memory_usage_by_props(dictionary, properties);
        if needed.map_err(|e| damaged(&e))? > most {
            return Err(ErrorCode::TooLarge.into());
        }
        let decoder = LzmaReader::new_with_props(raw, size, properties, dictionary, None);
        Box::new(decoder.map_err(|e| damaged(&e))?)
    };
    // One byte more shows that the size is wrong.
    let mut decoder = decoder.take(size.saturating_add(1));
    let mut content = Summed::new(&mut decoder);
    match copy(&mut content, to) {
        Ok(length) if length == size && content.crc.sum() == sum => Ok(()),
        Ok(_) => Err(ErrorCode::Corrupt.into()),
        Err(Side::From(e)) if e.kind() == io::ErrorKind::OutOfMemory => {
            Err(ErrorCode::TooLarge.into())
        }
        Err(Side::From(e) | Side::To(e)) => Err(damaged(&e)),
    }
}

/// How much memory an encrypted file asks for is only known to the library, which ends the
/// application when there is not enough. Both methods can address 4 GB.
fn available() -> Result<()> {
    let mut most = Vec::<u8>::new();
    let most = most.try_reserve_exact(4 << 30);
    most.map_err(|_| ErrorCode::TooLarge.into())
}

/// What the library does not tell without going to every single file.
#[derive(Default)]
struct Index {
    /// By the position of the entry in the index of the archive.
    more: HashMap<u64, More>,
    /// Names that occur more than once. The library only knows the last file with such a name;
    /// the others are reported as failed.
    repeated: Vec<Vec<u8>>,
}

#[derive(Default)]
struct More {
    modified: Option<SystemTime>,
    aes: bool,
    /// The name is in UTF-8.
    utf8: bool,
}

impl Index {
    /// Whether the archive says that the name at this position is in UTF-8. Some old programs say
    /// so about every name.
    fn is_marked(&self, at: u64, name: &[u8]) -> bool {
        self.more.get(&at).is_some_and(|more| more.utf8) && str::from_utf8(name).is_ok()
    }

    fn read(file: &mut (impl Read + Seek), start: u64) -> Self {
        let mut index = Self::default();
        // Whatever cannot be read here fails in the library too.
        let _ = index.fill(file, start);
        index
    }

    fn fill(&mut self, file: &mut (impl Read + Seek), mut at: u64) -> io::Result<()> {
        file.seek(SeekFrom::Start(at))?;
        let mut seen = HashSet::new();
        loop {
            let mut head = [0; 46];
            file.read_exact(&mut head)?;
            if !head.starts_with(b"PK\x01\x02") {
                return Ok(());
            }
            let length = |at| u16::from_le_bytes([head[at], head[at + 1]]);
            let (name, extra, comment) = (length(28), length(30), length(32));
            let mut data = vec![0; usize::from(name) + usize::from(extra) + usize::from(comment)];
            file.read_exact(&mut data)?;
            let (name, rest) = data.split_at(name.into());
            let mut more = More::parse(&rest[..extra.into()]);
            more.utf8 = length(8) & 0x800 != 0;
            self.more.insert(at, more);
            if !seen.insert(name.to_owned()) {
                self.repeated.push(name.to_owned());
            }
            at += (head.len() + data.len()) as u64;
        }
    }
}

impl More {
    /// Reads the additional fields of an entry: number, length, content.
    fn parse(mut fields: &[u8]) -> Self {
        let mut more = Self::default();
        let mut exact = None;
        while let [id, id2, length, length2, rest @ ..] = fields {
            let length = u16::from_le_bytes([*length, *length2]);
            let Some((field, next)) = rest.split_at_checked(length.into()) else {
                break;
            };
            match (u16::from_le_bytes([*id, *id2]), field) {
                // Windows: after a reserved number, the attribute 1 with 24 bytes.
                (0x000A, [_, _, _, _, 1, 0, 24, 0, times @ ..]) => {
                    let time = times.first_chunk().map(|time| u64::from_le_bytes(*time));
                    exact = time.filter(|time| *time > 0).and_then(system::from_ticks);
                }
                // Unix: the first bit says that the date is there. Signed.
                (0x5455, [flags, times @ ..]) if flags & 1 == 1 => {
                    let time = times.first_chunk().map(|time| i32::from_le_bytes(*time));
                    more.modified = time.and_then(|time| system::from_unix(time.into()));
                }
                (0x9901, _) => more.aes = true,
                _ => {}
            }
            fields = next;
        }
        more.modified = exact.or(more.modified);
        more
    }
}

/// Without an additional field there is only the local time with two seconds precision.
fn local(date: DateTime) -> Option<SystemTime> {
    system::from_local(Date {
        year: date.year(),
        month: date.month().into(),
        day: date.day().into(),
        hour: date.hour().into(),
        minute: date.minute().into(),
        second: date.second().into(),
    })
}

fn failed(error: ZipError) -> ErrorInfo {
    match error {
        ZipError::Io(e) => damaged(&e),
        ZipError::InvalidPassword | ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => {
            ErrorCode::PasswordRequired.into()
        }
        ZipError::UnsupportedArchive(_) | ZipError::CompressionMethodNotSupported(_) => {
            ErrorCode::Unsupported.into()
        }
        _ => ErrorCode::Corrupt.into(),
    }
}

pub fn write<'a>(job: &Job<'_>, file: Output<'a>) -> Result<Output<'a>> {
    let gave_up = |error: ZipError| job.failed(&error.into());
    let mut archive = ZipWriter::new(file);
    for (index, item) in job.items.iter().enumerate() {
        job.check()?;
        if item.folder {
            let stat = &item.stat;
            let options = options(stat.modified, stat.attributes).map_err(gave_up)?;
            archive
                .add_directory(item.name.as_str(), options)
                .map_err(gave_up)?;
            continue;
        }
        let Some(mut source) = job.source(index) else {
            continue;
        };
        let stat = source.stat;
        let mut options = options(stat.modified, stat.attributes)
            .map_err(gave_up)?
            // Data that cannot be compressed grows a little.
            .large_file(stat.size > 0xF000_0000);
        options = match job.level {
            CompressionLevel::Store => options.compression_method(CompressionMethod::Stored),
            level => options.compression_level(Some(match level {
                CompressionLevel::Fast => 1,
                CompressionLevel::Best => 9,
                _ => 6,
            })),
        };
        if let Some(password) = job.password {
            options = options.with_aes_encryption(AesMode::Aes256, password);
        }
        archive
            .start_file(item.name.as_str(), options)
            .map_err(gave_up)?;
        if let Err(Side::From(e) | Side::To(e)) = copy(&mut source, &mut archive) {
            job.leave_out(|| e)?;
            archive.abort_file().map_err(gave_up)?;
            // Otherwise the rest of the file stays in the archive.
            if let Some(file) = archive.get_ref() {
                let mut file = file.get_ref().file();
                let end = file.stream_position();
                end.and_then(|end| file.set_len(end))
                    .map_err(|e| job.failed(&e))?;
            }
        }
        job.keep();
    }
    archive.finish().map_err(gave_up)
}

/// The date is stored three times: exact for Windows programs, in seconds for others, and in
/// local time for Explorer and old programs.
fn options<'a>(
    modified: Option<SystemTime>,
    attributes: u32,
) -> ::zip::result::ZipResult<FullFileOptions<'a, 'a>> {
    let mut options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .system(System::Dos)
        .external_attributes(kept(attributes))
        .last_modified_time(DateTime::DEFAULT)
        .into_full_options();
    let Some(modified) = modified else {
        return Ok(options);
    };
    if let Some(ticks) = system::to_ticks(modified) {
        options = options.with_ntfs_times(ticks, ticks, ticks)?;
    }
    if let Ok(since) = modified.duration_since(SystemTime::UNIX_EPOCH)
        && let Ok(seconds) = i32::try_from(since.as_secs())
    {
        let seconds = Some(seconds.cast_unsigned());
        options = options.with_extended_timestamp(seconds, None, None)?;
    }
    let small = |number: u16| u8::try_from(number).unwrap_or(0);
    if let Some(local) = system::to_local(modified)
        && let Ok(time) = DateTime::from_date_and_time(
            local.year,
            small(local.month),
            small(local.day),
            small(local.hour),
            small(local.minute),
            small(local.second),
        )
    {
        options = options.last_modified_time(time);
    }
    Ok(options)
}
