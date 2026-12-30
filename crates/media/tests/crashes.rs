//! Runs this program again as the separate process, with functions that crash.

// Clippy recognises tests by `#[test]`, which a program with its own `main` does not have.
#![allow(clippy::unwrap_used, clippy::panic)]

use gf_contracts::media::{
    ArchiveEntries, ArchiveQuery, GetArchiveEntries, GetProperties, Properties, PropertiesParams,
};
use gf_contracts::{ErrorCode, ItemRef};
use gf_media::Media;
use gf_runtime::{Builder, Context, EventData, Sink, WindowId, WindowTask};
use gf_worker::{Call, FilePath, Services};
use serde::{Deserialize, Serialize};
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Serialize, Deserialize)]
struct Files {
    files: Vec<FilePath>,
}

/// In the place of the function with this name.
enum ReadProperties {}

impl Call for ReadProperties {
    const NAME: &'static str = "media.readProperties";
    type Params = Files;
    type Result = Vec<Properties>;
}

#[derive(Serialize, Deserialize)]
struct Folder {
    folder: String,
}

enum ReadArchiveEntries {}

impl Call for ReadArchiveEntries {
    const NAME: &'static str = "media.readArchiveEntries";
    type Params = Folder;
    type Result = Part;
}

#[derive(Serialize, Deserialize)]
struct Part {
    contents: ArchiveEntries,
    version: Version,
}

#[derive(Serialize, Deserialize)]
struct Version {
    size: u64,
    modified: i64,
}

fn register(services: &mut Services) {
    services.add::<ReadProperties>(|_, params| {
        let read = |file: &FilePath| {
            if file.0.ends_with("crash") {
                std::process::abort();
            }
            Properties::default()
        };
        Ok(params.files.iter().map(read).collect::<Vec<_>>().into())
    });
    services.add::<ReadArchiveEntries>(|_, params| {
        if params.folder == "crash" {
            std::process::abort();
        }
        let part = Part {
            contents: ArchiveEntries {
                entries: vec![],
                total: std::process::id(),
            },
            version: Version {
                size: 0,
                modified: 0,
            },
        };
        Ok(part.into())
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

fn item(path: &str) -> ItemRef {
    ItemRef::Path { path: path.into() }
}

fn a_crash_concerns_only_the_file_that_caused_it() {
    let mut names = vec!["a"; 30];
    names[7] = "crash";
    let params = PropertiesParams {
        items: names.iter().map(|name| item(name)).collect(),
        keys: vec![],
        request: 1,
    };
    let found = context().call::<GetProperties>(params).unwrap().items;
    assert_eq!(found.len(), 30);
    for (name, file) in names.iter().zip(found) {
        let code = file.error.map(|error| error.code);
        assert_eq!(code, (*name == "crash").then_some(ErrorCode::Corrupt));
    }
}

fn a_document_stays_in_its_process() {
    let context = context();
    let process = |path: &str, folder: &str| {
        let query = ArchiveQuery {
            item: item(path),
            version: String::new(),
            folder: folder.into(),
            offset: 0,
            limit: 1,
            password: None,
            request: 1,
        };
        let answer = context.call::<GetArchiveEntries>(query);
        answer
            .map(|entries| entries.total)
            .map_err(|error| error.code)
    };
    let first = process("a", "").unwrap();
    let second = process("b", "").unwrap();
    assert_ne!(first, second);
    for _ in 0..3 {
        assert_eq!(process("a", ""), Ok(first));
        assert_eq!(process("b", ""), Ok(second));
    }
    assert_eq!(process("a", "crash"), Err(ErrorCode::Corrupt));
    // A new process takes over, and the other one is not affected.
    let new = process("a", "").unwrap();
    assert_ne!(new, first);
    assert_eq!(process("a", ""), Ok(new));
    assert_eq!(process("b", ""), Ok(second));
}

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("files") {
        return gf_worker::run(|_, services| register(services));
    }
    let tests: [(&str, fn()); 2] = [
        (
            "a_crash_concerns_only_the_file_that_caused_it",
            a_crash_concerns_only_the_file_that_caused_it,
        ),
        (
            "a_document_stays_in_its_process",
            a_document_stays_in_its_process,
        ),
    ];
    let mut failed = false;
    for (name, test) in tests {
        let passed = std::panic::catch_unwind(test).is_ok();
        failed |= !passed;
        println!("test {name} ... {}", if passed { "ok" } else { "FAILED" });
    }
    ExitCode::from(u8::from(failed))
}
