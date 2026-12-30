//! Recognises a file under another name.

use crate::paths;
use gf_contracts::path_text;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Serial number of the volume, and number of the file on it.
pub type FileNumber = (i64, Vec<u8>);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Identity {
    /// Where the file system has numbers that stay.
    pub file: Option<FileNumber>,
    /// Nanoseconds since 1970. Files that are written one after another can have the same
    /// millisecond.
    pub created_ns: Option<i64>,
    /// `None` until somebody has looked.
    pub folder: Option<bool>,
}

/// Where a file is that is not where it was.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    At(String),
    /// In the recycle bin.
    Recycled,
    /// Deleted, on another volume, or on one that cannot find files by their number.
    Nowhere,
    /// It exists, but Windows does not say where.
    Somewhere,
}

impl Identity {
    /// Of the item itself, not of what a link leads to. Reads no contents, so files in the
    /// cloud stay there.
    pub fn of(path: &Path) -> std::io::Result<Self> {
        #[cfg(test)]
        pretend::look(path)?;
        let (file, metadata) = system::open(path)?;
        let created = metadata.created().ok();
        #[cfg(test)]
        let created = pretend::created(path).or(created);
        Ok(Self {
            file,
            created_ns: created
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|time| i64::try_from(time.as_nanos()).ok()),
            folder: Some(system::is_folder(path, &metadata)),
        })
    }

    pub fn volume(&self) -> Option<i64> {
        self.file.as_ref().map(|(volume, _)| *volume)
    }

    pub fn has_number_of(&self, other: &Self) -> bool {
        self.file.is_some() && self.file == other.file
    }

    /// Windows gives a file that gets a name shortly after it became free the date of the one
    /// that had it.
    pub fn has_date_of(&self, other: &Self) -> bool {
        self.created_ns.is_some() && self.created_ns == other.created_ns
    }

    /// Whether nothing tells them apart. A file can turn out to be a folder.
    pub fn is_like(&self, other: &Self) -> bool {
        self.file == other.file && self.created_ns == other.created_ns
    }

    /// Whether `now`, which is there now, is this very file.
    pub fn is_certainly(&self, now: &Self, path: &Path) -> bool {
        self.has_number_of(now) && (self.has_date_of(now) || numbers_stay(path))
    }

    /// Where the file is now. `old` tells the drive.
    pub fn find(&self, old: &Path) -> Found {
        let Some((volume, number)) = &self.file else {
            return Found::Nowhere;
        };
        let path = match system::find(old, *volume, number) {
            Ok(Some(path)) => path,
            Ok(None) => return Found::Nowhere,
            Err(_) => return Found::Somewhere,
        };
        #[cfg(test)]
        if pretend::is_of_another_test(old, &path) {
            return Found::Nowhere;
        }
        let is_in = |folder: &str| path.iter().any(|part| part.eq_ignore_ascii_case(folder));
        // Deleted, but another application still has it open.
        if is_in("$Extend") {
            return Found::Nowhere;
        }
        let is_recycled = is_in("$RECYCLE.BIN");
        let Ok(now) = Self::of(&path) else {
            return if is_recycled {
                Found::Recycled
            } else {
                Found::Somewhere
            };
        };
        // Without a date, the number has to do.
        let same = self.is_certainly(&now, &path);
        if !same && !(self.created_ns.is_none() && self.has_number_of(&now)) {
            return Found::Nowhere;
        }
        if is_recycled {
            return Found::Recycled;
        }
        Found::At(same_way(old, &path_text(path)))
    }
}

/// Windows tells where a file really is. Users who got to `old` through a link, a drive letter
/// for a folder or a short name go on using that, as far as it leads to the new place.
fn same_way(old: &Path, found: &str) -> String {
    let key = paths::key(found);
    let same = old.ancestors().skip(1).find_map(|folder| {
        let place = paths::key(&path_text(system::place(folder).ok()?));
        paths::is_within(&key, &place).then(|| paths::moved(found, &place, &path_text(folder)))
    });
    same.unwrap_or_else(|| found.to_owned())
}

/// Whether the number of a deleted file is never given to a new one.
pub fn numbers_stay(path: &Path) -> bool {
    #[cfg(test)]
    if let Some(stay) = pretend::numbers_stay(path) {
        return stay;
    }
    system::numbers_stay(path)
}

/// The volume on which a file of this name would be, `None` when nothing of its path is there.
/// The number is missing where files have none.
pub fn volume_around(path: &Path) -> Option<Option<i64>> {
    for folder in path.ancestors().skip(1) {
        match system::volume(folder) {
            Ok(volume) => return Some(volume),
            Err(error) if is_absent(&error) => {}
            Err(_) => return None,
        }
    }
    None
}

