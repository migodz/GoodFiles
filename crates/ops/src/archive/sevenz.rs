//! 7z. Files are packed together in blocks, which makes many small files much smaller.

use super::pack::{Item, Job, Output, Source, Stat, kept};
use super::system;
use super::threads::Plan;
use super::{
    ENOUGH, Entry, INDEX, Kind, MEMORY, MOST_ENTRIES, Side, Summed, Visit, copy, damaged, discard,
    safe,
};
use crate::control::Control;
use gf_contracts::ops::CompressionLevel;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{
    Archive, ArchiveEntry, ArchiveWriter, BlockDecoder, EncoderConfiguration, EncoderMethod, Error,
    NtTime, Password, SourceReader,
};
use std::io::{self, Read, Seek, SeekFrom};

/// Unpacking one file means unpacking its block up to there.
const BLOCK: u64 = 256 << 20;

/// 7-Zip uses 2^19 rounds too. The library's own default of 2^8 hardly slows down guessing.
const KEY_ROUNDS: u8 = 19;

pub fn read(
    mut file: impl Read + Seek,
    password: Option<&str>,
    control: &Control,
    visit: &mut dyn Visit,
) -> Result<()> {
    let [memory, index] = [MEMORY, INDEX].map(|m| usize::try_from(m >> 10).unwrap_or(usize::MAX));
    let mut key = Password::empty();
    // Once something was decrypted correctly, later errors are damage and not a wrong password.
    let mut proven = false;
    let mut archive = match Archive::read_with_memory_limit(&mut file, &key, index) {
        Err(Error::PasswordRequired) => {
            // Even the names are encrypted.
            key = Password::from(password.ok_or(ErrorCode::PasswordRequired)?);
            proven = true;
            file.seek(SeekFrom::Start(0)).map_err(|e| damaged(&e))?;
            Archive::read_with_memory_limit(&mut file, &key, index).map_err(|e| {
                match failed(&e, false).code {
                    ErrorCode::Corrupt => ErrorCode::PasswordRequired.into(),
                    _ => failed(&e, false),
                }
            })?
        }
        result => {
            key = password.map_or(key, Password::from);
            result.map_err(|e| failed(&e, false))?
        }
    };
    if archive.files.len() > MOST_ENTRIES {
        return Err(ErrorCode::TooLarge.into());
    }

    // The library gives up the whole block after a wrong checksum, although the files behind it can
    // be fine. So the checksums are compared here.
    let sums: Vec<Option<u64>> = archive
        .files
        .iter_mut()
        .map(|file| std::mem::take(&mut file.has_crc).then_some(file.crc))
        .collect();

    let wanted = |entry: &Entry, visit: &dyn Visit| entry.kind == Kind::File && visit.wants(entry);
    if !proven {
        let locked = (0..archive.blocks.len()).find(|index| {
            let entries = entries(&archive, *index);
            is_encrypted(&archive, *index) && entries.iter().any(|entry| wanted(entry, visit))
        });
        if let Some(index) = locked {
            let decoder =
                BlockDecoder::new_with_memory_limit(1, memory, index, &archive, &key, &mut file);
            let first = archive.stream_map.block_first_file_index[index];
            proven = check(decoder, &sums[first..], decodes_strictly(&archive, index))?;
        }
    }

    for index in 0..archive.blocks.len() {
        let encrypted = is_encrypted(&archive, index);
        let decoder =
            BlockDecoder::new_with_memory_limit(1, memory, index, &archive, &key, &mut file);
        let first = archive.stream_map.block_first_file_index[index];
        let entries = entries(&archive, index);
        let needed = entries.iter().rposition(|entry| wanted(entry, visit));
        let needed = needed.map_or(0, |last| last + 1);

        let mut done = 0;
        let mut stop = None;
        // The rest of a block is lost when it cannot be decoded.
        let mut lost = ErrorInfo::new(ErrorCode::Corrupt);
        if needed > 0 {
            let result = decoder.for_each_entries(&mut |_, content| {
                let visited = visit.entry(&entries[done], &mut |to| {
                    let mut content = Summed::new(content);
                    match copy(&mut content, to) {
                        Ok(_) => match sums[first + done] {
                            Some(sum) if sum != u64::from(content.crc.sum()) => {
                                Err(wrong(encrypted && !proven))
                            }
                            sum => {
                                proven |= encrypted && sum.is_some();
                                Ok(())
                            }
                        },
                        Err(Side::From(e)) => Err(failed(&e.into(), encrypted && !proven)),
                        Err(Side::To(e)) => Err(damaged(&e)),
                    }
                });
                done += 1;
                if let Err(error) = visited {
                    stop = Some(error);
                    return Ok(false);
                }
                if done == needed {
                    return Ok(false);
                }
                // Nothing is left after an entry that was read.
                match discard(control, visit, |nowhere| copy(content, nowhere)) {
                    Ok(Ok(_)) => Ok(true),
                    Ok(Err(Side::From(e) | Side::To(e))) => Err(e.into()),
                    Err(error) => {
                        stop = Some(error);
                        Ok(false)
                    }
                }
            });
            if let Some(error) = stop {
                return Err(error);
            }
            if let Err(error) = result {
                lost = failed(&error, encrypted && !proven);
            }
        }
        for entry in &entries[done..] {
            visit.entry(entry, &mut |_| Err(lost.clone()))?;
        }
    }

    for (file, block) in archive
        .files
        .iter()
        .zip(&archive.stream_map.file_block_index)
    {
        // Folders and empty files.
        if block.is_none() {
            visit.entry(&entry(file, false), &mut |_| Ok(()))?;
        }
    }
    Ok(())
}

