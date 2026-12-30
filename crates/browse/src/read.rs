//! Reads folders from the disk.

use crate::folder::Folder;
#[cfg(any(windows, test))]
use crate::folder::NO_FILE;
use gf_contracts::FileKind;
use gf_contracts::listing::EntryRow;
#[cfg(any(windows, test))]
use gf_contracts::listing::attributes;
use gf_runtime::CancelToken;
use std::collections::HashSet;
use std::io::{ErrorKind, Result};
use std::path::Path;

/// Takes an item and what the file system knows it by, or [`NO_FILE`].
type Found<'a> = dyn FnMut(&EntryRow<'_>, u64) + 'a;

/// Ends early, with what was read so far, when `cancel` is cancelled. Fails when the list
/// itself cannot be read to its end. `meanwhile` gets the items every now and then and can
/// take them away; the others are returned.
pub fn folder(
    path: &Path,
    cancel: &CancelToken,
    meanwhile: &mut dyn FnMut(&mut Folder),
) -> Result<Folder> {
    /// Items between two calls, a fraction of a millisecond.
    const SOME: usize = 256;
    let mut found = Folder::default();
    let mut count = 0_usize;
    each(path, cancel, &mut |row, file| {
        found.push(row, file);
        count += 1;
        if count.is_multiple_of(SOME) {
            meanwhile(&mut found);
        }
    })?;
    found.shrink();
    Ok(found)
}

/// Reads only these items. Those that do not exist are left out. Fails when the folder itself
/// cannot be reached.
pub fn items(path: &Path, names: &HashSet<Vec<u16>>, cancel: &CancelToken) -> Result<Folder> {
    let mut found = Folder::default();
    let mut known = HashSet::new();
    let mut missing = false;
    for name in names {
        if cancel.is_cancelled() {
            break;
        }
        let one = item(path, name, &mut |row, file| {
            // The same item can be asked for by two names.
            if known.insert(row.name.to_vec()) {
                found.push(row, file);
            }
        });
        match one {
            Err(error) if error.kind() == ErrorKind::NotFound => missing = true,
            other => other?,
        }
    }
    if missing && !std::fs::metadata(path)?.is_dir() {
        return Err(ErrorKind::NotADirectory.into());
    }
    Ok(found)
}

/// Whether Windows refuses the connection because of the user name, the password or the state of
/// the account.
pub fn is_login(error: i32) -> bool {
    const INVALID_PASSWORD: i32 = 86;
    const NOT_AUTHENTICATED: i32 = 1244;
    /// Unknown user or bad password, restrictions, hours, computer, password expired, disabled.
    const LOGON: std::ops::RangeInclusive<i32> = 1326..=1331;
    const PASSWORD_MUST_CHANGE: i32 = 1907;
    const ACCOUNT_LOCKED_OUT: i32 = 1909;
    const BAD_USERNAME: i32 = 2202;
    LOGON.contains(&error)
        || [
            INVALID_PASSWORD,
            NOT_AUTHENTICATED,
            PASSWORD_MUST_CHANGE,
            ACCOUNT_LOCKED_OUT,
            BAD_USERNAME,
        ]
        .contains(&error)
}

/// Tells folders apart, also when one has taken the place of another.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    volume: u64,
    file: u64,
}

/// A row that has only what follows from its name.
pub fn row(name: &[u16], folder: bool) -> EntryRow<'_> {
    let (extension_len, kind) = if folder {
        (0, FileKind::Folder)
    } else {
        extension(name)
    };
    EntryRow {
        name,
        extension_len,
        size: None,
        modified_ms: None,
        created_ms: None,
        attributes: 0,
        kind,
    }
}

/// Length of the extension with its dot, and what it says about the file. As in Windows, the
/// part after the last dot is none when it contains a space.
fn extension(name: &[u16]) -> (u16, FileKind) {
    let none = (0, FileKind::Other);
    let Some(dot) = name.iter().rposition(|&unit| unit == u16::from(b'.')) else {
        return none;
    };
    let extension = &name[dot + 1..];
    if dot == 0 || extension.is_empty() || extension.contains(&u16::from(b' ')) {
        return none;
    }
    let kind =
        String::from_utf16(extension).map_or(FileKind::Other, |text| FileKind::of_extension(&text));
    (extension.len() as u16 + 1, kind)
}

