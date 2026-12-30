//! Adds up what is inside folders.

use crate::{reach, resolve};
use gf_contracts::browse::{MeasureItems, Measured};
use gf_contracts::{ErrorCode, ErrorInfo, path_text};
use gf_runtime::{CancelToken, Context, Result, WindowId};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const REPORT_EVERY: Duration = Duration::from_millis(200);

/// Longest time until someone who stopped the measurement gets the answer.
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// More threads make a disk no faster, and other work goes on meanwhile.
const THREADS: usize = 8;

pub struct Measurements {
    windows: Mutex<HashMap<WindowId, Numbers>>,
    report_every: Duration,
}

/// The measurements of one window.
#[derive(Default)]
struct Numbers {
    /// Those that run, and those whose request to stop has overtaken them.
    open: HashMap<u32, CancelToken>,
    /// The highest number that has ended. Requests to stop up to this one come too late.
    ended: Option<u32>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Default for Measurements {
    fn default() -> Self {
        Self::reporting(REPORT_EVERY)
    }
}

impl Measurements {
    pub fn reporting(every: Duration) -> Self {
        Self {
            windows: Mutex::default(),
            report_every: every,
        }
    }

    pub fn run(&self, context: &Context, params: &MeasureItems) -> Result<Measured> {
        let (window, number) = (context.window(), params.measure);
        let cancel = {
            let mut windows = lock(&self.windows);
            let numbers = windows.entry(window).or_default();
            if numbers.ended >= Some(number) {
                // The page was loaded again and counts from the start.
                numbers.ended = number.checked_sub(1);
            }
            numbers.open.entry(number).or_default().clone()
        };
        // Entered before, so that closing the window from here on finds it.
        if context.window_closed() {
            cancel.cancel();
        }
        let path = |item| resolve::given(&context.path_of(item)?);
        let items: Result<Vec<PathBuf>> = params.items.iter().map(path).collect();
        let result = items.and_then(|items| {
            let walk = Walk::start(items, cancel)?;
            walk.watch(number, self.report_every, |sums| {
                context.emit_to_window(sums);
            })
        });
        if let Some(numbers) = lock(&self.windows).get_mut(&window) {
            numbers.open.remove(&number);
            numbers.ended = numbers.ended.max(Some(number));
        }
        if context.window_closed() {
            self.window_closed(window);
        }
        result
    }

    pub fn stop(&self, context: &Context, number: u32) {
        if context.window_closed() {
            return;
        }
        let mut windows = lock(&self.windows);
        let numbers = windows.entry(context.window()).or_default();
        if numbers.open.contains_key(&number) || numbers.ended < Some(number) {
            numbers.open.entry(number).or_default().cancel();
        }
    }

    /// Number of measurements that run or were stopped before they began.
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        let windows = lock(&self.windows);
        windows.values().map(|numbers| numbers.open.len()).sum()
    }

    pub fn window_closed(&self, window: WindowId) {
        let numbers = lock(&self.windows).remove(&window).unwrap_or_default();
        for cancel in numbers.open.values() {
            cancel.cancel();
        }
    }
}

/// One item in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    /// A folder whose contents belong to the sum.
    Folder,
    /// Leads elsewhere; counted, not followed.
    FolderLink,
    /// Also a link to a file, which has no size of its own.
    File { bytes: u64, disk_bytes: u64 },
}

#[derive(Debug, Clone, Copy, Default)]
struct Sums {
    files: u32,
    folders: u32,
    bytes: u64,
    disk_bytes: u64,
    unreadable: u32,
}

impl Sums {
    /// Every name of a file counts, also when several share the contents, as in the properties
    /// that Windows shows.
    fn add(&mut self, found: Found) {
        match found {
            Found::Folder | Found::FolderLink => self.folders += 1,
            Found::File { bytes, disk_bytes } => {
                self.files += 1;
                self.bytes += bytes;
                self.disk_bytes += disk_bytes;
            }
        }
    }

