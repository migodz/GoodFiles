//! Reports about crashes. They stay in the data folder and are never sent.
//!
//! A report says when, which version, what kind of failure and how far the application had come.
//! Never a message, a path or a name, because these can contain what belongs to the person.

use serde::Serialize;
use std::ffi::c_void;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicPtr, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, TryLockError};
use std::thread::Thread;
use std::time::{Duration, Instant};
use windows::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, LPTOP_LEVEL_EXCEPTION_FILTER, SetUnhandledExceptionFilter,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::SystemInformation::GetSystemTime;
use windows::core::w;

/// The oldest go first. Each has a few hundred bytes.
const MOST_KEPT: usize = 10;
/// What fails again and again says nothing new.
const MOST_IN_ONE_RUN: u32 = 5;
/// A process that has crashed waits this long for its report at most.
const PATIENCE: Duration = Duration::from_secs(2);
/// `EXCEPTION_CONTINUE_SEARCH`: Windows goes on as if nobody had looked.
const NOT_HANDLED: i32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum Cause {
    /// An error in our own code that it found itself.
    Panic,
    /// An error that Windows found in this process, also in an extension of another program.
    Exception,
    /// The interface has stopped several times in a row.
    Interface,
}

#[derive(Serialize)]
struct Report<'a> {
    /// UTC.
    time: &'a str,
    version: &'static str,
    /// Build number of Windows.
    windows: Option<String>,
    cause: Cause,
    /// Of Windows, or the exit code of the process that shows the interface.
    code: Option<String>,
    /// Distance from the beginning of the program. `None` outside of it.
    place: Option<String>,
    /// What the application was doing or waiting for.
    step: &'static str,
}

static STEP: Mutex<&str> = Mutex::new("start");
static WRITTEN: AtomicU32 = AtomicU32::new(0);
/// Whoever writes or deletes.
static FOLDER: Mutex<()> = Mutex::new(());

/// What the application does from now on, for a report. Not for anything that varies.
pub fn reaches(step: &'static str) {
    *STEP.lock().unwrap_or_else(|e| e.into_inner()) = step;
}

/// Watches this process until it ends. Reports go to `reports` in the data folder.
pub fn watch(data: &Path) {
    let folder = data.join("reports");
    // Ready before anything fails: a thread that has crashed may have no stack left, and may
    // hold what others need to start a thread or to get memory.
    let writer = std::thread::spawn(move || {
        loop {
            std::thread::park();
            if REQUEST.state.load(Ordering::Acquire) == ASKED {
                let _ = write(&folder, REQUEST.cause(), REQUEST.code(), REQUEST.place());
                REQUEST.state.store(IDLE, Ordering::Release);
            }
        }
    });
    if WRITER.set(writer.thread().clone()).is_err() {
        return;
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        REQUEST.send(Cause::Panic, 0, 0);
        before(panic);
    }));
    // SAFETY: a plain call with a function that lives as long as the process.
    let before = unsafe { SetUnhandledExceptionFilter(Some(crashed)) };
    if let Some(before) = before {
        OTHER_FILTER.store(before as *mut c_void, Ordering::Release);
    }
}

/// Reports what the application itself has survived, without waiting for the disk.
pub fn interface_failed(code: Option<u32>) {
    let folder = gf_runtime::data_folder().join("reports");
    std::thread::spawn(move || write(&folder, Cause::Interface, code, None));
}

static WRITER: OnceLock<Thread> = OnceLock::new();
/// The filter that was there before ours.
static OTHER_FILTER: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

const IDLE: u8 = 0;
const FILLING: u8 = 1;
const ASKED: u8 = 2;

/// From a thread that fails to the one that writes. Takes no memory and no lock.
struct Request {
    state: AtomicU8,
    cause: AtomicU8,
    code: AtomicU32,
    address: AtomicUsize,
}

static REQUEST: Request = Request {
    state: AtomicU8::new(IDLE),
    cause: AtomicU8::new(0),
    code: AtomicU32::new(0),
    address: AtomicUsize::new(0),
};