#[cfg(windows)]
use windows_impl::{each, item};
#[cfg(windows)]
pub use windows_impl::{identity, os_error};

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{FILETIME, HANDLE, WIN32_ERROR};
    use windows::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
        FIND_FIRST_EX_FLAGS, FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo, FindClose,
        FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, GetFileInformationByHandle,
        GetFileInformationByHandleEx, WIN32_FIND_DATAW,
    };
    use windows::core::PCWSTR;

    /// Bytes read at once; enough for about 500 items.
    const BUFFER: usize = 64 * 1024;

    /// Nothing when the path leads nowhere, also when the folder is being deleted.
    pub fn identity(path: &Path) -> Option<Identity> {
        let folder = std::fs::OpenOptions::new()
            .access_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(path)
            .ok()?;
        let mut found = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open, and the structure lives until the call returns.
        unsafe { GetFileInformationByHandle(HANDLE(folder.as_raw_handle()), &mut found) }.ok()?;
        Some(Identity {
            volume: found.dwVolumeSerialNumber.into(),
            file: u64::from(found.nFileIndexHigh) << 32 | u64::from(found.nFileIndexLow),
        })
    }

    pub fn each(path: &Path, cancel: &CancelToken, found: &mut Found<'_>) -> Result<()> {
        // Lets others rename and delete the folder meanwhile, like every folder that
        // `OpenOptions` opens.
        let handle = std::fs::OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(path)?;
        let mut buffer = vec![0_u64; BUFFER / 8];
        let mut class = FileIdBothDirectoryRestartInfo;
        while !cancel.is_cancelled() {
            // SAFETY: the handle is open, and the buffer is as long as said and aligned for
            // the structures that are written to it.
            let read = unsafe {
                GetFileInformationByHandleEx(
                    HANDLE(handle.as_raw_handle()),
                    class,
                    buffer.as_mut_ptr().cast(),
                    BUFFER as u32,
                )
            };
            if let Err(error) = read {
                let error = os_error(&error);
                let first = class == FileIdBothDirectoryRestartInfo;
                return match super::meaning(error.raw_os_error(), first) {
                    Meaning::End => Ok(()),
                    Meaning::Unknown => one_by_one(path, cancel, found),
                    Meaning::Failed => Err(error),
                };
            }
            class = FileIdBothDirectoryInfo;
            // SAFETY: plain numbers, all of them initialised.
            let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), BUFFER) };
            super::records(bytes, found);
        }
        Ok(())
    }

    pub fn item(path: &Path, name: &[u16], found: &mut Found<'_>) -> Result<()> {
        use std::os::windows::ffi::OsStrExt;
        // A name from a report has none of these; with one, other items would be found.
        if name
            .iter()
            .any(|&unit| unit == 0 || unit == u16::from(b'*') || unit == u16::from(b'?'))
        {
            return Err(ErrorKind::NotFound.into());
        }
        let folder: Vec<u16> = path.as_os_str().encode_wide().collect();
        let mut path = super::verbatim(&folder, name);
        path.push(0);
        let mut data = WIN32_FIND_DATAW::default();
        // This way the item itself is not opened, and it has the name that the folder shows.
        // SAFETY: the path ends with a zero, and `data` is the structure for this level.
        let search = unsafe {
            FindFirstFileExW(
                PCWSTR(path.as_ptr()),
                FindExInfoBasic,
                (&raw mut data).cast(),
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_FLAGS(0),
            )
        };
        let search = search.map_err(|error| os_error(&error))?;
        // SAFETY: the handle is open and not used again.
        let _ = unsafe { FindClose(search) };
        let u64_of = |high: u32, low: u32| u64::from(high) << 32 | u64::from(low);
        let time = |time: FILETIME| u64_of(time.dwHighDateTime, time.dwLowDateTime);
        let end = data.cFileName.iter().position(|&unit| unit == 0);
        let name = &data.cFileName[..end.unwrap_or(data.cFileName.len())];
        found(
            &super::Record {
                created: time(data.ftCreationTime),
                modified: time(data.ftLastWriteTime),
                size: u64_of(data.nFileSizeHigh, data.nFileSizeLow),
                attributes: data.dwFileAttributes,
                tag: data.dwReserved0,
            }
            .row(name),
            NO_FILE,
        );
        Ok(())
    }

    pub fn os_error(error: &windows::core::Error) -> std::io::Error {
        let code = WIN32_ERROR::from_error(error).map_or(error.code().0, |e| e.0 as i32);
        std::io::Error::from_raw_os_error(code)
    }

    pub fn one_by_one(path: &Path, cancel: &CancelToken, found: &mut Found<'_>) -> Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use std::os::windows::fs::MetadataExt;
        for item in std::fs::read_dir(path)?.take_while(|_| !cancel.is_cancelled()) {
            let item = item?;
            // An item that disappears while it is read is left out.
            let Ok(metadata) = item.metadata() else {
                continue;
            };
            let name: Vec<u16> = item.file_name().encode_wide().collect();
            found(
                &super::Record {
                    created: metadata.creation_time(),
                    modified: metadata.last_write_time(),
                    size: metadata.file_size(),
                    attributes: metadata.file_attributes(),
                    // The tag is not at hand; `is_symlink` knows the ones that are links.
                    tag: if metadata.is_symlink() {
                        super::NAME_SURROGATE
                    } else {
                        0
                    },
                }
                .row(&name),
                NO_FILE,
            );
        }
        Ok(())
    }
}

