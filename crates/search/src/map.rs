//! Files whose contents are used where they are, without a copy in the memory of the process.
//! All `unsafe` code of the index is here.

use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::Arc;

/// Values without gaps for which all bits are valid, so that a damaged file gives wrong values
/// at worst.
///
/// # Safety
/// Only for such types, and with an alignment of at most [`ALIGNMENT`].
pub unsafe trait Plain: Copy + Default + PartialEq + Send + Sync + 'static {
    type Bytes: AsRef<[u8]>;

    fn bytes(self) -> Self::Bytes;
}

macro_rules! plain {
    ($($number:ty),*) => {$(
        // SAFETY: integers have no gaps, and all their bits are valid.
        unsafe impl Plain for $number {
            type Bytes = [u8; size_of::<Self>()];

            fn bytes(self) -> Self::Bytes {
                self.to_ne_bytes()
            }
        }
    )*};
}

plain!(u8, u32, u64);

/// Each part of a file starts at a multiple of this.
pub const ALIGNMENT: usize = 64;

/// The contents of a file, or a copy of them.
pub struct Map {
    start: NonNull<u8>,
    length: usize,
    /// Where the contents are when they are not mapped.
    memory: Option<Vec<Line>>,
    /// On Windows, nobody can write to the file as long as it is open here.
    _file: Option<File>,
}

#[repr(align(64))]
#[derive(Clone, Copy)]
struct Line(#[allow(dead_code)] [u8; ALIGNMENT]);

// SAFETY: the memory belongs to the map until it is dropped, and is only read from then on.
unsafe impl Send for Map {}
// SAFETY: as above.
unsafe impl Sync for Map {}

/// Left next to a file by [`faults`] when the application ended because it could not be read.
pub fn failure(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".failed");
    name.into()
}

/// Opens a file for [`Map::file`]. Fails on Windows while somebody else can write to it.
pub fn open(path: &Path) -> Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

impl Map {
    /// Maps a file that [`open`] has opened with this path. It must be on a drive of this
    /// computer: when it cannot be read later, the application ends, and leaves a [`failure`].
    pub fn file(file: File, length: usize, path: &Path) -> Result<Self> {
        if length == 0 || file.metadata()?.len() != length as u64 {
            return Err(ErrorKind::InvalidData.into());
        }
        let start = system::map(&file, length)?;
        let map = Self {
            start,
            length,
            memory: None,
            _file: Some(file),
        };
        faults::watch(start.addr().get(), length, &failure(path))?;
        Ok(map)
    }

    /// A copy in memory, filled by `fill`.
    pub fn memory(length: usize, fill: impl FnOnce(&mut [u8]) -> Result<()>) -> Result<Self> {
        let mut memory = vec![Line([0; ALIGNMENT]); length.div_ceil(ALIGNMENT)];
        // SAFETY: the lines have no gaps and are at least as long.
        let bytes = unsafe { std::slice::from_raw_parts_mut(memory.as_mut_ptr().cast(), length) };
        fill(bytes)?;
        let start = NonNull::new(memory.as_mut_ptr().cast()).ok_or(ErrorKind::InvalidData)?;
        Ok(Self {
            start,
            length,
            memory: Some(memory),
            _file: None,
        })
    }

    pub fn parts(self) -> Parts {
        Parts {
            map: Arc::new(self),
            at: 0,
        }
    }

    fn is_memory(&self) -> bool {
        self.memory.is_some()
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        if self.memory.is_none() {
            faults::forget(self.start.addr().get());
            // SAFETY: mapped with this length, and nothing refers to it any more: each `View`
            // keeps the map alive.
            unsafe { system::unmap(self.start, self.length) };
        }
    }
}

/// Cuts a map into parts that do not overlap.
pub struct Parts {
    map: Arc<Map>,
    at: usize,
}

