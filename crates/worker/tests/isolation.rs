//! Runs this program again as the separate process, with functions that misbehave.

// Clippy recognises tests by `#[test]`, which a program with its own `main` does not have.
#![allow(clippy::unwrap_used, clippy::panic)]

use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::CancelToken;
use gf_worker::{Answer, Call, Failure, FilePath, Profile, Services, Workers};
use std::cell::Cell;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const SHORT: Duration = Duration::from_millis(500);
/// Longer than anything here takes on a slow computer.
const LONG: Duration = Duration::from_secs(20);
/// Within which a cancelled call must return, see docs/architecture/modules.md.
const CANCELLED_WITHIN: Duration = Duration::from_millis(200);

macro_rules! call {
    ($call:ident($params:ty) -> $result:ty $(, $limit:expr)?) => {
        enum $call {}
        impl Call for $call {
            const NAME: &'static str = stringify!($call);
            $( const LIMIT: Option<Duration> = $limit; )?
            type Params = $params;
            type Result = $result;
        }
    };
}

call!(Reverse(FilePath) -> FilePath);
call!(Refuse(()) -> ());
call!(Panic(()) -> ());
call!(Abort(()) -> ());
call!(Overflow(u64) -> u64);
call!(CrashWhenUsed(()) -> ());
call!(Hang(()) -> (), Some(SHORT));
call!(HangLong(()) -> ());
call!(Work(()) -> (), Some(Duration::from_millis(1500)));
call!(Count(()) -> u32);
call!(Sleep(u64) -> ());
// Returns a port that is open as long as the process runs.
call!(Port(()) -> u16);
call!(SleepUnlimited(u64) -> (), None);
call!(Print(()) -> ());
call!(Unregistered(()) -> ());
call!(LongText(()) -> String);
// Ends the process soon after the answer.
call!(EndSoon(()) -> ());
#[cfg(windows)]
call!(Write(FilePath) -> bool);
#[cfg(windows)]
call!(Launch(()) -> bool);
#[cfg(windows)]
call!(Allocate(usize) -> ());
#[cfg(windows)]
call!(OpenWindow(()) -> ());
#[cfg(windows)]
call!(UseWindow(()) -> String, None);
// Whether a program started here has the error mode that is given.
#[cfg(windows)]
call!(InheritsErrorMode(u32) -> bool);

#[inline(never)]
fn overflow(depth: u64) -> u64 {
    let room = std::hint::black_box([depth; 512]);
    if depth == u64::MAX {
        return 0;
    }
    overflow(depth + 1) + room[(depth % 512) as usize]
}

fn hang() -> ! {
    loop {
        std::thread::sleep(LONG);
    }
}

fn register(_profile: Profile, services: &mut Services) {
    let calls = std::rc::Rc::new(Cell::new(0));
    services.add::<Reverse>(|_, path| {
        Ok(Answer {
            result: path,
            bytes: vec![7; 3_000_000],
        })
    });
    services.add::<Refuse>(|_, ()| Err(ErrorInfo::new(ErrorCode::Corrupt).at("a.jpg")));
    services.add::<Panic>(|_, ()| panic!("broken function"));
    services.add::<Abort>(|_, ()| std::process::abort());
    services.add::<Overflow>(|_, depth| Ok(overflow(depth).into()));
    let used = calls.clone();
    services.add::<CrashWhenUsed>(move |_, ()| {
        if used.get() > 0 {
            std::process::abort();
        }
        Ok(().into())
    });
    services.add::<Hang>(|_, ()| hang());
    services.add::<HangLong>(|_, ()| hang());
    services.add::<Work>(|task, ()| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            task.alive();
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(().into())
    });
    services.add::<Count>(move |_, ()| {
        calls.set(calls.get() + 1);
        Ok(calls.get().into())
    });
    services.add::<Sleep>(|_, ms| {
        std::thread::sleep(Duration::from_millis(ms));
        Ok(().into())
    });
    services.add::<SleepUnlimited>(|_, ms| {
        std::thread::sleep(Duration::from_millis(ms));
        Ok(().into())
    });
    services.add::<Port>(|_, ()| {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::mem::forget(listener);
        Ok(port.into())
    });
    services.add::<Print>(|_, ()| {
        // Where the pipes were; other systems only run the tests and leave them in place.
        #[cfg(windows)]
        {
            println!("text of a library");
            windows_only::print_from_c();
        }
        Ok(().into())
    });
    services.add::<LongText>(|_, ()| Ok("a".repeat(17 << 20).into()));
    services.add::<EndSoon>(|_, ()| {
        std::thread::spawn(|| {
            std::thread::sleep(SHORT / 5);
            std::process::exit(0);
        });
        Ok(().into())
    });
    #[cfg(windows)]
    windows_only::register(services);
    #[cfg(windows)]
    services.add::<Write>(|_, path| Ok(std::fs::write(path.0, "changed").is_ok().into()));
    #[cfg(windows)]
    services.add::<Launch>(|_, ()| {
        Ok(Command::new("cmd")
            .args(["/c", "exit"])
            .spawn()
            .is_ok()
            .into())
    });
    #[cfg(windows)]
    services.add::<Allocate>(|_, size| {
        std::hint::black_box(vec![1_u8; size]);
        Ok(().into())
    });
}