/// What it means when Windows returns an error instead of items.
#[cfg(any(windows, test))]
#[derive(Debug, PartialEq)]
enum Meaning {
    /// There are no more.
    End,
    /// The file system does not know this way of reading, for example on some network drives.
    Unknown,
    Failed,
}

/// `first` when nothing was read before. The folder itself has been opened by then.
#[cfg(any(windows, test))]
fn meaning(error: Option<i32>, first: bool) -> Meaning {
    const INVALID_FUNCTION: i32 = 1;
    const FILE_NOT_FOUND: i32 = 2;
    const NO_MORE_FILES: i32 = 18;
    const BAD_LENGTH: i32 = 24;
    const NOT_SUPPORTED: i32 = 50;
    const INVALID_PARAMETER: i32 = 87;
    const INVALID_LEVEL: i32 = 124;
    match error {
        Some(NO_MORE_FILES) => Meaning::End,
        // The root of an empty drive. All other folders have at least `.` and `..`.
        Some(FILE_NOT_FOUND) if first => Meaning::End,
        Some(INVALID_FUNCTION | BAD_LENGTH | NOT_SUPPORTED | INVALID_PARAMETER | INVALID_LEVEL)
            if first =>
        {
            Meaning::Unknown
        }
        _ => Meaning::Failed,
    }
}

