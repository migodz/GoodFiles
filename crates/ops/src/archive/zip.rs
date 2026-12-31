//! ZIP, with Zip64, AES-256 and the older ZipCrypto (only for reading).

use super::dictionary::{self, Fault, Relabelled};
use super::pack::{Job, Output, kept};
use super::system::{self, Date};
use super::text::Names;
use super::{ENOUGH, Entry, Input, Kind, MOST_ENTRIES, Side, Visit, copy, damaged, receive, safe};
use crate::control::Control;
use ::zip::result::ZipError;
use ::zip::write::{FullFileOptions, SimpleFileOptions};
use ::zip::{AesMode, CompressionMethod, DateTime, System, ZipArchive, ZipReadOptions, ZipWriter};
use gf_contracts::ops::CompressionLevel;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::Result;
use std::collections::{HashMap, HashSet};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::SystemTime;

/// Bits that wrong passwords have to pass before a password is believed to be right.
const CERTAIN: u32 = 24;

pub fn read<'a>(
    open: Open<'_, 'a>,
    password: Option<&str>,
    control: &Control,
    visit: &mut dyn Visit,
) -> Result<()> {
    read_with(open, password, system::language(), control, visit)
}

pub fn read_with<'a>(
    open: Open<'_, 'a>,
    password: Option<&str>,
    language: Option<&'static [u8]>,
    control: &Control,
    visit: &mut dyn Visit,
) -> Result<()> {
    // Cancelling ends the reading. What the library does afterwards cannot be interrupted, and takes
    // about half a second for 900,000 entries.
    let file = Some(open()?);
    let archive = ZipArchive::new(Reopened { open, file }).map_err(failed)?;
    if archive.len() > MOST_ENTRIES {
        return Err(ErrorCode::TooLarge.into());
    }
    let mut index = Index::read(&mut open()?, archive.central_directory_start());
    index.find_repeated(&mut open()?, &archive);
    // The index is in memory now, so nothing else notices that the operation was cancelled.
    let goes_on = |number: usize| !number.is_multiple_of(4096) || !control.is_cancelled();
    let numbers = (0..archive.len()).take_while(|number| goes_on(*number));
    let unmarked = numbers.filter_map(|number| {
        let file = archive.by_index_data(number).ok()?;
        let marked = index.is_marked(file.central_header_start(), file.name_raw());
        (!marked).then(|| file.name_raw().to_owned())
    });
    let names = Names::guess_with(unmarked, language);
    let mut files = Files {
        open,
        archive,
        index,
        names,
        password: password.map(str::as_bytes),
        proven: false,
        relabelled: None,
    };
    files.check_password(control, visit)?;
    if visit.checks_only() {
        files.check_others(control, visit)?;
    }
    for number in 0..files.archive.len() {
        if !goes_on(number) {
            return Err(ErrorCode::Cancelled.into());
        }
        let entry = files.entry(number)?;
        visit.entry(&entry, &mut |to| files.extract(number, to))?;
    }
    for name in &files.index.repeated {
        let entry = Entry {
            path: safe::plain(&files.names.decode_western(name)),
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

type Open<'o, 'a> = &'o (dyn Fn() -> Result<Input<'a>> + Sync);

/// The file of the archive, which every copy opens again when it is needed. So threads can share
/// what the library knows about the archive.
struct Reopened<'o, 'a> {
    open: Open<'o, 'a>,
    file: Option<Input<'a>>,
}

impl<'a> Reopened<'_, 'a> {
    fn file(&mut self) -> io::Result<&mut Input<'a>> {
        if self.file.is_none() {
            let file = (self.open)();
            self.file = Some(file.map_err(|error| io::Error::other(format!("{:?}", error.code)))?);
        }
        self.file.as_mut().ok_or_else(|| ErrorKind::Other.into())
    }
}

impl Clone for Reopened<'_, '_> {
    fn clone(&self) -> Self {
        Self {
            open: self.open,
            file: None,
        }
    }
}

impl Read for Reopened<'_, '_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file()?.read(buffer)
    }
}

impl Seek for Reopened<'_, '_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file()?.seek(position)
    }
}