/// Whether the error says that there is no such file.
pub fn is_absent(error: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// Whether files can be looked at without being asked to: not on the network, where every
/// question may take seconds, and not on a drive that is not connected.
pub fn is_local(path: &Path) -> bool {
    system::root(path).is_some_and(|root| system::is_local(&root))
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::fs::{File, Metadata, OpenOptions};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::path::{Component, Prefix};
    use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, HANDLE};
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE};
    use windows::core::PCWSTR;

    /// Opens folders too, and links instead of their targets.
    const FLAGS: FILE_FLAGS_AND_ATTRIBUTES =
        FILE_FLAGS_AND_ATTRIBUTES(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0);

    fn handle(path: &Path) -> std::io::Result<File> {
        // The share mode of the standard library keeps nobody else from using the file.
        OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES.0)
            .custom_flags(FLAGS.0)
            .open(path)
    }

    fn number(file: &File) -> Option<FileNumber> {
        let mut info = FILE_ID_INFO::default();
        // SAFETY: the handle is open and `info` has the size that is given.
        unsafe {
            GetFileInformationByHandleEx(
                HANDLE(file.as_raw_handle()),
                FileIdInfo,
                (&raw mut info).cast(),
                size_of::<FILE_ID_INFO>() as u32,
            )
        }
        .ok()?;
        Some((
            info.VolumeSerialNumber.cast_signed(),
            info.FileId.Identifier.to_vec(),
        ))
    }

    pub fn open(path: &Path) -> std::io::Result<(Option<FileNumber>, Metadata)> {
        let file = handle(path)?;
        Ok((number(&file), file.metadata()?))
    }

    /// Also a link to a folder, which is none for the standard library.
    pub fn is_folder(_path: &Path, metadata: &Metadata) -> bool {
        metadata.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0
    }

    /// Leads through links, to the volume where the contents are.
    fn folder(path: &Path) -> std::io::Result<File> {
        OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(path)
    }

    pub fn volume(path: &Path) -> std::io::Result<Option<i64>> {
        Ok(number(&folder(path)?).map(|(volume, _)| volume))
    }

    /// Others, such as those of FAT, tell the place in the folder.
    pub fn numbers_stay(path: &Path) -> bool {
        let Ok(file) = handle(path) else {
            return false;
        };
        let mut name = [0; 16];
        // SAFETY: the handle is open; the function writes at most the length of `name`.
        let known = unsafe {
            GetVolumeInformationByHandleW(
                HANDLE(file.as_raw_handle()),
                None,
                None,
                None,
                None,
                Some(&mut name),
            )
        };
        let name = String::from_utf16_lossy(&name);
        known.is_ok() && matches!(name.trim_end_matches('\0'), "NTFS" | "ReFS")
    }

    /// `None` when there is no such file, an error when nothing can be said.
    pub fn find(old: &Path, volume: i64, number_: &[u8]) -> std::io::Result<Option<PathBuf>> {
        // Any file of the volume tells Windows where to look. It is not always the volume of the
        // drive, because folders can lead to others, and another drive can have the letter by now.
        let root = root(old);
        let is_there = |file: &File| number(file).is_some_and(|(there, _)| there == volume);
        let near = root
            .iter()
            .map(PathBuf::as_path)
            .chain(old.ancestors().skip(1))
            .find_map(|path| folder(path).ok().filter(is_there));
        let (Some(near), Ok(identifier)) = (near, number_.try_into()) else {
            return Ok(None);
        };
        let id = FILE_ID_DESCRIPTOR {
            dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: ExtendedFileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 {
                ExtendedFileId: FILE_ID_128 {
                    Identifier: identifier,
                },
            },
        };
        // SAFETY: `near` is open and `id` is complete.
        let found = unsafe {
            OpenFileById(
                HANDLE(near.as_raw_handle()),
                &id,
                FILE_READ_ATTRIBUTES.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                FLAGS,
            )
        };
        let found = match found {
            Ok(found) => found,
            Err(error) => {
                // Only these mean that the file exists.
                let kept = [ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION].map(|e| e.to_hresult());
                let kept = kept.contains(&error.code());
                return if kept { Err(error.into()) } else { Ok(None) };
            }
        };
        // SAFETY: the new handle belongs to the file alone.
        let file = unsafe { File::from_raw_handle(found.0) };
        final_path(&file).map(Some)
    }

    /// Where a folder really is.
    pub fn place(path: &Path) -> std::io::Result<PathBuf> {
        final_path(&folder(path)?)
    }

    fn final_path(file: &File) -> std::io::Result<PathBuf> {
        let mut text = vec![0; 1024];
        loop {
            // SAFETY: `file` is open; the function writes at most the length of `text`.
            let length = unsafe {
                GetFinalPathNameByHandleW(
                    HANDLE(file.as_raw_handle()),
                    &mut text,
                    GETFINALPATHNAMEBYHANDLE_FLAGS(0),
                )
            } as usize;
            if length == 0 {
                return Err(std::io::Error::last_os_error());
            }
            if length <= text.len() {
                // Always a local drive, written as `\\?\D:\…`.
                let prefix = r"\\?\".encode_utf16();
                let start = if text.iter().copied().take(4).eq(prefix) {
                    4
                } else {
                    0
                };
                return Ok(std::ffi::OsString::from_wide(&text[start..length]).into());
            }
            text.resize(length, 0);
        }
    }

    pub fn root(path: &Path) -> Option<PathBuf> {
        match path.components().next()? {
            // Everything else is on the network.
            Component::Prefix(prefix)
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) =>
            {
                let mut root = prefix.as_os_str().to_owned();
                root.push("\\");
                Some(root.into())
            }
            _ => None,
        }
    }

    pub fn is_local(root: &Path) -> bool {
        let mut text: Vec<u16> = root.as_os_str().encode_wide().collect();
        text.push(0);
        // SAFETY: `text` ends with a zero.
        let kind = unsafe { GetDriveTypeW(PCWSTR(text.as_ptr())) };
        match kind {
            DRIVE_FIXED | DRIVE_RAMDISK => root.exists(),
            // A card reader without a card answers at once.
            DRIVE_REMOVABLE => root.exists(),
            _ => false,
        }
    }
}