/// The path in the form that is not limited to 260 characters and in which every name is taken
/// as it is. It has to be absolute.
#[cfg(any(windows, test))]
fn verbatim(path: &[u16], name: &[u16]) -> Vec<u16> {
    const SEPARATOR: u16 = b'\\' as u16;
    let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
    let (start, rest) = if path.starts_with(&units(r"\\?\")) || path.starts_with(&units(r"\\.\")) {
        ("", path)
    } else if let Some(share) = path.strip_prefix(&[SEPARATOR, SEPARATOR]) {
        (r"\\?\UNC\", share)
    } else {
        (r"\\?\", path)
    };
    let mut whole = units(start);
    whole.extend_from_slice(rest);
    if whole.last() != Some(&SEPARATOR) {
        whole.push(SEPARATOR);
    }
    whole.extend_from_slice(name);
    whole
}

/// What Windows stores about an item.
#[cfg(any(windows, test))]
#[derive(Default)]
struct Record {
    /// 100 nanoseconds since 1601.
    created: u64,
    modified: u64,
    size: u64,
    attributes: u32,
    /// Kind of reparse point, when it is one.
    tag: u32,
}

/// Bit of the tags that stand for another file or folder: links and junctions, but not files
/// in the cloud, which are reparse points as well.
#[cfg(any(windows, test))]
const NAME_SURROGATE: u32 = 0x2000_0000;

#[cfg(any(windows, test))]
impl Record {
    fn row<'a>(&self, name: &'a [u16]) -> EntryRow<'a> {
        const DIRECTORY: u32 = 0x10;
        const REPARSE_POINT: u32 = 0x400;
        // Windows numbers of the attributes, beside ours.
        const MAP: [(u32, u32); 7] = [
            (0x1, attributes::READ_ONLY),
            (0x2, attributes::HIDDEN),
            (0x4, attributes::SYSTEM),
            (0x800, attributes::COMPRESSED),
            (0x4000, attributes::ENCRYPTED),
            (0x8_0000, attributes::ALWAYS_KEEP),
            (0x40_0000, attributes::CLOUD_ONLY),
        ];
        // Links and junctions to folders are folders too.
        let folder = self.attributes & DIRECTORY != 0;
        let link = self.attributes & REPARSE_POINT != 0 && self.tag & NAME_SURROGATE != 0;
        let mut row = row(name, folder);
        row.size = (!folder && !link).then_some(self.size);
        row.modified_ms = milliseconds(self.modified);
        row.created_ms = milliseconds(self.created);
        row.attributes = MAP
            .iter()
            .filter(|(windows, _)| self.attributes & windows != 0)
            .fold(if link { attributes::LINK } else { 0 }, |all, (_, ours)| {
                all | ours
            });
        row
    }
}

#[cfg(any(windows, test))]
fn milliseconds(filetime: u64) -> Option<i64> {
    const UNIX_EPOCH: i64 = 11_644_473_600_000;
    let time = i64::try_from(filetime / 10_000).ok()?;
    (filetime != 0).then_some(time - UNIX_EPOCH)
}

/// Reads a chain of `FILE_ID_BOTH_DIR_INFO`.
#[cfg(any(windows, test))]
fn records(buffer: &[u8], found: &mut Found<'_>) {
    const NAME: usize = 104;
    let mut name: Vec<u16> = vec![];
    let mut rest = buffer;
    while rest.len() >= NAME {
        let u32_at = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| rest[at + i]));
        let u64_at = |at: usize| u64::from(u32_at(at)) | u64::from(u32_at(at + 4)) << 32;
        let record = Record {
            created: u64_at(8),
            modified: u64_at(24),
            size: u64_at(40),
            attributes: u32_at(56),
            // The field for extended attributes holds the tag of a reparse point.
            tag: u32_at(64),
        };
        let end = NAME + u32_at(60) as usize;
        name.clear();
        let (units, _) = rest.get(NAME..end).unwrap_or(&[]).as_chunks::<2>();
        name.extend(units.iter().map(|unit| u16::from_le_bytes(*unit)));
        // Some file systems have no such numbers.
        let file = Some(u64_at(96)).filter(|&file| file != u64::MAX);
        let dots = name.len() <= 2 && name.iter().all(|&unit| unit == u16::from(b'.'));
        if !dots {
            found(&record.row(&name), file.unwrap_or(NO_FILE));
        }
        rest = match u32_at(0) as usize {
            0 => &[],
            next => rest.get(next..).unwrap_or(&[]),
        };
    }
}

/// Only for development and tests, where reading does not have to be exact.
#[cfg(not(windows))]
fn each(path: &Path, cancel: &CancelToken, found: &mut Found<'_>) -> Result<()> {
    let items = std::fs::read_dir(path)?.take_while(|_| !cancel.is_cancelled());
    collect(items, |item| other::row_of(item, found))
}

/// Nothing when the path leads nowhere.
#[cfg(unix)]
pub fn identity(path: &Path) -> Option<Identity> {
    use std::os::unix::fs::MetadataExt;
    let found = std::fs::metadata(path).ok()?;
    Some(Identity {
        volume: found.dev(),
        file: found.ino(),
    })
}

/// Reads one item.
#[cfg(not(windows))]
fn item(path: &Path, name: &[u16], found: &mut Found<'_>) -> Result<()> {
    let name = crate::folder::os_string(name);
    let path = path.join(&name);
    other::row(&path, &name, &path.symlink_metadata()?, found);
    Ok(())
}