struct Files<'o, 'a> {
    open: Open<'o, 'a>,
    archive: ZipArchive<Reopened<'o, 'a>>,
    index: Index,
    names: Names,
    password: Option<&'o [u8]>,
    /// The password is right: later errors are damage.
    proven: bool,
    /// For encrypted files with a dictionary, once there is one.
    relabelled: Option<ZipArchive<Relabelled<Input<'a>>>>,
}

impl Files<'_, '_> {
    fn entry(&self, number: usize) -> Result<Entry> {
        let file = self.archive.by_index_data(number).map_err(failed)?;
        let marked = (self.index).is_marked(file.central_header_start(), file.name_raw());
        let name = match self.names.decode(file.name_raw()) {
            Some(name) if !marked => name,
            _ => file.name().map_err(failed)?.into_owned(),
        };
        let more = self.index.more.get(&file.central_header_start());
        Ok(Entry {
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
        })
    }

    /// Decodes the smallest of the encrypted files that are wanted, which has a checksum. Of a
    /// large one the beginning has to do.
    fn check_password(&mut self, control: &Control, visit: &dyn Visit) -> Result<()> {
        let mut smallest: Option<(u64, usize)> = None;
        for number in 0..self.archive.len() {
            let file = self.archive.by_index_data(number).map_err(failed)?;
            // An empty file says nothing, so it comes last.
            let size = file.size().checked_sub(1).unwrap_or(u64::MAX);
            if !file.encrypted() || smallest.is_some_and(|(other, _)| other <= size) {
                continue;
            }
            let entry = self.entry(number)?;
            if entry.kind == Kind::File && visit.wants(&entry) {
                smallest = Some((size, number));
            }
        }
        let Some((_, number)) = smallest else {
            return Ok(());
        };
        let mut read = 0;
        let result = receive(&mut |to| self.extract(number, to), &mut |data| {
            read += data.len() as u64;
            control.check()?;
            if read > ENOUGH {
                return Err(ErrorCode::Internal.into());
            }
            Ok(())
        });
        match result {
            Err(error) if error.code == ErrorCode::PasswordRequired => return Err(error),
            // Other errors are found again where they belong to the file.
            _ => {}
        }
        // A decoder does not get so far with data that makes no sense.
        let file = self.archive.by_index_data(number).map_err(failed)?;
        self.proven |= read > ENOUGH && file.compression() != CompressionMethod::Stored;
        Ok(())
    }

    /// Every file can have a password of its own. The first check of a file finds nearly all wrong
    /// ones; with the newer encryption it takes about a millisecond, so several threads do it.
    fn check_others(&self, control: &Control, visit: &dyn Visit) -> Result<()> {
        /// Fewer are not worth another thread.
        const SHARE: usize = 32;
        let Some(password) = self.password else {
            return Ok(());
        };
        let mut numbers = Vec::new();
        for number in 0..self.archive.len() {
            let file = self.archive.by_index_data(number).map_err(failed)?;
            if !file.encrypted() {
                continue;
            }
            let entry = self.entry(number)?;
            if entry.kind == Kind::File && visit.wants(&entry) {
                numbers.push(number);
            }
        }
        let cores = thread::available_parallelism().map_or(1, NonZero::get);
        let threads = cores.min(numbers.len().div_ceil(SHARE)).max(1);
        let next = AtomicUsize::new(0);
        let wrong = AtomicBool::new(false);
        let check = |mut archive: ZipArchive<Reopened<'_, '_>>| {
            while let Some(number) = numbers.get(next.fetch_add(1, Ordering::Relaxed)) {
                if control.is_cancelled() || wrong.load(Ordering::Relaxed) {
                    return;
                }
                // Other errors are found again where they belong to the file.
                if let Err(ZipError::InvalidPassword) = archive.by_index_decrypt(*number, password)
                {
                    wrong.store(true, Ordering::Relaxed);
                }
            }
        };
        thread::scope(|scope| {
            for _ in 1..threads {
                let archive = self.archive.clone();
                scope.spawn(|| check(archive));
            }
            check(self.archive.clone());
        });
        control.check()?;
        if wrong.into_inner() {
            return Err(ErrorCode::PasswordRequired.into());
        }
        Ok(())
    }

