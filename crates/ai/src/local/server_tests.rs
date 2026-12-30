use super::super::install::tests::Folder;
use super::*;
use crate::http::Response;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// What the pretended processes do, and what became of them.
#[derive(Default)]
pub struct World {
    /// Whether each process that was started used the graphics card.
    started: Mutex<Vec<bool>>,
    running: AtomicUsize,
    /// Log with which every process ends at once, with and without graphics card.
    fails: [Option<&'static str>; 2],
    loading: AtomicBool,
    crashed: AtomicBool,
    /// Answers of the model, the next one first. A request without one meets a crash.
    pub answers: Mutex<Vec<&'static str>>,
    pub asked: Mutex<Vec<Request>>,
}

struct Pretended(Arc<World>, Option<&'static str>);

impl Process for Pretended {
    fn ended(&mut self) -> Option<End> {
        let crashed = self.0.crashed.swap(false, Ordering::SeqCst);
        let log = self.1.or(crashed.then_some(""))?.into();
        Some(End { code: Some(1), log })
    }
}

impl Drop for Pretended {
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Pretend(Arc<World>);

impl Launch for Pretend {
    fn launch(&self, start: &Start) -> io::Result<Box<dyn Process>> {
        assert_eq!(start.key.len(), 64);
        self.0.started.lock().unwrap().push(start.graphics);
        self.0.running.fetch_add(1, Ordering::SeqCst);
        let fails = self.0.fails[usize::from(!start.graphics)];
        Ok(Box::new(Pretended(self.0.clone(), fails)))
    }
}

impl Http for World {
    fn send(&self, request: &Request, _cancel: &CancelToken) -> Result<Response> {
        assert!(request.url.starts_with("http://127.0.0.1:"));
        if request.method == Method::Post {
            self.asked.lock().unwrap().push(request.clone());
            let Some(answer) = self.answers.lock().unwrap().pop() else {
                self.crashed.store(true, Ordering::SeqCst);
                self.answers.lock().unwrap().push(r#"{"done":true}"#);
                // Not worth another attempt, which would only take time here.
                return Err(ErrorCode::Internal.into());
            };
            let event = serde_json::json!({"choices": [
                {"delta": {"content": answer}, "finish_reason": "stop"},
            ]});
            return Ok(Response {
                status: 200,
                headers: Vec::new(),
                body: Box::new(io::Cursor::new(format!("data: {event}\n\n"))),
            });
        }
        let loading = self.loading.load(Ordering::SeqCst);
        Ok(Response {
            status: if loading { 503 } else { 200 },
            headers: Vec::new(),
            body: Box::new(io::empty()),
        })
    }
}

/// Files that exist; what they contain does not matter here. The program has none.
fn files() -> ModelFiles {
    let file = std::env::current_exe().unwrap();
    let program = std::env::temp_dir().join(format!("gf-ai-{}-no-program", std::process::id()));
    std::fs::create_dir_all(&program).unwrap();
    ModelFiles {
        model: file.clone(),
        vision: file,
        program,
        contents: &[],
    }
}

pub fn server(world: &Arc<World>, idle: Duration) -> Server {
    Server::with(world.clone(), Box::new(Pretend(world.clone())), idle)
}

fn until(done: impl Fn() -> bool) {
    let limit = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < limit, "nothing happened");
        thread::sleep(Duration::from_millis(2));
    }
}

fn running(world: &World) -> usize {
    world.running.load(Ordering::SeqCst)
}

pub fn started(world: &World) -> Vec<bool> {
    world.started.lock().unwrap().clone()
}

#[test]
fn starts_once_for_several_callers() {
    let world = Arc::new(World::default());
    world.loading.store(true, Ordering::SeqCst);
    let server = server(&world, Duration::from_secs(60));
    let keys: Vec<_> = thread::scope(|scope| {
        let open = || server.open(&files(), &CancelToken::new()).unwrap();
        let callers: Vec<_> = (0..4).map(|_| scope.spawn(open)).collect();
        until(|| running(&world) == 1);
        world.loading.store(false, Ordering::SeqCst);
        let leases = callers.into_iter().map(|caller| caller.join().unwrap());
        leases.map(|lease| lease.endpoint().key.clone()).collect()
    });
    assert_eq!(started(&world), [true]);
    assert!(keys.iter().all(|key| *key == keys[0]));
}

#[test]
fn ends_when_nobody_needs_it_any_more() {
    let world = Arc::new(World::default());
    let server = server(&world, Duration::from_millis(60));
    let lease = server.open(&files(), &CancelToken::new()).unwrap();
    let key = lease.endpoint().key.clone();
    thread::sleep(Duration::from_millis(150));
    assert_eq!(running(&world), 1, "it is in use");
    drop(lease);
    until(|| running(&world) == 0);

    let lease = server.open(&files(), &CancelToken::new()).unwrap();
    assert_ne!(lease.endpoint().key, key);
    assert_eq!(started(&world).len(), 2);
}

#[test]
fn ends_with_the_module_and_on_request() {
    let world = Arc::new(World::default());
    let server = server(&world, Duration::from_secs(60));
    let lease = server.open(&files(), &CancelToken::new()).unwrap();
    server.stop();
    assert_eq!(running(&world), 0);
    let _next = server.open(&files(), &CancelToken::new()).unwrap();
    // It belongs to the process that is gone.
    drop(lease);
    assert_eq!(server.shared.lock().active.as_ref().unwrap().leases, 1);
    drop(server);
    assert_eq!(running(&world), 0);
}

#[test]
fn a_start_can_be_cancelled_and_stopped() {
    let world = Arc::new(World::default());
    world.loading.store(true, Ordering::SeqCst);
    let server = server(&world, Duration::from_secs(60));
    let cancel = CancelToken::new();
    let stops: [&(dyn Fn() + Sync); 2] = [&|| cancel.cancel(), &|| server.stop()];
    for (token, stop) in [cancel.clone(), CancelToken::new()].iter().zip(stops) {
        thread::scope(|scope| {
            let caller = scope.spawn(|| server.open(&files(), token).map(|_| ()));
            until(|| running(&world) == 1);
            let began = Instant::now();
            stop();
            let error = caller.join().unwrap().unwrap_err();
            assert_eq!(error.code, ErrorCode::Cancelled);
            assert!(began.elapsed() < Duration::from_millis(200));
        });
        assert_eq!(running(&world), 0);
    }
}

#[test]
fn does_without_the_graphics_card_when_it_fails() {
    let world = Arc::new(World {
        fails: [
            Some("vk::Device::allocateMemory: ErrorOutOfDeviceMemory"),
            None,
        ],
        ..Default::default()
    });
    let server = server(&world, Duration::from_secs(60));
    drop(server.open(&files(), &CancelToken::new()).unwrap());
    server.stop();
    drop(server.open(&files(), &CancelToken::new()).unwrap());
    assert_eq!(started(&world), [true, false, false]);
}

#[test]
fn tells_why_it_does_not_start() {
    let world = Arc::new(World {
        fails: [
            Some("no device"),
            Some("ggml_aligned_malloc: failed to allocate 3000 MB"),
        ],
        ..Default::default()
    });
    let open = |server: &Server| {
        let result = server.open(&files(), &CancelToken::new());
        result.map(|_| ()).unwrap_err().code
    };
    let idle = Duration::from_secs(60);
    assert_eq!(open(&server(&world, idle)), ErrorCode::OutOfMemory);
    assert_eq!(running(&world), 0);

    let nothing = ModelFiles {
        model: "gf-ai-missing".into(),
        ..files()
    };
    let error = server(&world, idle).open(&nothing, &CancelToken::new());
    assert_eq!(error.map(|_| ()).unwrap_err().code, ErrorCode::ModelMissing);
}

#[test]
fn does_not_start_a_program_with_an_unknown_file() {
    let world = Arc::new(World::default());
    let folder = Folder::new("unknown-file");
    std::fs::write(folder.join("version.dll"), b"").unwrap();
    let files = ModelFiles {
        program: folder.to_path_buf(),
        ..files()
    };
    let result = server(&world, Duration::from_secs(60)).open(&files, &CancelToken::new());
    let error = result.map(|_| ()).unwrap_err();
    assert_eq!(error.code, ErrorCode::VerificationFailed);
    assert!(started(&world).is_empty());
}

#[test]
fn reads_the_code_with_which_windows_ends_a_process() {
    let end = |code| {
        let log = "WARNING: failed to allocate 1 MB of pinned memory".into();
        End { code, log }.reason()
    };
    let blocked = end(Some(0xC0E9_0002));
    assert_eq!(blocked.code, ErrorCode::AccessDenied);
    assert_eq!(blocked.os_code, Some(0xD0E9_0002));
    assert_eq!(end(Some(0xC000_0135)).code, ErrorCode::Unavailable);
    assert_eq!(end(Some(0xC000_012D)).code, ErrorCode::OutOfMemory);
    assert_eq!(end(Some(1)).code, ErrorCode::OutOfMemory);
    assert_eq!(end(Some(1)).os_code, None);
}

#[cfg(windows)]
#[test]
fn reads_why_windows_does_not_start_a_process() {
    let reason = |code| not_started(&io::Error::from_raw_os_error(code), Path::new("x"));
    let blocked = reason(4551);
    assert_eq!(blocked.code, ErrorCode::AccessDenied);
    assert_eq!(blocked.os_code, Some(0x8007_11C7));
    assert_eq!(reason(225).code, ErrorCode::AccessDenied);
    assert_eq!(reason(1455).code, ErrorCode::OutOfMemory);
}

#[test]
fn starts_again_after_a_crash() {
    let world = Arc::new(World::default());
    let server = server(&world, Duration::from_secs(60));
    drop(server.open(&files(), &CancelToken::new()).unwrap());
    world.crashed.store(true, Ordering::SeqCst);
    drop(server.open(&files(), &CancelToken::new()).unwrap());
    assert_eq!(started(&world).len(), 2);
    assert_eq!(running(&world), 1);
}

/// This test program takes the place of the server. It does not know the arguments, complains
/// and ends, or is ended before.
#[test]
fn runs_a_real_process_and_reads_its_log() {
    let own = std::env::current_exe().unwrap();
    let name = own.file_name().unwrap().to_str().unwrap().to_owned();
    let program = Program(name.leak());
    let files = ModelFiles {
        program: own.parent().unwrap().into(),
        ..files()
    };
    let start = Start {
        files: &files,
        port: 1,
        key: "secret",
        graphics: false,
    };
    let mut process = program.launch(&start).unwrap();
    let limit = Instant::now() + Duration::from_secs(20);
    let end = loop {
        if let Some(end) = process.ended() {
            break end;
        }
        assert!(Instant::now() < limit, "it does not end");
        thread::sleep(LOOK);
    };
    assert!(end.log.contains("model"), "{}", end.log);
    assert!(end.code.is_some_and(|code| code != 0));
    drop(program.launch(&start).unwrap());
}