/// An item that disappears while it is read is left out by `entry`.
#[cfg(any(not(windows), test))]
fn collect<T>(items: impl Iterator<Item = Result<T>>, mut entry: impl FnMut(&T)) -> Result<()> {
    for item in items {
        entry(&item?);
    }
    Ok(())
}

#[cfg(not(windows))]
mod other {
    use super::*;
    use gf_contracts::listing::attributes;
    use std::time::{SystemTime, UNIX_EPOCH};

    pub fn row_of(item: &std::fs::DirEntry, found: &mut Found<'_>) {
        if let Ok(metadata) = item.metadata() {
            self::row(&item.path(), &item.file_name(), &metadata, found);
        }
    }

    pub fn row(
        path: &Path,
        name: &std::ffi::OsStr,
        metadata: &std::fs::Metadata,
        found: &mut Found<'_>,
    ) {
        let text = name.to_string_lossy();
        let name: Vec<u16> = text.encode_utf16().collect();
        let file = std::os::unix::fs::MetadataExt::ino(metadata);
        let link = metadata.is_symlink();
        let folder = metadata.is_dir() || link && std::fs::metadata(path).is_ok_and(|m| m.is_dir());
        let mut row = super::row(&name, folder);
        row.size = metadata.is_file().then_some(metadata.len());
        row.modified_ms = metadata.modified().ok().and_then(milliseconds);
        row.created_ms = metadata.created().ok().and_then(milliseconds);
        for (attribute, set) in [
            (attributes::LINK, link),
            (attributes::READ_ONLY, metadata.permissions().readonly()),
            (attributes::HIDDEN, text.starts_with('.')),
        ] {
            row.attributes |= if set { attribute } else { 0 };
        }
        found(&row, file);
    }

    fn milliseconds(time: SystemTime) -> Option<i64> {
        match time.duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_millis()).ok(),
            Err(before) => i64::try_from(before.duration().as_millis())
                .ok()
                .map(|ms| -ms),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::new_folder;