fn workers(most: usize) -> Workers {
    of(Profile::Files, most)
}

fn of(profile: Profile, most: usize) -> Workers {
    Workers::new(profile, most).program(std::env::current_exe().unwrap())
}

fn go<C: Call>(workers: &Workers, params: C::Params) -> Result<C::Result, Failure> {
    let answer = workers.call::<C>(&params, &CancelToken::new());
    answer.map(|answer| answer.result)
}

fn is_open(port: u16) -> bool {
    TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok()
}

fn wait_until_closed(port: u16) -> Duration {
    let start = Instant::now();
    while is_open(port) {
        assert!(start.elapsed() < LONG, "the process still runs");
        std::thread::sleep(Duration::from_millis(20));
    }
    start.elapsed()
}

fn not_unicode() -> FilePath {
    #[cfg(windows)]
    let name: std::ffi::OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0xD800, 0x61]);
    #[cfg(not(windows))]
    let name: std::ffi::OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![0xFF, 0x61]);
    assert!(name.to_str().is_none());
    FilePath(name.into())
}

fn a_call_returns_its_result_and_binary_contents() {
    for profile in [Profile::Files, Profile::Extensions] {
        let workers = of(profile, 1);
        for path in [FilePath("D:\\工作\\图片.jpg".into()), not_unicode()] {
            let answer = workers.call::<Reverse>(&path, &CancelToken::new()).unwrap();
            assert_eq!(answer.result, path);
            assert_eq!(answer.bytes, vec![7; 3_000_000]);
        }
        go::<Print>(&workers, ()).unwrap();
        assert_eq!(go::<Count>(&workers, ()).unwrap(), 1);
    }
}

fn an_error_or_panic_ends_only_the_call() {
    let workers = workers(1);
    assert_eq!(go::<Count>(&workers, ()).unwrap(), 1);
    let refused = |failure| match failure {
        Err(Failure::Refused(error)) => error,
        other => panic!("{other:?}"),
    };
    let error = refused(go::<Refuse>(&workers, ()));
    assert_eq!(error, ErrorInfo::new(ErrorCode::Corrupt).at("a.jpg"));
    let error = refused(go::<Panic>(&workers, ()));
    assert_eq!(error.code, ErrorCode::Internal);
    let error = refused(go::<Unregistered>(&workers, ()));
    assert_eq!(error.code, ErrorCode::UnknownCommand);
    let error = refused(go::<LongText>(&workers, ()).map(|_| ()));
    assert_eq!(error.code, ErrorCode::TooLarge);
    // The same process as before.
    assert_eq!(go::<Count>(&workers, ()).unwrap(), 2);
}

fn a_crash_is_reported_and_the_next_call_works() {
    for profile in [Profile::Files, Profile::Extensions] {
        let workers = of(profile, 1);
        let start = Instant::now();
        assert!(matches!(go::<Abort>(&workers, ()), Err(Failure::Crashed)));
        assert!(matches!(go::<Overflow>(&workers, 0), Err(Failure::Crashed)));
        // No crash report or dialog holds it up.
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(go::<Count>(&workers, ()).unwrap(), 1);
    }
}

fn a_crash_caused_by_an_earlier_call_is_not_blamed_on_the_next() {
    let workers = workers(1);
    go::<Count>(&workers, ()).unwrap();
    go::<CrashWhenUsed>(&workers, ()).unwrap();

    // Calls that belong together cannot be repeated one by one; their caller begins again.
    go::<Count>(&workers, ()).unwrap();
    let cancel = CancelToken::new();
    let mut worker = workers.reserve(&cancel).unwrap();
    assert!(worker.used());
    let crash = worker.call::<CrashWhenUsed>(&(), &cancel);
    assert!(matches!(crash, Err(Failure::Crashed)));
    drop(worker);
    go::<Count>(&workers, ()).unwrap();
    let mut worker = workers.reserve_new(&cancel).unwrap();
    assert!(!worker.used());
    worker.call::<CrashWhenUsed>(&(), &cancel).unwrap();
    assert!(worker.used());
}