impl Parts {
    /// The next part, or an error when the file is shorter.
    pub fn next<T: Plain>(&mut self, count: usize) -> Result<View<T>> {
        let damaged = || Error::from(ErrorKind::InvalidData);
        let start = self.at.next_multiple_of(ALIGNMENT);
        let length = count.checked_mul(size_of::<T>()).ok_or_else(damaged)?;
        let end = start.checked_add(length).ok_or_else(damaged)?;
        if end > self.map.length {
            return Err(damaged());
        }
        self.at = end;
        Ok(View {
            // SAFETY: `start` is within the map, or at its end when the part is empty.
            start: unsafe { self.map.start.add(start) }.cast(),
            count,
            map: Some(self.map.clone()),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.at == self.map.length
    }
}

/// A part of a map. Nobody else has access to these bytes.
pub struct View<T> {
    start: NonNull<T>,
    count: usize,
    /// Keeps the memory alive. `None` when the view is empty.
    map: Option<Arc<Map>>,
}

// SAFETY: a view is a slice of plain values that it alone has access to.
unsafe impl<T: Plain> Send for View<T> {}
// SAFETY: as above.
unsafe impl<T: Plain> Sync for View<T> {}

impl<T> Default for View<T> {
    fn default() -> Self {
        Self {
            start: NonNull::dangling(),
            count: 0,
            map: None,
        }
    }
}

impl<T: Plain> View<T> {
    pub fn slice(&self) -> &[T] {
        // SAFETY: `Parts::next` has checked that the values are in the map and aligned, and the
        // map lives as long as this view. The type allows any bits. Nobody changes them: the
        // file is open without letting others write.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.count) }
    }

    /// The whole map that this is a part of.
    #[cfg(target_os = "linux")]
    pub fn place(&self) -> (*const u8, usize) {
        self.map.as_ref().map_or((std::ptr::null(), 0), |map| {
            (map.start.as_ptr().cast_const(), map.length)
        })
    }

    /// Memory that belongs to the process: none for a file.
    pub fn bytes(&self) -> usize {
        match &self.map {
            Some(map) if map.is_memory() => self.count * size_of::<T>(),
            _ => 0,
        }
    }

    /// Bytes of a mapped file.
    pub fn mapped(&self) -> usize {
        self.count * size_of::<T>() - self.bytes()
    }
}

/// A part of a map that is valid text. That is found out once: each name is looked at in each search.
#[derive(Default)]
pub struct Text(View<u8>);

impl Text {
    pub fn new(bytes: View<u8>) -> Result<Self> {
        match str::from_utf8(bytes.slice()) {
            Ok(_) => Ok(Self(bytes)),
            Err(_) => Err(ErrorKind::InvalidData.into()),
        }
    }

    pub fn text(&self) -> &str {
        // SAFETY: checked in `new`, and nobody changes the bytes, see `View::slice`.
        unsafe { str::from_utf8_unchecked(self.0.slice()) }
    }

    pub fn view(&self) -> &View<u8> {
        &self.0
    }
}

/// When a page of a mapped file cannot be read, Windows raises an exception in whatever code reads
/// it, which cannot go on. Before the application ends, a file is left that says so, and the next
/// start reads everything again instead of using the same file once more.
#[cfg(windows)]
mod faults {
    use std::io::{Error, ErrorKind, Result};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::Once;
    use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
    use windows::Win32::Foundation::{CloseHandle, EXCEPTION_IN_PAGE_ERROR, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{
        CREATE_ALWAYS, CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE,
    };
    use windows::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_POINTERS,
    };
    use windows::core::PCWSTR;

    /// A mapped file. Without locks, because the exception can come at any time.
    struct Watched {
        /// 0 when it is free, 1 while it is changed.
        start: AtomicUsize,
        end: AtomicUsize,
        /// The path of the file to leave, with a zero at its end.
        path: AtomicPtr<u16>,
    }

    /// Two for each location while the next file is taken into use: there are few locations.
    static ALL: [Watched; 256] = [const {
        Watched {
            start: AtomicUsize::new(0),
            end: AtomicUsize::new(0),
            path: AtomicPtr::new(std::ptr::null_mut()),
        }
    }; 256];

    pub fn watch(start: usize, length: usize, path: &Path) -> Result<()> {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            // SAFETY: the function stays for as long as the process runs.
            unsafe { AddVectoredExceptionHandler(1, Some(leave)) };
        });
        let take = |watched: &&Watched| {
            let free = watched
                .start
                .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed);
            free.is_ok()
        };
        let watched = ALL.iter().find(take);
        let watched = watched.ok_or(Error::from(ErrorKind::QuotaExceeded))?;
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // Never freed, because an exception could be using it. The few that are needed are short.
        let path = Vec::leak(path).as_mut_ptr();
        watched.path.store(path, Ordering::Relaxed);
        watched.end.store(start + length, Ordering::Relaxed);
        watched.start.store(start, Ordering::Release);
        Ok(())
    }

    pub fn forget(start: usize) {
        for watched in &ALL {
            let _ = watched
                .start
                .compare_exchange(start, 0, Ordering::AcqRel, Ordering::Relaxed);
        }
    }

    /// Leaves the file for the map with this address, if there is one.
    pub fn leave_for(address: usize) {
        for watched in &ALL {
            let start = watched.start.load(Ordering::Acquire);
            if start > 1 && (start..watched.end.load(Ordering::Relaxed)).contains(&address) {
                let path = PCWSTR(watched.path.load(Ordering::Relaxed));
                // SAFETY: the path ends with a zero and is never freed. The handle is new.
                unsafe {
                    let file = CreateFileW(
                        path,
                        GENERIC_WRITE.0,
                        FILE_SHARE_NONE,
                        None,
                        CREATE_ALWAYS,
                        FILE_FLAGS_AND_ATTRIBUTES(0),
                        None,
                    );
                    if let Ok(file) = file {
                        let _ = CloseHandle(file);
                    }
                }
            }
        }
    }

    unsafe extern "system" fn leave(exception: *mut EXCEPTION_POINTERS) -> i32 {
        /// What handles exceptions otherwise is next.
        const CONTINUE_SEARCH: i32 = 0;
        // SAFETY: Windows gives valid records for as long as the call lasts.
        let record = unsafe { &*(*exception).ExceptionRecord };
        if record.ExceptionCode == EXCEPTION_IN_PAGE_ERROR && record.NumberParameters >= 2 {
            // The second one is the address that could not be read.
            leave_for(record.ExceptionInformation[1]);
        }
        CONTINUE_SEARCH
    }
}

