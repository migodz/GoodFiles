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
#[cfg(windows)]
call!(Write(FilePath) -> bool);
#[cfg(windows)]
call!(Launch(()) -> bool);
#[cfg(windows)]
call!(Allocate(usize) -> ());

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
        println!("text of a library");
        Ok(().into())
    });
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

fn a_call_returns_its_result_and_binary_contents() {
    for profile in [Profile::Files, Profile::Extensions] {
        let workers = of(profile, 1);
        let path = FilePath("D:\\工作\\图片.jpg".into());
        let answer = workers.call::<Reverse>(&path, &CancelToken::new()).unwrap();
        assert_eq!(answer.result, path);
        assert_eq!(answer.bytes, vec![7; 3_000_000]);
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
    // The same process as before.
    assert_eq!(go::<Count>(&workers, ()).unwrap(), 2);
}

fn a_crash_is_reported_and_the_next_call_works() {
    let workers = workers(1);
    for _ in 0..2 {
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

fn a_missing_program_is_an_error() {
    let workers = workers(1).program("/nowhere/goodfiles-worker".into());
    for _ in 0..2 {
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

macro_rules! tests {
    ($($(#[$on:meta])* $test:ident),* $(,)?) => {
        [$($(#[$on])* (stringify!($test), $test as fn())),*]
    };
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["files" | "extensions"] => return gf_worker::run(register),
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
        a_hanging_call_ends_after_its_limit,
        progress_extends_the_limit,
        cancelling_stops_a_running_and_a_waiting_call,
        calls_run_side_by_side_up_to_the_limit,
        a_reserved_process_belongs_to_one_user,
        idle_processes_end,
        a_missing_program_is_an_error,
        processes_end_with_the_application,
        #[cfg(windows)]
        the_files_process_has_few_rights,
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