    fn merge(&mut self, other: Self) {
        self.files += other.files;
        self.folders += other.folders;
        self.bytes += other.bytes;
        self.disk_bytes += other.disk_bytes;
        self.unreadable += other.unreadable;
    }

    fn report(self, measure: u32) -> Measured {
        Measured {
            measure,
            files: self.files,
            folders: self.folders,
            bytes: self.bytes as f64,
            disk_bytes: self.disk_bytes as f64,
            unreadable: self.unreadable,
        }
    }
}

struct Walk {
    state: Mutex<State>,
    /// Folders were added, the last one is done, or an item was missing.
    changed: Condvar,
    cancel: CancelToken,
}

#[derive(Default)]
struct State {
    /// What was asked for, before anything is known about it.
    items: Vec<PathBuf>,
    /// The latest folder is read first, which keeps this list short.
    folders: Vec<PathBuf>,
    /// Threads that read a folder and may find more.
    busy: usize,
    sums: Sums,
    /// Why there will be no result.
    error: Option<ErrorInfo>,
}

impl State {
    fn done(&self) -> bool {
        self.error.is_some() || self.items.is_empty() && self.folders.is_empty() && self.busy == 0
    }
}

impl Walk {
    fn start(items: Vec<PathBuf>, cancel: CancelToken) -> Result<Arc<Self>> {
        cancel.check()?;
        let state = State {
            items,
            ..State::default()
        };
        let walk = Arc::new(Self {
            state: Mutex::new(state),
            changed: Condvar::new(),
            cancel,
        });
        let threads = std::thread::available_parallelism().map_or(4, Into::into);
        let mut started = 0;
        for _ in 0..threads.min(THREADS) {
            let walk = walk.clone();
            started += usize::from(reach::start("measure", move || walk.work()));
        }
        match started {
            0 => Err(ErrorCode::Internal.into()),
            _ => Ok(walk),
        }
    }

    /// The other threads touch the disk, this one watches them. When it is cancelled, it does
    /// not wait for a drive that does not answer.
    fn watch(&self, number: u32, every: Duration, report: impl Fn(Measured)) -> Result<Measured> {
        let mut reported = Instant::now();
        let mut state = lock(&self.state);
        while !state.done() && !self.cancel.is_cancelled() {
            if reported.elapsed() >= every {
                let sums = state.sums;
                drop(state);
                report(sums.report(number));
                reported = Instant::now();
                state = lock(&self.state);
                continue;
            }
            let (back, _) = self
                .changed
                .wait_timeout(state, LOOK_EVERY)
                .unwrap_or_else(|e| e.into_inner());
            state = back;
        }
        self.cancel.check()?;
        match state.error.take() {
            Some(error) => Err(error),
            None => Ok(state.sums.report(number)),
        }
    }

    fn work(&self) {
        while let Some((path, asked_for)) = self.next() {
            // Also when reading panics, so that nobody waits for this thread.
            let mut result = Part {
                walk: self,
                folders: vec![],
                sums: Sums::default(),
                error: None,
            };
            if asked_for {
                result.look_at(path);
            } else {
                result.read(&path);
            }
        }
    }

    /// An item that was asked for, or else a folder to read.
    fn next(&self) -> Option<(PathBuf, bool)> {
        let mut state = lock(&self.state);
        loop {
            if self.cancel.is_cancelled() || state.done() {
                return None;
            }
            let item = state.items.pop().map(|item| (item, true));
            if let Some(next) = item.or_else(|| Some((state.folders.pop()?, false))) {
                state.busy += 1;
                return Some(next);
            }
            // Looks again after a while, because nobody reports a cancellation.
            let (back, _) = self
                .changed
                .wait_timeout(state, LOOK_EVERY)
                .unwrap_or_else(|e| e.into_inner());
            state = back;
        }
    }
}

/// What one item or folder adds; handed over when it is dropped.
struct Part<'a> {
    walk: &'a Walk,
    folders: Vec<PathBuf>,
    sums: Sums,
    error: Option<ErrorInfo>,
}