#[cfg(not(windows))]
mod faults {
    use std::io::Result;
    use std::path::Path;

    pub fn watch(_start: usize, _length: usize, _path: &Path) -> Result<()> {
        Ok(())
    }

    pub fn forget(_start: usize) {}
}

#[cfg(windows)]
mod system {
    use std::fs::File;
    use std::io::{Error, Result};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::NonNull;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
        PAGE_READONLY, UnmapViewOfFile,
    };
    use windows::core::PCWSTR;

    pub fn map(file: &File, length: usize) -> Result<NonNull<u8>> {
        let file = HANDLE(file.as_raw_handle());
        // SAFETY: the file is open. The new handle belongs to nobody else, and the view stays
        // when it is closed.
        let view = unsafe {
            let mapping = CreateFileMappingW(file, None, PAGE_READONLY, 0, 0, PCWSTR::null())?;
            let _mapping = OwnedHandle::from_raw_handle(mapping.0);
            MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, length)
        };
        NonNull::new(view.Value.cast()).ok_or_else(Error::last_os_error)
    }

    /// # Safety
    /// `start` comes from [`map`], and nothing refers to the memory any more.
    pub unsafe fn unmap(start: NonNull<u8>, _length: usize) {
        let view = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: start.as_ptr().cast(),
        };
        // SAFETY: see above.
        let _ = unsafe { UnmapViewOfFile(view) };
    }
}

/// Enough to develop and measure on Linux.
#[cfg(not(windows))]
mod system {
    use std::ffi::{c_int, c_void};
    use std::fs::File;
    use std::io::{Error, Result};
    use std::os::fd::AsRawFd;
    use std::ptr::NonNull;

    // SAFETY: as declared by POSIX for systems with 64 bits; the standard library links them.
    unsafe extern "C" {
        fn mmap(
            start: *mut c_void,
            length: usize,
            protection: c_int,
            flags: c_int,
            file: c_int,
            offset: i64,
        ) -> *mut c_void;
        fn munmap(start: *mut c_void, length: usize) -> c_int;
    }