fn a_process_that_ended_while_idle_is_replaced() {
    let workers = workers(1);
    go::<EndSoon>(&workers, ()).unwrap();
    std::thread::sleep(SHORT);
    let worker = workers.reserve(&CancelToken::new()).unwrap();
    assert!(!worker.used());
}

fn a_hanging_call_ends_after_its_limit() {
    let workers = workers(1);
    let start = Instant::now();
    assert!(matches!(go::<Hang>(&workers, ()), Err(Failure::NoAnswer)));
    assert!(start.elapsed() >= SHORT && start.elapsed() < LONG);
    assert_eq!(go::<Count>(&workers, ()).unwrap(), 1);
}

fn progress_extends_the_limit() {
    go::<Work>(&workers(1), ()).unwrap();
}

fn cancelling_stops_a_running_and_a_waiting_call() {
    let workers = workers(1);
    // The process has started, so that the time measured is that of the cancellation.
    let port = go::<Port>(&workers, ()).unwrap();
    let cancel = CancelToken::new();
    let (send, ended) = mpsc::channel();
    for _ in 0..2 {
        let (workers, cancel, send) = (workers.clone(), cancel.clone(), send.clone());
        std::thread::spawn(move || {
            let failure = workers.call::<HangLong>(&(), &cancel).map(|_| ());
            send.send((failure, Instant::now())).unwrap();
        });
    }
    std::thread::sleep(SHORT);
    let start = Instant::now();
    cancel.cancel();
    for _ in 0..2 {
        let (result, end) = ended.recv_timeout(LONG).unwrap();
        assert!(matches!(result, Err(Failure::Cancelled)), "{result:?}");
        let took = end.duration_since(start);
        assert!(took < CANCELLED_WITHIN, "{took:?}");
    }
    wait_until_closed(port);
    assert_eq!(go::<Count>(&workers, ()).unwrap(), 1);
}

fn nothing_begins_after_a_cancellation() {
    let workers = workers(1);
    let cancel = CancelToken::new();
    let mut worker = workers.reserve(&cancel).unwrap();
    cancel.cancel();
    let result = worker.call::<Count>(&(), &cancel);
    assert!(matches!(result, Err(Failure::Cancelled)));
    // The process was not told about it and can go on.
    let count = worker.call::<Count>(&(), &CancelToken::new());
    assert_eq!(count.unwrap().result, 1);
}

fn calls_run_side_by_side_up_to_the_limit() {
    let workers = workers(2);
    let start = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| go::<Sleep>(&workers, 1000).unwrap());
        }
    });
    let took = start.elapsed();
    assert!(took >= Duration::from_secs(2), "{took:?}");
    assert!(took < Duration::from_millis(3900), "{took:?}");
}

fn a_reserved_process_belongs_to_one_user() {
    let workers = workers(2);
    let cancel = CancelToken::new();
    let mut menu = workers.reserve(&cancel).unwrap();
    let id = menu.process_id();
    for expected in 1..4 {
        let count = menu.call::<Count>(&(), &cancel).unwrap().result;
        assert_eq!(count, expected);
        // Another process answers.
        assert_eq!(go::<Count>(&workers, ()).unwrap(), expected);
    }
    assert_eq!(menu.process_id(), id);
    let crash = menu.call::<Abort>(&(), &cancel);
    assert!(matches!(crash, Err(Failure::Crashed)));
    assert_eq!(menu.process_id(), None);
    let after = menu.call::<Count>(&(), &cancel);
    assert!(matches!(after, Err(Failure::Crashed)));
    drop(menu);
    // Its place is free again.
    let _both = [(); 2].map(|()| workers.reserve(&cancel).unwrap());
}

fn idle_processes_end() {
    let brief = workers(1).idle_for(SHORT);
    let port = go::<Port>(&brief, ()).unwrap();
    assert!(is_open(port));
    wait_until_closed(port);
    assert_eq!(go::<Count>(&brief, ()).unwrap(), 1);

    let kept = workers(1);
    let port = go::<Port>(&kept, ()).unwrap();
    drop(kept);
    wait_until_closed(port);
}

fn a_program_that_does_not_start_is_an_error() {
    let workers = workers(1).program("/nowhere/goodfiles-worker".into());
    // Starts, but is not ours, like a process that could not be prepared.
    let other = if cfg!(windows) {
        std::env::var("COMSPEC").unwrap()
    } else {
        "/bin/false".to_owned()
    };
    for workers in [workers.clone(), workers.program(other.into())] {
        let failure = go::<Count>(&workers, ()).unwrap_err();
        assert!(matches!(failure, Failure::NotStarted(_)));
        assert_eq!(ErrorInfo::from(failure).code, ErrorCode::Unavailable);
    }
}