impl Request {
    /// Waits for the report. The first one counts when several threads fail at once.
    fn send(&self, cause: Cause, code: u32, address: usize) {
        let Some(writer) = WRITER.get() else { return };
        let (free, taken) = (Ordering::Acquire, Ordering::Relaxed);
        if self
            .state
            .compare_exchange(IDLE, FILLING, free, taken)
            .is_err()
        {
            return;
        }
        self.cause.store(cause as u8, Ordering::Relaxed);
        self.code.store(code, Ordering::Relaxed);
        self.address.store(address, Ordering::Relaxed);
        self.state.store(ASKED, Ordering::Release);
        writer.unpark();
        let until = Instant::now() + PATIENCE;
        while self.state.load(Ordering::Acquire) == ASKED && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn cause(&self) -> Cause {
        match self.cause.load(Ordering::Relaxed) == Cause::Panic as u8 {
            true => Cause::Panic,
            false => Cause::Exception,
        }
    }

    fn code(&self) -> Option<u32> {
        Some(self.code.load(Ordering::Relaxed)).filter(|&code| code != 0)
    }

    fn place(&self) -> Option<usize> {
        within_program(self.address.load(Ordering::Relaxed))
    }
}

unsafe extern "system" fn crashed(what: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: Windows passes live pointers, which are checked nevertheless.
    let record = unsafe { what.as_ref().and_then(|what| what.ExceptionRecord.as_ref()) };
    if let Some(record) = record {
        let code = record.ExceptionCode.0 as u32;
        REQUEST.send(Cause::Exception, code, record.ExceptionAddress as usize);
    }
    let other = OTHER_FILTER.load(Ordering::Acquire);
    // SAFETY: null or the filter that Windows gave back, whose type is the same.
    let other: LPTOP_LEVEL_EXCEPTION_FILTER = unsafe { std::mem::transmute(other) };
    // SAFETY: called the way Windows would call it.
    other.map_or(NOT_HANDLED, |other| unsafe { other(what) })
}

/// Distance of an address from the beginning of the program, unless it is in a library.
fn within_program(address: usize) -> Option<usize> {
    let mut memory = MEMORY_BASIC_INFORMATION::default();
    let size = size_of::<MEMORY_BASIC_INFORMATION>();
    // SAFETY: plain calls, which look at the address without reading there; `memory` lives until
    // they return.
    let (known, program) = unsafe {
        let known = VirtualQuery(Some(address as *const c_void), &mut memory, size);
        (known, GetModuleHandleW(None).ok()?)
    };
    let own = known != 0 && memory.AllocationBase == program.0;
    own.then(|| address - program.0 as usize)
}

/// Writes one report, unless there are enough.
fn write(
    folder: &Path,
    cause: Cause,
    code: Option<u32>,
    place: Option<usize>,
) -> std::io::Result<()> {
    let _one = FOLDER.lock().unwrap_or_else(|e| e.into_inner());
    if WRITTEN.fetch_add(1, Ordering::Relaxed) >= MOST_IN_ONE_RUN {
        return Ok(());
    }
    let step = match STEP.try_lock() {
        Ok(step) => *step,
        Err(TryLockError::Poisoned(step)) => *step.into_inner(),
        // By the thread that has crashed.
        Err(TryLockError::WouldBlock) => "unknown",
    };
    let time = now();
    let report = Report {
        time: &time,
        version: env!("CARGO_PKG_VERSION"),
        windows: windows_build(),
        cause,
        code: code.map(|code| format!("0x{code:08X}")),
        place: place.map(|place| format!("0x{place:X}")),
        step,
    };
    let text = serde_json::to_vec_pretty(&report)?;
    std::fs::create_dir_all(folder)?;
    let mut file = create(folder, &time)?;
    file.write_all(&text)?;
    file.sync_all()?;
    remove(folder, MOST_KEPT);
    Ok(())
}

/// Names in the order of time, also within a second.
fn create(folder: &Path, time: &str) -> std::io::Result<std::fs::File> {
    let time = time.replace(['-', ':'], "");
    let mut number = 0;
    loop {
        let file = folder.join(format!("{time}-{number}.json"));
        match std::fs::File::create_new(file) {
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && number < 9 => {
                number += 1;
            }
            result => return result,
        }
    }
}

/// Deletes all but the newest `keep` reports, and nothing else.
fn remove(folder: &Path, keep: usize) {
    let mut all = reports(folder);
    all.sort();
    for file in all.iter().rev().skip(keep) {
        let _ = std::fs::remove_file(file);
    }
}

fn reports(folder: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.map(|file| file.path());
    files
        .filter(|file| file.extension().is_some_and(|it| it == "json"))
        .collect()
}

fn now() -> String {
    // SAFETY: a plain call.
    let now = unsafe { GetSystemTime() };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}

fn windows_build() -> Option<String> {
    let mut text = [0u16; 16];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the buffer and its size belong together, and only a text is accepted.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("Software\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let text = String::from_utf16_lossy(text.split(|&unit| unit == 0).next()?);
    (read.is_ok() && !text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::process::Command;
    use windows::Win32::System::Diagnostics::Debug::RaiseException;

    struct Data(PathBuf);

    impl Data {
        fn new(test: &str) -> Self {
            let name = format!("goodfiles-reports-{test}-{}", std::process::id());
            let data = std::env::temp_dir().join(name);
            // Of an earlier run that was ended.
            let _ = std::fs::remove_dir_all(&data);
            Self(data)
        }

        fn reports(&self) -> Vec<Value> {
            let mut files = reports(&self.0.join("reports"));
            files.sort();
            let read = |file| serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
            files.into_iter().map(read).collect()
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const FAILS: &str = "GOODFILES_TEST_FAILS";
    /// A filter that was there before ours still decides what happens.
    const ENDED: i32 = 77;
    const SECRET: &str = "C:\\文件\\secret.txt";

    unsafe extern "system" fn end(_: *const EXCEPTION_POINTERS) -> i32 {
        std::process::exit(ENDED);
    }

    /// The application that fails: this very test, started once more.
    fn fail(how: &str, data: &Path) -> ! {
        // SAFETY: a plain call. Windows would offer to look for the error, and wait.
        unsafe { SetUnhandledExceptionFilter(Some(end)) };
        watch(data);
        reaches("a test");
        match how {
            "panic" => {
                // One that a worker survives, and then the last one.
                for number in 0..20 {
                    let _ = std::thread::spawn(move || panic!("{SECRET} {number}")).join();
                }
                panic!("{SECRET}");
            }
            // SAFETY: what a wrong access does.
            _ => unsafe { RaiseException(0xC000_0005, 1, None) },
        }
        std::process::exit(0);
    }

    #[test]
    fn a_process_that_crashes_leaves_a_report_without_anything_personal() {
        if let Some(how) = std::env::var_os(FAILS) {
            let data = std::env::var_os("GOODFILES_DATA").unwrap();
            fail(&how.to_string_lossy(), Path::new(&data));
        }
        let test =
            "reports::tests::a_process_that_crashes_leaves_a_report_without_anything_personal";
        let run = |how: &str| {
            let data = Data::new(how);
            let ended = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", test])
                .env(FAILS, how)
                .env("GOODFILES_DATA", &data.0)
                .output()
                .unwrap();
            (data, ended.status.code())
        };
        let (data, code) = run("exception");
        assert_eq!(code, Some(ENDED));
        let [report] = &data.reports()[..] else {
            panic!("one report")
        };
        assert_eq!(report["cause"], "exception");
        assert_eq!(report["code"], "0xC0000005");
        assert_eq!(report["step"], "a test");
        assert_eq!(report["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(report["time"].as_str().unwrap().len(), 20);

        let (data, code) = run("panic");
        assert_ne!(code, Some(0));
        let reports = data.reports();
        assert_eq!(reports.len(), MOST_IN_ONE_RUN as usize);
        for report in reports {
            assert_eq!(report["cause"], "panic");
            let text = report.to_string();
            assert!(!text.contains("secret") && !text.contains('\\'), "{text}");
            assert!(text.len() < 1000);
        }
    }

    #[test]
    fn only_the_newest_reports_are_kept() {
        let data = Data::new("kept");
        let folder = data.0.join("reports");
        std::fs::create_dir_all(&folder).unwrap();
        for hour in 0..15 {
            create(&folder, &format!("2026-01-02T{hour:02}:00:00Z")).unwrap();
        }
        create(&folder, "2026-01-02T14:00:00Z").unwrap();
        remove(&folder, MOST_KEPT);
        let mut left = reports(&folder);
        left.sort();
        let name = |file: &PathBuf| file.file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(left.len(), MOST_KEPT);
        assert_eq!(name(&left[0]), "20260102T060000Z-0.json");
        assert_eq!(name(&left[9]), "20260102T140000Z-1.json");

        let other = folder.join("notes.txt");
        std::fs::write(&other, "").unwrap();
        remove(&folder, 0);
        assert!(reports(&folder).is_empty() && other.exists());
    }

    #[test]
    fn a_place_is_known_only_within_the_program() {
        let own = within_program as fn(usize) -> Option<usize> as usize;
        assert!(within_program(own).is_some_and(|place| place > 0 && place < own));
        let on_the_heap = Box::new(0u8);
        assert_eq!(within_program(&raw const *on_the_heap as usize), None);
        assert_eq!(within_program(0), None);
    }
}