    pub fn map(file: &File, length: usize) -> Result<NonNull<u8>> {
        const READ: c_int = 1;
        const SHARED: c_int = 1;
        let file = file.as_raw_fd();
        // SAFETY: the file is open, and the system chooses the place.
        let start = unsafe { mmap(std::ptr::null_mut(), length, READ, SHARED, file, 0) };
        if start.addr() == usize::MAX {
            return Err(Error::last_os_error());
        }
        NonNull::new(start.cast()).ok_or_else(Error::last_os_error)
    }

    /// # Safety
    /// `start` comes from [`map`] with this length, and nothing refers to the memory any more.
    pub unsafe fn unmap(start: NonNull<u8>, length: usize) {
        // SAFETY: see above.
        unsafe { munmap(start.as_ptr().cast(), length) };
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_cannot_be_read_leaves_a_file() {
        let folder = std::env::temp_dir().join(format!("gf-map-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("1.names");
        std::fs::write(&path, [7; 100]).unwrap();
        let map = Map::file(open(&path).unwrap(), 100, &path).unwrap();
        let start = map.start.addr().get();
        faults::leave_for(start - 1);
        faults::leave_for(start + 100);
        assert!(!failure(&path).exists());
        faults::leave_for(start + 99);
        assert!(failure(&path).exists());
        std::fs::remove_file(failure(&path)).unwrap();
        drop(map);
        faults::leave_for(start);
        assert!(!failure(&path).exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The memory of the application is counted without them, see docs/architecture/performance.md.
    #[test]
    fn pages_of_a_mapped_file_are_not_private() {
        use windows::Win32::System::ProcessStatus::{
            PSAPI_WORKING_SET_EX_INFORMATION, QueryWorkingSetEx,
        };
        use windows::Win32::System::Threading::GetCurrentProcess;
        const PAGE: usize = 4096;
        const COUNT: usize = 256;
        let path = std::env::temp_dir().join(format!("gf-pages-{}.names", std::process::id()));
        std::fs::write(&path, vec![7; COUNT * PAGE]).unwrap();
        let map = Map::file(open(&path).unwrap(), COUNT * PAGE, &path).unwrap();
        let copy = Map::memory(COUNT * PAGE, |bytes| {
            bytes.fill(7);
            Ok(())
        });
        // How many are in memory, and how many of them only belong to this process.
        let count = |map: Map| {
            let bytes = map.parts().next::<u8>(COUNT * PAGE).unwrap();
            assert!(bytes.slice().iter().all(|&byte| byte == 7));
            let start = bytes.slice().as_ptr().cast_mut();
            let mut pages = [PSAPI_WORKING_SET_EX_INFORMATION::default(); COUNT];
            for (number, page) in pages.iter_mut().enumerate() {
                page.VirtualAddress = start.wrapping_add(number * PAGE).cast();
            }
            // SAFETY: the structures live until the call returns, which gets their size.
            unsafe {
                let size = size_of_val(&pages) as u32;
                QueryWorkingSetEx(GetCurrentProcess(), pages.as_mut_ptr().cast(), size).unwrap();
            }
            // SAFETY: all bits are valid as a number. Bit 0 says whether the page is in memory,
            // and bit 15 whether other processes can use the same one.
            let flags = pages.map(|page| unsafe { page.VirtualAttributes.Flags });
            let there = flags.iter().filter(|&flags| flags & 1 != 0).count();
            let shared = flags.iter().filter(|&flags| flags & 1 << 15 != 0).count();
            (there, there - shared)
        };
        let (there, private) = count(map);
        assert!(there > COUNT / 2 && private == 0, "{there} {private}");
        let (there, private) = count(copy.unwrap());
        assert!(there > COUNT / 2 && private == there, "{there} {private}");
        std::fs::remove_file(path).unwrap();
    }

    /// Nobody else can change what is mapped.
    #[test]
    fn a_mapped_file_cannot_be_written_to() {
        let path = std::env::temp_dir().join(format!("gf-map-{}.names", std::process::id()));
        std::fs::write(&path, [7; 100]).unwrap();
        let writer = File::options().write(true).open(&path).unwrap();
        assert!(open(&path).is_err());
        drop(writer);
        let map = Map::file(open(&path).unwrap(), 100, &path).unwrap();
        assert!(File::options().write(true).open(&path).is_err());
        assert!(std::fs::rename(&path, path.with_extension("other")).is_err());
        drop(map);
        std::fs::remove_file(path).unwrap();
    }
}