    fn extract(&mut self, number: usize, to: &mut dyn Write) -> Result<()> {
        let file = self.archive.by_index_data(number).map_err(failed)?;
        let (encrypted, size) = (file.encrypted(), file.size());
        let aes = self.index.aes(file.central_header_start());
        let error = match self.decode(number, to) {
            Ok(()) => {
                self.proven |= encrypted && size > 0;
                return Ok(());
            }
            Err(Fault::Place) => return Err(ErrorCode::Corrupt.into()),
            Err(Fault::Data(error)) => error,
        };
        // The older encryption accepts one of 256 wrong passwords.
        let doubtful = encrypted && aes.is_none() && !self.proven;
        if doubtful && error.code == ErrorCode::Corrupt {
            self.proven = self.opens_others(number);
            if !self.proven {
                return Err(ErrorCode::PasswordRequired.into());
            }
        }
        Err(error)
    }

    /// Whether the password passes the first check of so many other files that it must be right.
    fn opens_others(&mut self, number: usize) -> bool {
        let Some(password) = self.password else {
            return false;
        };
        let mut bits = 0;
        for other in (0..self.archive.len()).filter(|other| *other != number) {
            let Ok(file) = self.archive.by_index_data(other) else {
                continue;
            };
            if !file.encrypted() {
                continue;
            }
            let aes = self.index.aes(file.central_header_start());
            match self.archive.by_index_decrypt(other, password) {
                Ok(_) => bits += if aes.is_some() { 16 } else { 8 },
                Err(ZipError::InvalidPassword) => return false,
                Err(_) => {}
            }
            if bits >= CERTAIN {
                return true;
            }
        }
        false
    }

    fn decode(&mut self, number: usize, to: &mut dyn Write) -> std::result::Result<(), Fault> {
        let failed = |error| Fault::Data(failed(error));
        let file = self.archive.by_index_data(number).map_err(failed)?;
        let (encrypted, method) = (file.encrypted(), file.compression());
        let password = self.password.filter(|_| encrypted);
        if !dictionary::has_dictionary(method) {
            let content = match password {
                Some(password) => self.archive.by_index_decrypt(number, password),
                None => self.archive.by_index(number),
            };
            copy(&mut content.map_err(failed)?, to)?;
            return Ok(());
        }
        let (size, sum) = (file.size(), file.crc32());
        // The second version of the encryption has a better checksum of its own instead.
        let sum = (self.index.aes(file.central_header_start()) != Some(2)).then_some(sum);
        if !encrypted {
            let raw = self.archive.by_index_raw(number).map_err(failed)?;
            return dictionary::unpack(raw, method, (size, sum), to);
        }
        if self.relabelled.is_none() {
            let changes = std::mem::take(&mut self.index.changes);
            let file = Relabelled::new((self.open)().map_err(Fault::Data)?, changes);
            self.relabelled = Some(ZipArchive::new(file).map_err(failed)?);
        }
        let Some(archive) = &mut self.relabelled else {
            return Err(Fault::Data(ErrorCode::Internal.into()));
        };
        let options = ZipReadOptions::new().password(password).ignore_crc32(true);
        let raw = archive.by_index_with_options(number, options);
        dictionary::unpack(raw.map_err(failed)?, method, (size, sum), to)
    }
}

/// What the library does not tell without going to every single file.
#[derive(Default)]
struct Index {
    /// By the position of the entry in the index of the archive.
    more: HashMap<u64, More>,
    /// Names of the files that the library leaves out, because a later one has the same name. They
    /// are reported as failed.
    repeated: Vec<Vec<u8>>,
    /// For [`Relabelled`]: encrypted files with a dictionary are not compressed, and so large that
    /// this does not matter.
    changes: Vec<(u64, u8)>,
}

#[derive(Default)]
struct More {
    modified: Option<SystemTime>,
    /// Version of the newer encryption.
    aes: Option<u16>,
    /// Places in the additional fields: of the method of an encrypted file, and of a size that is
    /// too large for the usual place.
    method_at: Option<usize>,
    size_at: Option<usize>,
    /// The name is in UTF-8.
    utf8: bool,
}