/// Enough to run the tests of this module on other systems.
#[cfg(not(windows))]
mod system {
    use super::*;
    use std::fs::Metadata;
    use std::os::unix::fs::MetadataExt;

    pub fn open(path: &Path) -> std::io::Result<(Option<FileNumber>, Metadata)> {
        let metadata = std::fs::symlink_metadata(path)?;
        let number = (
            metadata.dev().cast_signed(),
            metadata.ino().to_le_bytes().to_vec(),
        );
        Ok((Some(number), metadata))
    }

    pub fn is_folder(path: &Path, _metadata: &Metadata) -> bool {
        path.is_dir()
    }

    pub fn volume(folder: &Path) -> std::io::Result<Option<i64>> {
        Ok(Some(std::fs::metadata(folder)?.dev().cast_signed()))
    }

    pub fn numbers_stay(_path: &Path) -> bool {
        false
    }

    /// There is no way to open a file by its number; looks near the old place.
    pub fn find(old: &Path, volume: i64, number: &[u8]) -> std::io::Result<Option<PathBuf>> {
        let list = |folder: PathBuf| {
            let items = std::fs::read_dir(folder).into_iter().flatten().flatten();
            items.map(|item| item.path())
        };
        // Other tests have their files in the same place.
        let ours = |folder: &&Path| **folder != std::env::temp_dir();
        let near = old.ancestors().skip(1).take(4).filter(ours);
        let near: Vec<PathBuf> = near.map(Into::into).collect();
        let folders = near.into_iter().flat_map(list).flat_map(|item| {
            let inside = item.is_dir().then(|| list(item.clone()));
            std::iter::once(item).chain(inside.into_iter().flatten())
        });
        let same = |path: &PathBuf| {
            open(path).is_ok_and(|(found, _)| found == Some((volume, number.to_vec())))
        };
        folders.into_iter().find(same).map(place_of).transpose()
    }

    fn place_of(file: PathBuf) -> std::io::Result<PathBuf> {
        let folder = place(file.parent().unwrap_or(&file))?;
        Ok(folder.join(file.file_name().unwrap_or_default()))
    }

    pub fn place(folder: &Path) -> std::io::Result<PathBuf> {
        folder.canonicalize()
    }

    pub fn root(path: &Path) -> Option<PathBuf> {
        path.is_absolute().then(|| "/".into())
    }

    pub fn is_local(_root: &Path) -> bool {
        true
    }
}

/// While it lives, this thread gives way to everything else that uses the disk. Nothing that
/// others wait for may be held meanwhile.
pub struct Quiet;

impl Quiet {
    pub fn begin() -> Self {
        #[cfg(windows)]
        // SAFETY: changes only the thread that calls.
        unsafe {
            use windows::Win32::System::Threading::*;
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
        }
        Self
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        #[cfg(windows)]
        // SAFETY: changes only the thread that calls.
        unsafe {
            use windows::Win32::System::Threading::*;
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END);
        }
    }
}