/// Starts this program as an application that ends without warning during a call.
fn end_application(during: &str) -> u16 {
    let mut application = Command::new(std::env::current_exe().unwrap())
        .args(["application", during])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut port = String::new();
    let mut output = std::io::BufReader::new(application.stdout.take().unwrap());
    std::io::BufRead::read_line(&mut output, &mut port).unwrap();
    std::thread::sleep(SHORT);
    let port = port.trim().parse().unwrap();
    assert!(is_open(port));
    application.kill().unwrap();
    application.wait().unwrap();
    port
}

fn application(during: &str) {
    let workers = workers(1);
    println!("{}", go::<Port>(&workers, ()).unwrap());
    let _ = match during {
        "hang" => go::<HangLong>(&workers, ()),
        _ => go::<SleepUnlimited>(&workers, 4000),
    };
}

fn processes_end_with_the_application() {
    wait_until_closed(end_application("hang"));
    // A command that the user started is finished first.
    let port = end_application("command");
    std::thread::sleep(Duration::from_millis(2000));
    assert!(is_open(port));
    wait_until_closed(port);
}

#[cfg(windows)]
fn probe() {
    let folder = std::env::temp_dir();
    let disk = folder.join("probe.vhd");
    let script = folder.join("probe.txt");
    std::fs::write(&script, format!("create vdisk file=\"{}\" maximum=64 type=fixed\r\nattach vdisk\r\ncreate partition primary\r\nformat fs=exfat quick\r\nassign letter=X\r\n", disk.display())).unwrap();
    let out = Command::new("diskpart")
        .arg("/s")
        .arg(&script)
        .output()
        .unwrap();
    println!("{}", String::from_utf8_lossy(&out.stdout));
    let files = workers(1);
    println!("PROBE exfat own {:?}", std::fs::write("X:\\b.txt", "x"));
    println!(
        "PROBE exfat existing {:?}",
        go::<Write>(&files, FilePath("X:\\b.txt".into()))
    );
    println!(
        "PROBE exfat {:?}",
        go::<Write>(&files, FilePath("X:\\a.txt".into()))
    );
    let temp = folder
        .join("probe-share.txt")
        .to_string_lossy()
        .replacen(":", "$", 1);
    let share = format!("\\\\localhost\\{temp}");
    println!("PROBE share {share} own {:?}", std::fs::write(&share, "x"));
    println!(
        "PROBE share {:?}",
        go::<Write>(&files, FilePath(share.into()))
    );
}

#[cfg(windows)]
fn the_files_process_has_few_rights() {
    let path = std::env::temp_dir().join(format!("gf-worker-{}.txt", std::process::id()));
    std::fs::write(&path, "original").unwrap();
    let files = workers(1);
    assert!(!go::<Write>(&files, FilePath(path.clone())).unwrap());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
    assert!(!go::<Write>(&files, FilePath(path.with_extension("new"))).unwrap());
    assert!(!go::<Launch>(&files, ()).unwrap());
    go::<Allocate>(&files, 1 << 30).unwrap();
    let enormous = go::<Allocate>(&files, 3 << 30);
    assert!(matches!(enormous, Err(Failure::Crashed)), "{enormous:?}");

    // The checks above can succeed where they are allowed.
    let extensions = of(Profile::Extensions, 1);
    assert!(go::<Write>(&extensions, FilePath(path.clone())).unwrap());
    assert!(go::<Launch>(&extensions, ()).unwrap());
    std::fs::remove_file(path).unwrap();
}

/// A menu lives across calls on the thread that built it, and its windows get messages.
#[cfg(windows)]
fn extensions_find_what_they_need() {
    let workers = of(Profile::Extensions, 1);
    let cancel = CancelToken::new();
    let mut menu = workers.reserve(&cancel).unwrap();
    menu.call::<OpenWindow>(&(), &cancel).unwrap();
    std::thread::sleep(SHORT);
    let text = menu.call::<UseWindow>(&(), &cancel).unwrap().result;
    assert_eq!(text, "图片");
    drop(menu);

    let ours = windows_only::error_mode();
    assert!(go::<InheritsErrorMode>(&workers, ours).unwrap());
}