impl Index {
    /// Whether the archive says that the name at this position is in UTF-8. Some old programs say
    /// so about every name.
    fn is_marked(&self, at: u64, name: &[u8]) -> bool {
        self.more.get(&at).is_some_and(|more| more.utf8) && str::from_utf8(name).is_ok()
    }

    fn aes(&self, at: u64) -> Option<u16> {
        self.more.get(&at)?.aes
    }

    fn read(file: &mut (impl Read + Seek), start: u64) -> Self {
        let mut index = Self::default();
        // Whatever cannot be read here fails in the library too.
        let _ = index.fill(file, start);
        index
    }

    /// The names decide in the library, which can also be in an additional field. So it is asked
    /// which entries it has.
    fn find_repeated<R: Read + Seek>(
        &mut self,
        file: &mut (impl Read + Seek),
        archive: &ZipArchive<R>,
    ) {
        if self.more.len() <= archive.len() {
            return;
        }
        let known = (0..archive.len()).filter_map(|number| archive.by_index_data(number).ok());
        let known: HashSet<u64> = known.map(|file| file.central_header_start()).collect();
        let places = self.more.keys().copied();
        let mut places: Vec<u64> = places.filter(|at| !known.contains(at)).collect();
        places.sort_unstable();
        let mut name = |at: u64| -> io::Result<Vec<u8>> {
            let mut head = [0; 46];
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut head)?;
            let mut name = vec![0; usize::from(u16::from_le_bytes([head[28], head[29]]))];
            file.read_exact(&mut name)?;
            Ok(name)
        };
        let names = places.into_iter().map(|at| name(at).unwrap_or_default());
        self.repeated = names.collect();
    }

    fn fill(&mut self, file: &mut (impl Read + Seek), mut at: u64) -> io::Result<()> {
        file.seek(SeekFrom::Start(at))?;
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
            let (_, rest) = data.split_at(name.into());
            let mut more = More::parse(&rest[..extra.into()]);
            more.utf8 = length(8) & 0x800 != 0;
            if length(8) & 1 != 0 {
                self.relabel(at, &head, rest, &more);
            }
            self.more.insert(at, more);
            at += (head.len() + data.len()) as u64;
        }
    }
}

impl Index {
    /// Notes what has to be different for an encrypted file.
    fn relabel(&mut self, at: u64, head: &[u8; 46], fields: &[u8], more: &More) {
        let name = usize::from(u16::from_le_bytes([head[28], head[29]]));
        let fields_at = head.len() + name;
        let (method_at, method) = match more.method_at {
            Some(place) => (fields_at + place, [fields[place], fields[place + 1]]),
            None => (10, [head[10], head[11]]),
        };
        // LZMA and XZ.
        if !matches!(u16::from_le_bytes(method), 14 | 95) {
            return;
        }
        let mut changes = Vec::new();
        let mut change = |place: usize, bytes: &[u8]| {
            let places = at + place as u64..;
            changes.extend(places.zip(bytes.iter().copied()));
        };
        change(method_at, &[0; 2]);
        match more.size_at {
            Some(place) if head[24..28] == [0xFF; 4] => {
                change(fields_at + place, &(1_u64 << 62).to_le_bytes());
            }
            _ => change(24, &(u32::MAX - 1).to_le_bytes()),
        }
        changes.sort_unstable();
        self.changes.append(&mut changes);
    }
}

impl More {
    /// Reads the additional fields of an entry: number, length, content.
    fn parse(mut fields: &[u8]) -> Self {
        let mut more = Self::default();
        let mut exact = None;
        let all = fields.len();
        while let [id, id2, length, length2, rest @ ..] = fields {
            let length = u16::from_le_bytes([*length, *length2]);
            let Some((field, next)) = rest.split_at_checked(length.into()) else {
                break;
            };
            let place = all - fields.len() + 4;
            match (u16::from_le_bytes([*id, *id2]), field) {
                (0x0001, _) if field.len() >= 8 => more.size_at = Some(place),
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
                // Version, `AE`, strength, method.
                (0x9901, [version, zero, _, _, _, _, _]) => {
                    more.aes = Some(u16::from_le_bytes([*version, *zero]));
                    more.method_at = Some(place + 5);
                }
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