    fn rows(folder: &Folder) -> Vec<EntryRow<'_>> {
        folder.entries().map(|entry| folder.row(entry)).collect()
    }

    #[test]
    fn errors_of_windows_are_told_apart() {
        for (error, first, later) in [
            // Without any item, as in the root of an empty drive, and after the last one.
            (2, Meaning::End, Meaning::Failed),
            (18, Meaning::End, Meaning::End),
            (1, Meaning::Unknown, Meaning::Failed),
            (24, Meaning::Unknown, Meaning::Failed),
            (50, Meaning::Unknown, Meaning::Failed),
            (87, Meaning::Unknown, Meaning::Failed),
            (124, Meaning::Unknown, Meaning::Failed),
            // No access, and a network that is gone.
            (5, Meaning::Failed, Meaning::Failed),
            (64, Meaning::Failed, Meaning::Failed),
        ] {
            assert_eq!(meaning(Some(error), true), first, "{error}");
            assert_eq!(meaning(Some(error), false), later, "{error}");
        }
        assert_eq!(meaning(None, true), Meaning::Failed);
    }

    #[test]
    fn a_reading_that_breaks_off_is_an_error() {
        let mut found = 0;
        assert!(collect([Ok(1), Ok(2)].into_iter(), |_| found += 1).is_ok());
        assert_eq!(found, 2);
        let broken = [Ok(1), Err(std::io::ErrorKind::NetworkDown.into())];
        assert!(collect(broken.into_iter(), |_| ()).is_err());
    }

    #[test]
    fn the_extension_ends_the_name_and_decides_the_kind() {
        for (name, len, kind) in [
            ("画册 V3.PDF", 4, FileKind::Pdf),
            ("a.tar.gz", 3, FileKind::Archive),
            (".gitignore", 0, FileKind::Other),
            ("a.", 0, FileKind::Other),
            ("1. 说明 文件", 0, FileKind::Other),
            ("a.样片", 3, FileKind::Other),
            ("README", 0, FileKind::Other),
        ] {
            let units: Vec<u16> = name.encode_utf16().collect();
            let row = row(&units, false);
            assert_eq!((row.extension_len, row.kind), (len, kind), "{name}");
        }
        let folder: Vec<u16> = "a.pdf".encode_utf16().collect();
        assert_eq!(row(&folder, true).extension_len, 0);
    }

    #[test]
    fn single_items_are_looked_up_beside_the_limits_of_ordinary_paths() {
        for (folder, name, expected) in [
            (r"C:\", "a", r"\\?\C:\a"),
            (r"D:\文件", "b.", r"\\?\D:\文件\b."),
            (r"\\nas\share", "a", r"\\?\UNC\nas\share\a"),
            (r"\\?\C:\x", "a", r"\\?\C:\x\a"),
        ] {
            let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
            let path = verbatim(&units(folder), &units(name));
            assert_eq!(String::from_utf16(&path).unwrap(), expected);
        }
    }

    #[test]
    fn looking_at_single_items_tells_missing_ones_from_a_missing_folder() {
        let path = new_folder("items");
        std::fs::create_dir(path.join("样片")).unwrap();
        std::fs::write(path.join("a.txt"), "123").unwrap();
        let names = ["样片", "a.txt", "missing"].map(|n| n.encode_utf16().collect());
        let names: HashSet<Vec<u16>> = names.into();
        let cancel = CancelToken::new();
        let some = items(&path, &names, &cancel).unwrap();
        let all = folder(&path, &cancel, &mut |_| ()).unwrap();
        std::fs::remove_dir_all(&path).unwrap();
        // Both ways of reading say the same.
        assert_eq!((some.len(), all.len()), (2, 2));
        for row in rows(&some) {
            assert!(rows(&all).contains(&row));
        }
        let error = items(&path, &names, &cancel).map(|_| ()).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
    }

    fn record(next: usize, name: &[u16], attributes: u32, tag: u32) -> Vec<u8> {
        let mut bytes = vec![0; 104];
        let time: u64 = 133_801_632_000_000_000;
        bytes[..4].copy_from_slice(&(next as u32).to_le_bytes());
        bytes[8..16].copy_from_slice(&time.to_le_bytes());
        bytes[24..32].copy_from_slice(&(time + 15_000).to_le_bytes());
        bytes[40..48].copy_from_slice(&(5_u64 << 32).to_le_bytes());
        bytes[56..60].copy_from_slice(&attributes.to_le_bytes());
        bytes[60..64].copy_from_slice(&(name.len() as u32 * 2).to_le_bytes());
        bytes[64..68].copy_from_slice(&tag.to_le_bytes());
        bytes[96..104].copy_from_slice(&7_u64.to_le_bytes());
        bytes.extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
        bytes.resize(bytes.len().max(next), 0);
        bytes
    }

    #[test]
    fn records_of_windows_become_rows() {
        const LINK: u32 = 0xA000_000C;
        const ONEDRIVE: u32 = 0x9000_701A;
        let unpaired = [0x61, 0xD83D];
        let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
        let mut buffer = vec![];
        for (name, attributes, tag) in [
            (&units(".")[..], 0x10, 0),
            (&units("..")[..], 0x10, 0),
            (&unpaired[..], 0x1 | 0x2 | 0x4 | 0x800 | 0x4000, 0),
            (&units("链接")[..], 0x400 | 0x10, LINK),
            (&units("云端.jpg")[..], 0x400 | 0x40_0000, ONEDRIVE),
        ] {
            buffer.extend(record(128, name, attributes, tag));
        }
        // On a file system that does not number its files.
        buffer[4 * 128 + 96..][..8].fill(0xFF);
        buffer.extend(record(0, &units("保留"), 0x8_0000, 0));
        // Left over from an earlier reading.
        buffer.extend(record(0, &units("old"), 0, 0));

        let mut found = Folder::default();
        let mut files = vec![];
        records(&buffer, &mut |row, file| {
            found.push(row, file);
            files.push(file);
        });
        assert_eq!(files, [7, 7, NO_FILE, 7]);
        let rows = rows(&found);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].name, unpaired);
        let marks = attributes::READ_ONLY
            | attributes::HIDDEN
            | attributes::SYSTEM
            | attributes::COMPRESSED
            | attributes::ENCRYPTED;
        assert_eq!(rows[0].attributes, marks);
        assert_eq!(rows[0].size, Some(5 << 32));
        assert_eq!(rows[0].created_ms, Some(1_735_689_600_000));
        assert_eq!(rows[0].modified_ms, Some(1_735_689_600_001));
        assert_eq!((rows[1].kind, rows[1].size), (FileKind::Folder, None));
        assert_eq!(rows[1].attributes, attributes::LINK);
        assert_eq!(rows[2].kind, FileKind::Image);
        assert_eq!(rows[2].attributes, attributes::CLOUD_ONLY);
        assert_eq!(rows[3].attributes, attributes::ALWAYS_KEEP);
    }

    /// Kind and attributes of the item with this name.
    #[cfg(windows)]
    fn found(read: &Folder, name: &str) -> (FileKind, u32) {
        let rows = rows(read);
        let mut rows = rows.iter();
        let row = rows.find(|row| row.name.iter().copied().eq(name.encode_utf16()));
        row.map(|row| (row.kind, row.attributes)).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn windows_attributes_are_recognised() {
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
            FILE_ATTRIBUTE_SYSTEM, SetFileAttributesW,
        };
        use windows::core::HSTRING;
        let path = new_folder("attributes");
        std::fs::create_dir_all(path.join("folder")).unwrap();
        for name in ["plain.txt", "marked.txt"] {
            std::fs::write(path.join(name), "").unwrap();
        }
        let marked = HSTRING::from(path.join("marked.txt").as_os_str());
        let all = FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
        // SAFETY: the path ends with a zero.
        unsafe { SetFileAttributesW(&marked, all) }.unwrap();
        let read = folder(&path, &CancelToken::new(), &mut |_| ()).unwrap();
        // Before the checks, so that a failure leaves nothing that is hard to delete.
        // SAFETY: as above.
        unsafe { SetFileAttributesW(&marked, FILE_ATTRIBUTE_NORMAL) }.unwrap();
        std::fs::remove_dir_all(&path).unwrap();

        let all = attributes::READ_ONLY | attributes::HIDDEN | attributes::SYSTEM;
        assert_eq!(found(&read, "plain.txt"), (FileKind::Text, 0));
        assert_eq!(found(&read, "marked.txt"), (FileKind::Text, all));
        assert_eq!(found(&read, "folder"), (FileKind::Folder, 0));
    }

    /// Makes `link` a junction to `target`. Unlike symbolic links, that needs no special rights.
    #[cfg(windows)]
    fn make_junction(link: &Path, target: &Path) {
        use std::os::windows::ffi::OsStrExt;
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        use windows::Win32::System::IO::DeviceIoControl;
        use windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
        const MOUNT_POINT: u32 = 0xA000_0003;
        std::fs::create_dir(link).unwrap();
        let handle = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(link)
            .unwrap();
        // `REPARSE_DATA_BUFFER`: tag, length of what follows the first eight bytes, places and
        // lengths of the target and of the text to show, then both, each with a zero.
        let shown: Vec<u16> = target.as_os_str().encode_wide().collect();
        let real: Vec<u16> = r"\??\"
            .encode_utf16()
            .chain(shown.iter().copied())
            .collect();
        let [real_len, shown_len] = [&real, &shown].map(|text| text.len() as u16 * 2);
        let mut data: Vec<u16> = vec![MOUNT_POINT as u16, (MOUNT_POINT >> 16) as u16];
        data.extend([8 + real_len + 2 + shown_len + 2, 0]);
        data.extend([0, real_len, real_len + 2, shown_len]);
        data.extend(real.iter().chain(&[0]).chain(&shown).chain(&[0]));
        let mut written = 0;
        // SAFETY: the handle is open, and the data is as long as said.
        let made = unsafe {
            DeviceIoControl(
                HANDLE(handle.as_raw_handle()),
                FSCTL_SET_REPARSE_POINT,
                Some(data.as_ptr().cast()),
                data.len() as u32 * 2,
                None,
                0,
                Some(&mut written),
                None,
            )
        };
        made.unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_links_are_recognised() {
        let path = new_folder("junction");
        std::fs::create_dir_all(path.join("target")).unwrap();
        std::fs::write(path.join("target").join("inside.txt"), "").unwrap();
        make_junction(&path.join("junction"), &path.join("target"));
        let read = folder(&path, &CancelToken::new(), &mut |_| ()).unwrap();
        // It leads to the target, so the test has made a real one.
        let behind = folder(&path.join("junction"), &CancelToken::new(), &mut |_| ()).unwrap();
        std::fs::remove_dir(path.join("junction")).unwrap();
        std::fs::remove_dir_all(&path).unwrap();
        assert_eq!(found(&behind, "inside.txt"), (FileKind::Text, 0));
        assert_eq!(found(&read, "target"), (FileKind::Folder, 0));
        assert_eq!(
            found(&read, "junction"),
            (FileKind::Folder, attributes::LINK)
        );
    }

    /// More than one buffer, and a path beyond 260 characters.
    #[cfg(windows)]
    #[test]
    fn windows_folders_are_read_completely() {
        let root = new_folder("long");
        let path = (root.join("长".repeat(70))).join("路".repeat(70));
        let path = path.join("径".repeat(70)).join("名".repeat(70));
        std::fs::create_dir_all(&path).unwrap();
        for i in 0..2000 {
            std::fs::write(path.join(format!("文件 {i}.txt")), "12").unwrap();
        }
        let by_system = std::fs::read_dir(&path).unwrap();
        let mut expected: Vec<_> = by_system.map(|item| item.unwrap().file_name()).collect();
        let read = folder(&path, &CancelToken::new(), &mut |_| ());
        let mut other = Folder::default();
        let slow = windows_impl::one_by_one(&path, &CancelToken::new(), &mut |row, file| {
            other.push(row, file);
        });
        let file = folder(&path.join("文件 1.txt"), &CancelToken::new(), &mut |_| ());
        std::fs::remove_dir_all(&root).unwrap();
        let read = read.unwrap();
        slow.unwrap();
        assert!(file.is_err());
        let mut names: Vec<_> = (0..2000).map(|entry| read.name(entry).unwrap()).collect();
        names.sort();
        expected.sort();
        assert_eq!(names, expected);
        assert!(read.rows(0..2000) == other.rows(0..2000));
    }

    /// Windows allows names that are not Unicode.
    #[cfg(windows)]
    #[test]
    fn windows_names_that_are_not_text_are_read_exactly() {
        let path = new_folder("odd");
        let odd = crate::folder::os_string(&[0x61, 0xD83D]);
        std::fs::write(path.join(&odd), "").unwrap();
        let read = folder(&path, &CancelToken::new(), &mut |_| ());
        std::fs::remove_dir_all(&path).unwrap();
        let read = read.unwrap();
        assert_eq!((read.entries(), read.name(0)), (0..1, Some(odd)));
    }

    /// A folder that is deleted while others still have it open stays until they close it, and
    /// must not look like an empty one.
    #[cfg(windows)]
    #[test]
    fn a_folder_that_is_being_deleted_cannot_be_read() {
        use std::os::windows::fs::OpenOptionsExt;
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::{
            DELETE, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FileDispositionInfo,
            SetFileInformationByHandle,
        };
        let path = new_folder("pending");
        let open = |access| {
            let mut options = std::fs::OpenOptions::new();
            options.access_mode(access);
            options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0);
            options.open(&path).unwrap()
        };
        let others = open(0);
        let deleting = open(DELETE.0);
        let delete = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: the handle is open, and the structure is the one for this kind of information.
        let done = unsafe {
            SetFileInformationByHandle(
                HANDLE(deleting.as_raw_handle()),
                FileDispositionInfo,
                (&raw const delete).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        };
        done.unwrap();
        drop(deleting);
        let cancel = CancelToken::new();
        let names = [vec![0x61]].into();
        let whole = folder(&path, &cancel, &mut |_| ()).is_err();
        let one = items(&path, &names, &cancel).is_err();
        let identity = identity(&path).is_none();
        drop(others);
        assert_eq!([whole, one, identity], [true; 3]);
        assert!(!path.exists());
    }
}