#[cfg(windows)]
mod windows_only {
    use super::*;
    use std::cell::RefCell;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::System::Diagnostics::Debug::GetErrorMode;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, HWND_MESSAGE, PostMessageW, RegisterClassW, WM_APP,
        WNDCLASSW,
    };
    use windows::core::{HSTRING, w};

    thread_local! {
        static MESSAGES: Cell<u32> = const { Cell::new(0) };
        static OBJECT: RefCell<Option<IShellLinkW>> = const { RefCell::new(None) };
    }

    // SAFETY: As declared in <stdio.h>.
    unsafe extern "C" {
        fn puts(text: *const std::ffi::c_char) -> i32;
        fn fflush(stream: *mut std::ffi::c_void) -> i32;
    }

    pub fn print_from_c() {
        // SAFETY: The text ends with a zero; no stream means all of them.
        unsafe {
            assert!(puts(c"text of a C library".as_ptr()) >= 0);
            assert_eq!(fflush(std::ptr::null_mut()), 0);
        }
    }

    pub fn error_mode() -> u32 {
        // SAFETY: Only reads a value.
        unsafe { GetErrorMode() }
    }

    unsafe extern "system" fn receive(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if message == WM_APP {
            MESSAGES.set(MESSAGES.get() + 1);
        }
        // SAFETY: The parameters are those that Windows passed.
        unsafe { DefWindowProcW(window, message, w, l) }
    }

    pub fn register(services: &mut Services) {
        services.add::<OpenWindow>(|_, ()| {
            let class = WNDCLASSW {
                lpfnWndProc: Some(receive),
                lpszClassName: w!("gf-worker-test"),
                ..Default::default()
            };
            // SAFETY: The class and its function live as long as the process.
            unsafe {
                assert_ne!(RegisterClassW(&class), 0);
                let window = CreateWindowExW(
                    Default::default(),
                    class.lpszClassName,
                    None,
                    Default::default(),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
                .unwrap();
                PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0)).unwrap();
                let object: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                object.SetDescription(&HSTRING::from("图片")).unwrap();
                OBJECT.set(Some(object));
            }
            // Not before the call has ended.
            assert_eq!(MESSAGES.get(), 0);
            Ok(().into())
        });
        services.add::<UseWindow>(|_, ()| {
            assert_eq!(MESSAGES.get(), 1);
            let mut text = [0; 64];
            OBJECT.with_borrow(|object| {
                // SAFETY: Same thread as above; the length of the text is passed along.
                unsafe { object.as_ref().unwrap().GetDescription(&mut text) }.unwrap();
            });
            let length = text.iter().position(|&unit| unit == 0).unwrap();
            Ok(String::from_utf16(&text[..length]).unwrap().into())
        });
        services.add::<InheritsErrorMode>(|_, expected| {
            let mut started = Command::new(std::env::current_exe().unwrap());
            let status = started.arg("error-mode").status().unwrap();
            Ok((status.code() == Some(expected.cast_signed())).into())
        });
    }
}

macro_rules! tests {
    ($($(#[$on:meta])* $test:ident),* $(,)?) => {
        [$($(#[$on])* (stringify!($test), $test as fn())),*]
    };
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["files" | "extensions"] => return gf_worker::run(register),
        #[cfg(windows)]
        ["error-mode"] => std::process::exit(windows_only::error_mode().cast_signed()),
        ["application", during] => {
            application(during);
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let tests = tests![
        a_call_returns_its_result_and_binary_contents,
        an_error_or_panic_ends_only_the_call,
        a_crash_is_reported_and_the_next_call_works,
        a_crash_caused_by_an_earlier_call_is_not_blamed_on_the_next,
        a_process_that_ended_while_idle_is_replaced,
        a_hanging_call_ends_after_its_limit,
        progress_extends_the_limit,
        cancelling_stops_a_running_and_a_waiting_call,
        nothing_begins_after_a_cancellation,
        calls_run_side_by_side_up_to_the_limit,
        a_reserved_process_belongs_to_one_user,
        idle_processes_end,
        a_program_that_does_not_start_is_an_error,
        processes_end_with_the_application,
        #[cfg(windows)]
        probe,
        #[cfg(windows)]
        the_files_process_has_few_rights,
        #[cfg(windows)]
        extensions_find_what_they_need,
    ];
    let filter = args.iter().find(|arg| !arg.starts_with('-'));
    let mut failed = false;
    // One after another, because some measure time.
    for (name, test) in tests {
        if filter.is_some_and(|filter| !name.contains(filter.as_str())) {
            continue;
        }
        let start = Instant::now();
        let passed = std::panic::catch_unwind(test).is_ok();
        failed |= !passed;
        let result = if passed { "ok" } else { "FAILED" };
        println!(
            "test {name} ... {result} ({} ms)",
            start.elapsed().as_millis()
        );
    }
    ExitCode::from(u8::from(failed))
}