/// Places and dates that the machine that runs the tests does not have.
#[cfg(test)]
pub mod pretend {
    use super::{path_text, paths};
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, SystemTime};

    #[derive(Default)]
    struct Place {
        /// Applies to everything below it. The place that was added last counts.
        start: PathBuf,
        far: Option<bool>,
        created: Option<SystemTime>,
        numbers_stay: Option<bool>,
        looks: usize,
        closed: bool,
        delay: Duration,
    }

    static PLACES: Mutex<Vec<Place>> = Mutex::new(vec![]);

    fn places() -> MutexGuard<'static, Vec<Place>> {
        PLACES.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn with<T>(path: &Path, ask: impl FnOnce(&mut Place) -> T) -> Option<T> {
        let mut places = places();
        let mut all = places.iter_mut().rev();
        all.find(|place| path.starts_with(&place.start)).map(ask)
    }

    /// A place on the network, or one that is not.
    pub fn far(start: &Path, far: bool) {
        places().push(Place {
            start: start.into(),
            far: Some(far),
            ..Place::default()
        });
    }

    /// The file has got its name shortly after another one lost it, and with it the date of
    /// that one. NTFS does this itself, and then tests must not hide what it does.
    pub fn tunnelled(file: &Path, created: SystemTime) {
        if is_windows() {
            return;
        }
        places().push(Place {
            start: file.into(),
            created: Some(created),
            numbers_stay: Some(true),
            ..Place::default()
        });
    }

    /// A new file with the number of a deleted one, as on file systems where the number is the
    /// place in the folder.
    pub fn numbered_again(file: &Path, created: SystemTime) {
        places().push(Place {
            start: file.into(),
            created: Some(created),
            numbers_stay: Some(false),
            ..Place::default()
        });
    }

    /// A file that cannot be read now.
    pub fn closed(file: &Path, closed: bool) {
        places().push(Place {
            start: file.into(),
            closed,
            ..Place::default()
        });
    }

    /// A file for which every look takes this long.
    pub fn slow(file: &Path, delay: Duration) {
        places().push(Place {
            start: file.into(),
            delay,
            ..Place::default()
        });
    }

    /// Where numbers of deleted files are given out again, another test can get one.
    pub fn is_of_another_test(old: &Path, found: &Path) -> bool {
        let folder = |path: &Path| {
            let key = paths::key(&path_text(path));
            let all = paths::key(&path_text(std::env::temp_dir()));
            let inside = key.strip_prefix(&all)?.trim_start_matches(['\\', '/']);
            let folder = inside.split(['\\', '/']).next();
            // Not a short name.
            folder.filter(|name| !name.contains('~')).map(str::to_owned)
        };
        !is_windows() && folder(old).zip(folder(found)).is_some_and(|(a, b)| a != b)
    }

    /// How often something in a place of `far` or `closed` was looked at.
    pub fn looks(start: &Path) -> usize {
        with(start, |place| place.looks).unwrap_or_default()
    }

    pub fn numbers_stay(path: &Path) -> Option<bool> {
        let elsewhere = (cfg!(windows) && !is_windows()).then_some(false);
        let stay = with(path, |place| place.numbers_stay).flatten();
        stay.or(elsewhere)
    }

    /// Tests use drives that nobody has connected. The machine can have them all the same.
    pub fn is_far(path: &Path) -> bool {
        let drive = |path: &Path| paths::root(&paths::key(&path_text(path))).to_owned();
        let far = with(path, |place| place.far).flatten();
        far.unwrap_or_else(|| cfg!(windows) && drive(path) != drive(&std::env::temp_dir()))
    }

    pub fn created(path: &Path) -> Option<SystemTime> {
        with(path, |place| place.created.filter(|_| place.start == path)).flatten()
    }

    pub fn look(path: &Path) -> std::io::Result<()> {
        let place = with(path, |place| {
            place.looks += 1;
            (place.closed, place.delay)
        });
        let (closed, delay) = place.unwrap_or_default();
        std::thread::sleep(delay);
        if closed {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    /// Whether this is Windows itself and not a program that runs its applications elsewhere.
    #[cfg(windows)]
    pub fn is_windows() -> bool {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleA(name: *const u8) -> isize;
            fn GetProcAddress(module: isize, name: *const u8) -> usize;
        }
        // SAFETY: both names end with a zero, and `ntdll` is always there.
        unsafe {
            let system = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            GetProcAddress(system, c"wine_get_version".as_ptr().cast()) == 0
        }
    }

    #[cfg(not(windows))]
    pub fn is_windows() -> bool {
        false
    }
}