impl Part<'_> {
    fn look_at(&mut self, item: PathBuf) {
        match look_at(&item) {
            // Counted are its contents only.
            Ok(Found::Folder) => self.folders.push(item),
            Ok(Found::FolderLink) => {}
            Ok(file) => self.sums.add(file),
            Err(error) => self.failed(&item, &error),
        }
    }

    /// An item that was asked for cannot be looked at.
    fn failed(&mut self, item: &Path, error: &std::io::Error) {
        let error = ErrorInfo::from_io(error).at(path_text(item));
        if error.code == ErrorCode::AccessDenied {
            self.sums.unreadable += 1;
        } else {
            self.error = Some(error);
        }
    }

    fn read(&mut self, folder: &Path) {
        let read = read(folder, &self.walk.cancel, |name, found| {
            if found == Found::Folder {
                self.folders.push(folder.join(name));
            }
            self.sums.add(found);
        });
        self.ended(read);
    }

    /// The end of a folder was reached, or not.
    fn ended(&mut self, read: std::io::Result<()>) {
        // A folder that has disappeared in the meantime has nothing to add.
        if read.is_err_and(|error| error.kind() != std::io::ErrorKind::NotFound) {
            self.sums.unreadable += 1;
        }
    }
}

impl Drop for Part<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.walk.state);
        state.folders.append(&mut self.folders);
        state.sums.merge(self.sums);
        if state.error.is_none() {
            state.error = self.error.take();
        }
        state.busy -= 1;
        self.walk.changed.notify_all();
    }
}