fn has_method(archive: &Archive, block: usize, methods: &[&[u8]]) -> bool {
    let mut coders = archive.blocks[block].coders.iter();
    coders.any(|coder| methods.contains(&coder.encoder_method_id()))
}

fn is_encrypted(archive: &Archive, block: usize) -> bool {
    has_method(archive, block, &[EncoderMethod::ID_AES256_SHA256])
}

/// Whether a decoder fails soon with data that was decrypted with a wrong password. PPMd takes any.
fn decodes_strictly(archive: &Archive, block: usize) -> bool {
    let strict = [
        EncoderMethod::ID_LZMA,
        EncoderMethod::ID_LZMA2,
        EncoderMethod::ID_BZIP2,
        EncoderMethod::ID_DEFLATE,
        EncoderMethod::ID_ZSTD,
    ];
    has_method(archive, block, &strict)
}

fn entries(archive: &Archive, block: usize) -> Vec<Entry> {
    let encrypted = is_encrypted(archive, block);
    let first = archive.stream_map.block_first_file_index[block];
    let files = archive.files[first..].iter();
    files
        .zip(&archive.stream_map.file_block_index[first..])
        .take_while(|(_, own)| **own == Some(block))
        .map(|(file, _)| entry(file, encrypted))
        .collect()
}

/// Decodes the start of an encrypted block. Fails when the password is wrong, and returns whether
/// it is certainly right. One file with the right checksum proves that, also after damaged ones.
fn check<R: Read + Seek>(
    decoder: BlockDecoder<'_, R>,
    sums: &[Option<u64>],
    strict: bool,
) -> Result<bool> {
    let mut left = ENOUGH;
    let mut doubt = None;
    let mut right = false;
    let mut done = 0;
    let result = decoder.for_each_entries(&mut |_, content| {
        let mut content = Summed::new(content);
        match copy(&mut (&mut content).take(left), &mut io::sink()) {
            Ok(length) => left -= length,
            Err(Side::From(e) | Side::To(e)) => return Err(e.into()),
        }
        if left == 0 {
            right = strict && doubt.is_none();
            return Ok(false);
        }
        match sums.get(done).copied().flatten() {
            Some(sum) if sum != u64::from(content.crc.sum()) => doubt = Some(wrong(true)),
            sum => right |= sum.is_some(),
        }
        done += 1;
        Ok(!right)
    });
    if let Err(error) = result {
        doubt = Some(failed(&error, true));
    }
    match doubt {
        // Anything else is found again where it belongs to a file.
        Some(error) if !right && error.code == ErrorCode::PasswordRequired => Err(error),
        _ => Ok(right),
    }
}

fn entry(file: &ArchiveEntry, encrypted: bool) -> Entry {
    const REPARSE_POINT: u32 = 0x400;
    const UNIX: u32 = 0x8000;
    let attributes = if file.has_windows_attributes {
        file.windows_attributes
    } else {
        0
    };
    let unix_kind = if attributes & UNIX == 0 {
        0
    } else {
        attributes >> 28
    };
    // Regular files and folders of Unix are 8 and 4.
    let special = attributes & REPARSE_POINT != 0 || !matches!(unix_kind, 0 | 4 | 8);
    Entry {
        path: safe::plain(&file.name),
        kind: if special || file.is_anti_item {
            Kind::Special
        } else if file.is_directory {
            Kind::Folder
        } else {
            Kind::File
        },
        size: Some(file.size),
        modified: file
            .has_last_modified_date
            .then(|| system::from_ticks(file.last_modified_date.into()))
            .flatten(),
        attributes: attributes & system::KEPT,
        encrypted,
    }
}

fn failed(error: &Error, maybe_password: bool) -> ErrorInfo {
    match error {
        Error::PasswordRequired => ErrorCode::PasswordRequired.into(),
        Error::Unsupported(_)
        | Error::UnsupportedVersion { .. }
        | Error::UnsupportedCompressionMethod(_)
        | Error::ExternalUnsupported => ErrorCode::Unsupported.into(),
        Error::MaxMemLimited { .. }
        | Error::EntryLimitExceeded { .. }
        | Error::TotalSizeLimitExceeded { .. } => ErrorCode::TooLarge.into(),
        Error::Io(e, _) | Error::MaybeBadPassword(e) if e.raw_os_error().is_some() => {
            ErrorInfo::from_io(e)
        }
        _ => wrong(maybe_password),
    }
}

/// The content makes no sense.
fn wrong(maybe_password: bool) -> ErrorInfo {
    if maybe_password {
        ErrorCode::PasswordRequired.into()
    } else {
        ErrorCode::Corrupt.into()
    }
}

