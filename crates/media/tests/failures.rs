//! What `media.extractText` answers when the separate process misbehaves. This program runs
//! itself again as that process, with a reader that does what the name of the file says.

// Clippy recognises tests by `#[test]`, which a program with its own `main` does not have.
#![allow(clippy::unwrap_used, clippy::panic)]

use gf_contracts::media::{CancelExtraction, ExtractText, ExtractTextParams, Extraction};
use gf_contracts::{ErrorCode, ItemRef};
use gf_media::Media;
use gf_runtime::{Builder, Context, EventData, Sink, WindowId, WindowTask};
use gf_worker::{Answer, Call, FilePath, Profile, Services};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

const CANCELLED_WITHIN: Duration = Duration::from_millis(200);

/// Stands for the reader of this crate.
enum ReadText {}

impl Call for ReadText {
    const NAME: &'static str = "media.readText";
    type Params = FilePath;
    type Result = Table;
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Table {
    paragraphs: Vec<(u32, u32)>,
    truncated: bool,
}

fn register(_: Profile, services: &mut Services) {
    services.add::<ReadText>(|task, file| {
        let table = |length| Answer {
            result: Table {
                paragraphs: vec![(length, 3)],
                truncated: true,
            },
            bytes: b"text".to_vec(),
        };
        match file.0.file_name().and_then(|name| name.to_str()) {
            Some("crash") => std::process::abort(),
            Some("panic") => panic!("broken library"),
            Some("silent") => loop {
                std::thread::sleep(Duration::from_secs(60));
            },
            Some("busy") => loop {
                task.alive();
                std::thread::sleep(Duration::from_millis(10));
            },
            Some("offline") => Err(ErrorCode::Offline.into()),
            Some("wrong") => Ok(table(5)),
            _ => Ok(table(4)),
        }
    });
}

struct NoWindows;

impl Sink for NoWindows {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

fn context() -> Context {
    let media = Media::with_worker(std::env::current_exe().unwrap());
    let runtime = Builder::new().module(media).build(Arc::new(NoWindows));
    runtime.context().clone()
}

fn extract(context: &Context, name: &str, extraction: u32) -> Result<String, ErrorCode> {
    let item = ItemRef::Path { path: name.into() };
    let result = context.call::<ExtractText>(ExtractTextParams { item, extraction });
    let found = result.map_err(|error| {
        assert_eq!(error.path.as_deref(), Some(name));
        error.code
    })?;
    assert!(found.truncated);
    assert_eq!(found.paragraphs.len(), 1);
    assert_eq!(found.paragraphs[0].page, Some(3));
    Ok(found.paragraphs[0].text.clone())
}

fn contents_that_break_the_reader_are_damaged() {
    let context = context();
    // One that says nothing for ten seconds counts as hung.
    for name in ["crash", "panic", "wrong", "silent"] {
        assert_eq!(
            extract(&context, name, 1),
            Err(ErrorCode::Corrupt),
            "{name}"
        );
        assert_eq!(extract(&context, "good", 1).as_deref(), Ok("text"));
    }
    assert_eq!(extract(&context, "offline", 1), Err(ErrorCode::Offline));
}

/// The location of a file may not answer, so the application must not look at the file.
fn a_file_is_only_touched_in_the_separate_process() {
    assert_eq!(
        extract(&context(), "missing/good", 1).as_deref(),
        Ok("text")
    );
}

fn a_waiting_extraction_can_be_cancelled() {
    let context = &context();
    let cancel = |extraction| {
        let _ = context.call::<CancelExtraction>(Extraction { extraction });
    };
    std::thread::scope(|scope| {
        let start = |extraction| {
            scope.spawn(move || {
                let result = extract(context, "busy", extraction);
                (result, Instant::now())
            })
        };
        let running = [start(1), start(2)];
        std::thread::sleep(Duration::from_millis(500));
        let waiting = start(3);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!waiting.is_finished());
        for (extraction, thread) in [(3, waiting)].into_iter().chain((1..).zip(running)) {
            let asked = Instant::now();
            cancel(extraction);
            let (result, end) = thread.join().unwrap();
            assert_eq!(result, Err(ErrorCode::Cancelled));
            assert!(end.duration_since(asked) < CANCELLED_WITHIN);
        }
    });
    assert_eq!(extract(context, "good", 3).as_deref(), Ok("text"));
}

type Test = (&'static str, fn());

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "files") {
        return gf_worker::run(register);
    }
    let tests: [Test; 3] = [
        (
            "contents_that_break_the_reader_are_damaged",
            contents_that_break_the_reader_are_damaged,
        ),
        (
            "a_file_is_only_touched_in_the_separate_process",
            a_file_is_only_touched_in_the_separate_process,
        ),
        (
            "a_waiting_extraction_can_be_cancelled",
            a_waiting_extraction_can_be_cancelled,
        ),
    ];
    let filter = args.iter().find(|arg| !arg.starts_with('-'));
    let mut failed = false;
    for (name, test) in tests {
        if filter.is_some_and(|filter| !name.contains(filter.as_str())) {
            continue;
        }
        let passed = std::panic::catch_unwind(test).is_ok();
        failed |= !passed;
        println!("test {name} ... {}", if passed { "ok" } else { "FAILED" });
    }
    ExitCode::from(u8::from(failed))
}