#[cfg(windows)]
mod platform {
    use super::Found;
    use crate::resolve::on_disk;
    use gf_runtime::CancelToken;
    use std::ffi::{OsStr, OsString};
    use std::fs::Metadata;
    use std::io::{ErrorKind, Result};
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use windows::Win32::Foundation::{
        ERROR_INVALID_LEVEL, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_NOT_SUPPORTED,
        GetLastError, HANDLE, NO_ERROR, SetLastError, WIN32_ERROR,
    };
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE,
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAGS_AND_ATTRIBUTES, FILE_ID_BOTH_DIR_INFO,
        FILE_LIST_DIRECTORY, FILE_STANDARD_INFO, FileIdBothDirectoryInfo, FileStandardInfo,
        GetCompressedFileSizeW, GetFileInformationByHandleEx,
    };
    use windows::core::HSTRING;

    /// Space for many names; aligned for the structure in it.
    type Buffer = [u64; 8 * 1024];

    /// Reparse points with this bit in their tag are names that stand for others. Files in the
    /// cloud have a tag as well.
    const NAME_SURROGATE: u32 = 0x2000_0000;

    #[derive(Debug, PartialEq)]
    enum Kind {
        Folder,
        FolderLink,
        FileLink,
        File,
        /// Compressed or sparse. What that saves is not always in the listing of a folder.
        Smaller,
        /// Not on this device, and not to be touched.
        Away,
    }

    /// `tag` counts for reparse points only.
    fn kind(attributes: u32, tag: u32) -> Kind {
        let has = |attribute: FILE_FLAGS_AND_ATTRIBUTES| attributes & attribute.0 != 0;
        let link = has(FILE_ATTRIBUTE_REPARSE_POINT) && tag & NAME_SURROGATE != 0;
        let away = FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
        match has(FILE_ATTRIBUTE_DIRECTORY) {
            true if link => Kind::FolderLink,
            true => Kind::Folder,
            false if link => Kind::FileLink,
            false if has(away) => Kind::Away,
            false if has(FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE) => Kind::Smaller,
            false => Kind::File,
        }
    }

    fn found(kind: Kind, bytes: u64, disk_bytes: impl FnOnce(Kind) -> u64) -> Found {
        match kind {
            Kind::Folder => Found::Folder,
            Kind::FolderLink => Found::FolderLink,
            Kind::FileLink => Found::File {
                bytes: 0,
                disk_bytes: 0,
            },
            kind => Found::File {
                bytes,
                disk_bytes: disk_bytes(kind),
            },
        }
    }

    fn kind_of(metadata: &Metadata) -> Kind {
        let link = metadata.file_type().is_symlink();
        kind(
            metadata.file_attributes(),
            if link { NAME_SURROGATE } else { 0 },
        )
    }

    pub fn look_at(path: &Path) -> Result<Found> {
        let metadata = std::fs::symlink_metadata(on_disk(path))?;
        let size = metadata.file_size();
        Ok(found(kind_of(&metadata), size, |kind| {
            let taken = match kind {
                Kind::File => allocated(path),
                _ => occupied(path),
            };
            taken.unwrap_or(size)
        }))
    }

    /// The same number as in the listing of the folder.
    fn allocated(path: &Path) -> Option<u64> {
        let file = std::fs::OpenOptions::new()
            .access_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(on_disk(path))
            .ok()?;
        let mut info = FILE_STANDARD_INFO::default();
        // SAFETY: `info` has the size that is given and outlives the call.
        unsafe {
            GetFileInformationByHandleEx(
                HANDLE(file.as_raw_handle()),
                FileStandardInfo,
                (&raw mut info).cast(),
                size_of::<FILE_STANDARD_INFO>() as u32,
            )
            .ok()?;
        }
        Some(info.AllocationSize.cast_unsigned())
    }

    /// Counts what compression saves. For any other file it is the plain size. Reads attributes
    /// only; contents in the cloud stay there.
    fn occupied(path: &Path) -> Option<u64> {
        let mut high = 0;
        // SAFETY: `high` and the path outlive the calls.
        unsafe {
            // The result can be a valid size even when it looks like an error.
            SetLastError(NO_ERROR);
            let low =
                GetCompressedFileSizeW(&HSTRING::from(on_disk(path).as_os_str()), Some(&mut high));
            if low == u32::MAX && GetLastError() != NO_ERROR {
                return None;
            }
            Some(u64::from(high) << 32 | u64::from(low))
        }
    }

    pub fn read(
        folder: &Path,
        cancel: &CancelToken,
        each: impl FnMut(&OsStr, Found),
    ) -> Result<()> {
        let handle = std::fs::OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(on_disk(folder))?;
        let next = |buffer: &mut Buffer| {
            // SAFETY: the buffer has the size that is given and outlives the call.
            unsafe {
                GetFileInformationByHandleEx(
                    HANDLE(handle.as_raw_handle()),
                    FileIdBothDirectoryInfo,
                    buffer.as_mut_ptr().cast(),
                    size_of::<Buffer>() as u32,
                )
            }
        };
        read_with(next, folder, cancel, each)
    }

    /// `next` fills the buffer with entries, as `GetFileInformationByHandleEx` does.
    fn read_with(
        next: impl Fn(&mut Buffer) -> windows::core::Result<()>,
        folder: &Path,
        cancel: &CancelToken,
        mut each: impl FnMut(&OsStr, Found),
    ) -> Result<()> {
        let mut buffer: Box<Buffer> = Box::new([0; 8 * 1024]);
        let mut first = true;
        while !cancel.is_cancelled() {
            if let Err(error) = next(&mut buffer) {
                let is = |known: WIN32_ERROR| error.code() == known.to_hresult();
                if is(ERROR_NO_MORE_FILES) {
                    return Ok(());
                }
                // Some network drives know only the older ways.
                let unknown = [
                    ERROR_INVALID_PARAMETER,
                    ERROR_INVALID_LEVEL,
                    ERROR_NOT_SUPPORTED,
                ];
                if first && unknown.into_iter().any(is) {
                    return read_simply(folder, cancel, each);
                }
                return Err(error.into());
            }
            first = false;
            for (name, info) in Entries(&buffer, Some(0)) {
                let name = OsString::from_wide(name);
                if name != "." && name != ".." {
                    each(&name, of_entry(folder, &name, &info));
                }
            }
        }
        Err(ErrorKind::Interrupted.into())
    }

    fn of_entry(folder: &Path, name: &OsStr, info: &FILE_ID_BOTH_DIR_INFO) -> Found {
        let listed = info.AllocationSize.cast_unsigned();
        let size = info.EndOfFile.cast_unsigned();
        // For a reparse point this field holds its tag.
        found(kind(info.FileAttributes, info.EaSize), size, |kind| {
            let exact = (kind == Kind::Smaller).then(|| occupied(&folder.join(name)));
            exact.flatten().unwrap_or(listed)
        })
    }

    /// The entries in a buffer that Windows has filled: position of the next one, if any.
    struct Entries<'a>(&'a Buffer, Option<usize>);

    impl<'a> Iterator for Entries<'a> {
        type Item = (&'a [u16], FILE_ID_BOTH_DIR_INFO);

        fn next(&mut self) -> Option<Self::Item> {
            let at = self.1?;
            // SAFETY: Windows aligns the entries to 8 bytes and writes each with its name
            // completely into the buffer, which `self` borrows.
            let (name, info) = unsafe {
                let entry = self.0.as_ptr().byte_add(at).cast::<FILE_ID_BOTH_DIR_INFO>();
                let name = (&raw const (*entry).FileName).cast::<u16>();
                let len = (*entry).FileNameLength as usize / 2;
                (std::slice::from_raw_parts(name, len), entry.read())
            };
            let step = info.NextEntryOffset as usize;
            self.1 = (step != 0).then_some(at + step);
            Some((name, info))
        }
    }

    fn read_simply(
        folder: &Path,
        cancel: &CancelToken,
        mut each: impl FnMut(&OsStr, Found),
    ) -> Result<()> {
        for entry in std::fs::read_dir(on_disk(folder))? {
            if cancel.is_cancelled() {
                return Err(ErrorKind::Interrupted.into());
            }
            let entry = entry?;
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let size = metadata.file_size();
            // Such drives do not tell how much space a file takes.
            each(
                &entry.file_name(),
                found(kind_of(&metadata), size, |_| size),
            );
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows::Win32::System::SystemServices::{
            IO_REPARSE_TAG_CLOUD_1, IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_SYMLINK,
        };

        #[test]
        fn links_and_files_in_the_cloud_are_told_apart() {
            let (reparse, folder) = (FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_DIRECTORY);
            let sparse = FILE_ATTRIBUTE_SPARSE_FILE;
            let cloud = reparse | sparse;
            for (attributes, tag, expected) in [
                (FILE_FLAGS_AND_ATTRIBUTES(0), 0, Kind::File),
                // Without the attribute, the number means something else.
                (
                    FILE_FLAGS_AND_ATTRIBUTES(0),
                    IO_REPARSE_TAG_SYMLINK,
                    Kind::File,
                ),
                (reparse, IO_REPARSE_TAG_SYMLINK, Kind::FileLink),
                (reparse | folder, IO_REPARSE_TAG_SYMLINK, Kind::FolderLink),
                (
                    reparse | folder,
                    IO_REPARSE_TAG_MOUNT_POINT,
                    Kind::FolderLink,
                ),
                (reparse | folder, IO_REPARSE_TAG_CLOUD_1, Kind::Folder),
                (reparse, IO_REPARSE_TAG_CLOUD_1, Kind::File),
                (
                    cloud | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
                    IO_REPARSE_TAG_CLOUD_1,
                    Kind::Away,
                ),
                (
                    cloud | FILE_ATTRIBUTE_OFFLINE,
                    IO_REPARSE_TAG_CLOUD_1,
                    Kind::Away,
                ),
                (FILE_ATTRIBUTE_RECALL_ON_OPEN, 0, Kind::Away),
                (sparse, 0, Kind::Smaller),
                (FILE_ATTRIBUTE_COMPRESSED, 0, Kind::Smaller),
                (folder | FILE_ATTRIBUTE_COMPRESSED, 0, Kind::Folder),
            ] {
                assert_eq!(kind(attributes.0, tag), expected, "{attributes:?} {tag:x}");
            }
        }

        #[test]
        fn a_drive_that_knows_only_the_older_ways_is_read() {
            let folder = std::env::temp_dir().join(format!("gf-older-{}", std::process::id()));
            std::fs::create_dir_all(folder.join("folder")).unwrap();
            std::fs::write(folder.join("a"), "12345").unwrap();
            let read = |error: WIN32_ERROR| {
                let mut found = vec![];
                let result = read_with(
                    |_| Err(error.into()),
                    &folder,
                    &CancelToken::new(),
                    |name, item| found.push((name.to_owned(), item)),
                );
                found.sort_by(|a, b| a.0.cmp(&b.0));
                result.map(|()| found)
            };
            let file = Found::File {
                bytes: 5,
                disk_bytes: 5,
            };
            let all = vec![("a".into(), file), ("folder".into(), Found::Folder)];
            assert_eq!(read(ERROR_INVALID_PARAMETER).unwrap(), all);
            assert_eq!(read(ERROR_NOT_SUPPORTED).unwrap(), all);
            assert_eq!(read(ERROR_NO_MORE_FILES).unwrap(), []);
            assert!(read(windows::Win32::Foundation::ERROR_ACCESS_DENIED).is_err());
            std::fs::remove_dir_all(&folder).unwrap();
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::Found;
    use gf_runtime::CancelToken;
    use std::ffi::OsStr;
    use std::io::Result;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    pub fn look_at(path: &Path) -> Result<Found> {
        let metadata = std::fs::symlink_metadata(path)?;
        let (bytes, disk_bytes) = match metadata.is_symlink() {
            true if path.is_dir() => return Ok(Found::FolderLink),
            true => (0, 0),
            false => (metadata.len(), metadata.blocks() * 512),
        };
        Ok(match metadata.is_dir() {
            true => Found::Folder,
            false => Found::File { bytes, disk_bytes },
        })
    }

    pub fn read(
        folder: &Path,
        cancel: &CancelToken,
        mut each: impl FnMut(&OsStr, Found),
    ) -> Result<()> {
        for entry in std::fs::read_dir(folder)? {
            if cancel.is_cancelled() {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            let entry = entry?;
            if let Ok(found) = look_at(&entry.path()) {
                each(&entry.file_name(), found);
            }
        }
        Ok(())
    }
}

use platform::{look_at, read};

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use crate::resolve::on_disk;
    use std::fs;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("gf-measure-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn sums(items: &[&Path]) -> Measured {
        measure(items, &CancelToken::new()).unwrap()
    }

    fn measure(items: &[&Path], cancel: &CancelToken) -> Result<Measured> {
        let items = items.iter().map(|item| item.to_path_buf()).collect();
        Walk::start(items, cancel.clone())?.watch(7, REPORT_EVERY, |_| {})
    }

    #[test]
    fn everything_inside_is_added_up() {
        let folder = folder("sum");
        for i in 0..20 {
            let inner = folder.join(format!("{i}/样片/c"));
            fs::create_dir_all(&inner).unwrap();
            fs::write(inner.join("a"), vec![1; 5000]).unwrap();
            fs::write(inner.join("empty"), "").unwrap();
        }
        fs::write(folder.join("b"), "12345").unwrap();
        // Two names of one file are two files, as in the properties of Windows.
        fs::hard_link(folder.join("b"), folder.join("b2")).unwrap();

        let all = sums(&[&folder]);
        assert_eq!((all.measure, all.files, all.folders), (7, 42, 60));
        assert_eq!((all.bytes, all.unreadable), (100_010.0, 0));
        assert!(all.disk_bytes >= 100_000.0, "{all:?}");

        let some = sums(&[&folder.join("b"), &folder.join("3")]);
        assert_eq!((some.files, some.folders, some.bytes), (3, 2, 5005.0));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_missing_item_is_an_error_and_nothing_makes_zero() {
        let missing = folder("missing").join("none");
        let error = measure(&[&missing], &CancelToken::new()).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(error.path, Some(path_text(&missing)));
        assert_eq!(sums(&[]).files, 0);
        fs::remove_dir_all(missing.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_measurement_can_be_stopped_before_and_while_it_runs() {
        let folder = folder("stop");
        for i in 0..2000 {
            fs::create_dir(folder.join(i.to_string())).unwrap();
        }
        let cancel = CancelToken::new();
        cancel.cancel();
        let code = |cancel: &CancelToken| {
            let result = measure(&[&folder], cancel);
            result.map(|sums| sums.folders).map_err(|error| error.code)
        };
        assert_eq!(code(&cancel), Err(ErrorCode::Cancelled));
        assert_eq!(code(&CancelToken::new()), Ok(2000));

        fs::remove_dir_all(folder).unwrap();
    }

    /// A walk whose only thread reads a folder that never answers.
    fn stuck() -> Arc<Walk> {
        Arc::new(Walk {
            state: Mutex::new(State {
                busy: 1,
                ..State::default()
            }),
            changed: Condvar::new(),
            cancel: CancelToken::new(),
        })
    }

    #[test]
    fn a_folder_that_does_not_answer_holds_up_nobody_who_stops() {
        let walk = stuck();
        let (send, answers) = std::sync::mpsc::channel();
        for watches in [true, false] {
            let (walk, send) = (walk.clone(), send.clone());
            std::thread::spawn(move || {
                let ended = match watches {
                    true => walk.watch(1, REPORT_EVERY, |_| {}).is_err(),
                    false => walk.next().is_none(),
                };
                send.send(ended)
            });
        }
        assert!(answers.recv_timeout(LOOK_EVERY * 3).is_err(), "nothing yet");
        let start = Instant::now();
        walk.cancel.cancel();
        for _ in 0..2 {
            assert!(answers.recv_timeout(Duration::from_secs(10)).unwrap());
        }
        // Far less than anything else could take that ends them.
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn sums_are_reported_several_times_a_second() {
        let walk = stuck();
        let reports = std::sync::atomic::AtomicU32::new(0);
        let start = Instant::now();
        let every = Duration::from_millis(20);
        let result = walk.watch(5, every, |sums| {
            assert_eq!(sums.measure, 5);
            let count = reports.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if count == 4 {
                walk.cancel.cancel();
            }
        });
        assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
        assert!(start.elapsed() >= every * 5, "{:?}", start.elapsed());
    }

    #[test]
    fn what_cannot_be_read_is_counted_and_what_is_gone_is_an_error() {
        use std::io::ErrorKind::{Interrupted, NotFound, PermissionDenied};
        let walk = stuck();
        let part = |fail: &dyn Fn(&mut Part)| {
            let (folders, sums) = (vec![], Sums::default());
            let mut part = Part {
                walk: &walk,
                folders,
                sums,
                error: None,
            };
            lock(&walk.state).busy += 1;
            fail(&mut part);
            (
                part.sums.unreadable,
                part.error.as_ref().map(|error| error.code),
            )
        };
        let item = Path::new("a");
        let gone = Some(ErrorCode::NotFound);
        assert_eq!(
            part(&|p| p.failed(item, &PermissionDenied.into())),
            (1, None)
        );
        assert_eq!(part(&|p| p.failed(item, &NotFound.into())), (0, gone));
        assert_eq!(part(&|p| p.ended(Err(PermissionDenied.into()))), (1, None));
        assert_eq!(part(&|p| p.ended(Err(Interrupted.into()))), (1, None));
        // It disappeared while others were read.
        assert_eq!(part(&|p| p.ended(Err(NotFound.into()))), (0, None));
    }

    /// Nobody may read this folder, not even an administrator.
    #[cfg(windows)]
    #[test]
    fn a_folder_without_access_is_counted() {
        let folder = std::env::var("SystemDrive").unwrap() + "\\System Volume Information";
        let sums = sums(&[Path::new(&folder)]);
        assert_eq!((sums.unreadable, sums.files), (1, 0));
    }

    #[test]
    fn files_take_the_same_space_alone_as_in_their_folder() {
        let folder = folder("alone");
        let files: Vec<PathBuf> = (0..10).map(|i| folder.join(i.to_string())).collect();
        for (i, file) in files.iter().enumerate() {
            fs::write(file, vec![1; 1 + i * 3000]).unwrap();
        }
        let alone = sums(&files.iter().map(PathBuf::as_path).collect::<Vec<_>>());
        let together = sums(&[&folder]);
        assert_eq!(alone.disk_bytes, together.disk_bytes);
        assert_eq!((alone.files, alone.bytes), (10, together.bytes));
        // Whole clusters, of at least 4 KB for a file of 27,001 bytes.
        assert_eq!(sums(&[&files[9]]).disk_bytes % 4096.0, 0.0);
        fs::remove_dir_all(folder).unwrap();
    }

    /// Links lead to a folder outside that has contents.
    #[test]
    fn links_are_counted_and_not_followed() {
        let (folder, target) = (folder("links"), folder("target"));
        fs::write(target.join("a"), "12345").unwrap();
        let link = folder.join("link");
        #[cfg(windows)]
        crate::win::files::junction(&link, &target).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&target, &link).unwrap();
            std::os::unix::fs::symlink(target.join("a"), folder.join("file")).unwrap();
        }
        let all = sums(&[&folder]);
        assert_eq!((all.folders, all.bytes), (1, 0.0));
        assert_eq!(all.files, u32::from(cfg!(unix)));
        assert_eq!(sums(&[&link]).files, 0);
        #[cfg(windows)]
        fs::remove_dir(&link).unwrap();
        fs::remove_dir_all(folder).unwrap();
        fs::remove_dir_all(target).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn compressed_files_take_less_space() {
        let folder = folder("compressed");
        fs::write(folder.join("plain"), vec![7; 1 << 20]).unwrap();
        let plain = sums(&[&folder]);
        assert!(plain.disk_bytes >= plain.bytes);
        crate::win::files::compress(&folder.join("plain")).unwrap();
        let packed = sums(&[&folder]);
        assert_eq!(packed.bytes, plain.bytes);
        assert!(packed.disk_bytes < plain.bytes / 2.0, "{packed:?}");
        assert_eq!(sums(&[&folder.join("plain")]).disk_bytes, packed.disk_bytes);
        fs::remove_dir_all(folder).unwrap();
    }

    /// Nothing is compressed by zeros that are not stored.
    #[cfg(windows)]
    #[test]
    fn sparse_files_take_the_same_space_alone_as_in_their_folder() {
        let folder = folder("sparse");
        let file = folder.join("sparse");
        crate::win::files::sparse(&file, 1 << 24).unwrap();
        let (alone, together) = (sums(&[&file]), sums(&[&folder]));
        assert_eq!((alone.bytes, together.bytes), (16_777_216.0, 16_777_216.0));
        assert_eq!(alone.disk_bytes, together.disk_bytes);
        assert!(alone.disk_bytes < 1_000_000.0, "{alone:?}");
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn long_paths_are_read() {
        let folder = folder("long");
        let deep = folder.join("长".repeat(200)).join("b".repeat(200));
        fs::create_dir_all(on_disk(&deep)).unwrap();
        fs::write(on_disk(&deep.join("a")), "12345").unwrap();
        assert_eq!(sums(&[&folder.join("长".repeat(200))]).bytes, 5.0);
        fs::remove_dir_all(on_disk(&folder)).unwrap();
    }
}