pub fn write<'a>(job: &Job<'_>, file: Output<'a>) -> Result<Output<'a>> {
    let gave_up = |error: Error| job.failed(&into_io(error));
    let mut archive = ArchiveWriter::new(file).map_err(gave_up)?;
    archive.set_encrypt_header(job.password.is_some());

    let mut block = Vec::new();
    let mut size = 0;
    for (index, item) in job.items.iter().enumerate() {
        job.check()?;
        if item.folder {
            archive
                .push_archive_entry(described(item, item.stat), None::<io::Empty>)
                .map_err(gave_up)?;
            continue;
        }
        let Some(stat) = job.stat(index) else {
            continue;
        };
        if size + stat.size > BLOCK && !block.is_empty() {
            write_block(job, &mut archive, &mut block)?;
            size = 0;
        }
        block.push((index, stat));
        size += stat.size;
    }
    write_block(job, &mut archive, &mut block)?;
    archive.set_content_methods(methods(job, 0));
    let mut file = archive.finish().map_err(|e| job.failed(&e))?;
    seek_to_end(&mut file).map_err(|e| job.failed(&e))?;
    Ok(file)
}

/// The library finishes at the start of the file, where the position and size of the index are.
/// The index is the last part of the archive.
fn seek_to_end(file: &mut Output<'_>) -> io::Result<()> {
    const START: u64 = 32;
    let mut numbers = [[0; 8]; 2];
    file.seek(SeekFrom::Start(12))?;
    for number in &mut numbers {
        file.get_mut().read_exact(number)?;
    }
    let [index, size] = numbers.map(u64::from_le_bytes);
    file.seek(SeekFrom::Start(START + index + size)).map(drop)
}

/// Tries again without the files that fail, because the data of a block cannot be separated.
fn write_block(
    job: &Job<'_>,
    archive: &mut ArchiveWriter<Output<'_>>,
    block: &mut Vec<(usize, Stat)>,
) -> Result<()> {
    while !block.is_empty() {
        let size = block.iter().map(|(_, stat)| stat.size).sum();
        archive.set_content_methods(methods(job, size));
        let entries = block
            .iter()
            .map(|(index, stat)| described(&job.items[*index], *stat));
        let sources = block.iter().map(|(index, stat)| {
            SourceReader::new(Lazy {
                job,
                index: *index,
                stat: *stat,
                source: None,
            })
        });
        match archive.push_archive_entries(entries.collect(), sources.collect()) {
            Ok(_) => break,
            Err(error) => job.leave_out(|| into_io(error))?,
        }
        block.retain(|(index, _)| !job.is_failed(*index));
    }
    block.clear();
    job.keep();
    Ok(())
}

/// Opens a file when its turn comes, because a block can have thousands.
struct Lazy<'a> {
    job: &'a Job<'a>,
    index: usize,
    stat: Stat,
    source: Option<Source<'a>>,
}

impl Read for Lazy<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.source.is_none() {
            self.source = Some(self.job.source_like(self.index, self.stat)?);
        }
        self.source.as_mut().map_or(Ok(0), |s| s.read(buffer))
    }
}

/// For a block with so many bytes. There is a new key for every block, so that equal beginnings are
/// not visible.
fn methods(job: &Job<'_>, size: u64) -> Vec<EncoderConfiguration> {
    let mut methods = Vec::new();
    if let Some(password) = job.password {
        let mut aes = AesEncoderOptions::new(Password::from(password));
        aes.num_cycles_power = KEY_ROUNDS;
        methods.push(aes.into());
    }
    let (level, chunk, threads) = match job.level {
        CompressionLevel::Store => {
            methods.push(EncoderConfiguration::new(EncoderMethod::COPY));
            return methods;
        }
        CompressionLevel::Fast => (1, 8 << 20, 8),
        CompressionLevel::Normal => (5, 16 << 20, 8),
        // A thread needs up to 1 GB.
        CompressionLevel::Best => (9, 128 << 20, 2),
    };
    let plan = Plan::new(level, chunk, threads, size);
    let mut lzma = if plan.threads == 1 {
        Lzma2Options::from_level(level)
    } else {
        Lzma2Options::from_level_mt(level, plan.threads, plan.block)
    };
    lzma.set_dictionary_size(plan.dictionary);
    // While the operation is paused, the library completes the chunks that it has begun.
    lzma.set_cancellation(job.signals.cancelled());
    methods.push(lzma.into());
    methods
}

fn described(item: &Item, stat: Stat) -> ArchiveEntry {
    let mut entry = if item.folder {
        ArchiveEntry::new_directory(&item.name)
    } else {
        ArchiveEntry::new_file(&item.name)
    };
    if let Some(ticks) = stat.modified.and_then(system::to_ticks) {
        entry.has_last_modified_date = true;
        entry.last_modified_date = NtTime::new(ticks);
    }
    entry.has_windows_attributes = true;
    entry.windows_attributes = kept(stat.attributes);
    entry
}

fn into_io(error: Error) -> io::Error {
    match error {
        Error::Io(e, _) => e,
        error => io::Error::other(error),
    }
}
