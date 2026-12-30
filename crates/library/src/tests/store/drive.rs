//! A drive that cannot read some parts of a file.

use rusqlite::ffi;
use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ops::Range;
use std::sync::OnceLock;

thread_local! {
    /// The end of the name of a file, and the bytes of it that this thread cannot read.
    static BAD: RefCell<Option<(&'static str, Range<i64>)>> = const { RefCell::new(None) };
}

type Open = unsafe extern "C" fn(
    *mut ffi::sqlite3_vfs,
    *const c_char,
    *mut ffi::sqlite3_file,
    c_int,
    *mut c_int,
) -> c_int;

static OPEN: OnceLock<Open> = OnceLock::new();
static METHODS: OnceLock<ffi::sqlite3_io_methods> = OnceLock::new();
/// The same with `read` of this module.
static MINE: OnceLock<ffi::sqlite3_io_methods> = OnceLock::new();

/// Runs `act` while SQLite fails to read these bytes, as with a bad sector.
pub fn with_bad<T>(file: &'static str, bytes: Range<i64>, act: impl FnOnce() -> T) -> T {
    OPEN.get_or_init(|| {
        // SAFETY: SQLite never frees its default file system, and the copy exists for ever.
        unsafe {
            ffi::sqlite3_initialize();
            let real = *ffi::sqlite3_vfs_find(std::ptr::null());
            let mine = Box::new(ffi::sqlite3_vfs {
                zName: c"bad".as_ptr(),
                xOpen: Some(open),
                ..real
            });
            ffi::sqlite3_vfs_register(Box::leak(mine), 1);
            real.xOpen.unwrap()
        }
    });
    BAD.set(Some((file, bytes)));
    let result = act();
    BAD.set(None);
    result
}

unsafe extern "C" fn open(
    vfs: *mut ffi::sqlite3_vfs,
    name: *const c_char,
    file: *mut ffi::sqlite3_file,
    flags: c_int,
    out: *mut c_int,
) -> c_int {
    let real = OPEN.get().unwrap();
    // SAFETY: passes on what SQLite gave. Its file is complete when this succeeds.
    unsafe {
        let result = real(vfs, name, file, flags, out);
        let is_bad = !name.is_null()
            && BAD.with_borrow(|bad| {
                let name = CStr::from_ptr(name).to_string_lossy();
                bad.as_ref().is_some_and(|(end, _)| name.ends_with(end))
            });
        if result == ffi::SQLITE_OK && is_bad {
            let methods = METHODS.get_or_init(|| *(*file).pMethods);
            (*file).pMethods = MINE.get_or_init(|| ffi::sqlite3_io_methods {
                xRead: Some(read),
                ..*methods
            });
        }
        result
    }
}

unsafe extern "C" fn read(
    file: *mut ffi::sqlite3_file,
    to: *mut c_void,
    count: c_int,
    at: i64,
) -> c_int {
    let is_bad = BAD.with_borrow(|bad| {
        let bad = bad.as_ref();
        bad.is_some_and(|(_, bytes)| at < bytes.end && bytes.start < at + i64::from(count))
    });
    if is_bad {
        return ffi::SQLITE_IOERR_READ;
    }
    let real = METHODS.get().and_then(|methods| methods.xRead).unwrap();
    // SAFETY: passes on what SQLite gave.
    unsafe { real(file, to, count, at) }
}
