//! Measures renaming many files at once and undoing it, as a chain (each takes the name of the
//! next one) and in pairs that exchange their names:
//! `cargo run --release -p gf-ops --example rename_speed -- <new folder> <files>`
//!
//! `GOODFILES_DATA` says where the journal goes, which should be a new folder as well.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a measurement that goes wrong ends at once"
)]

use gf_contracts::ops::{
    ListOperations, Operation, OperationState, Origin, RenameChange, Start, StartOperation, Undo,
};
use gf_contracts::{Empty, ItemRef, TaskId};
use gf_runtime::{Builder, Context, EventData, Sink, WindowId, WindowTask};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Nobody;

impl Sink for Nobody {
    fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [folder, files] = &arguments[..] else {
        panic!("folder and number of files are missing");
    };
    let folder = Path::new(folder);
    let files: usize = files.parse().unwrap();
    let runtime = Builder::new()
        .module(gf_ops::Ops::default())
        .build(Arc::new(Nobody));
    let context = runtime.context();
    // The first operation of all opens the journal.
    let _ = measure(context, folder, 10, |number| number + 1);
    for (what, new) in [
        ("chain", (|number| number + 1) as fn(usize) -> usize),
        ("pairs", |number| number ^ 1),
    ] {
        let [done, undone] = measure(context, folder, files, new).map(|time| time.as_secs_f64());
        println!("{what} of {files} files: renamed in {done:.2} s, undone in {undone:.2} s");
    }
}

/// Times for renaming all files and for undoing it.
fn measure(
    context: &Context,
    folder: &Path,
    files: usize,
    new: fn(usize) -> usize,
) -> [Duration; 2] {
    fs::create_dir(folder).expect("a new folder");
    for number in 0..files {
        fs::write(folder.join(name(number)), number.to_string()).unwrap();
    }
    let changes = (0..files).map(|number| RenameChange {
        item: ItemRef::Path {
            path: folder.join(name(number)).to_str().unwrap().into(),
        },
        new_name: name(new(number)),
    });
    let operation = Operation::Rename {
        changes: changes.collect(),
    };
    let done = time(context, || {
        let start = StartOperation {
            operation,
            origin: Origin::User,
        };
        context.call::<Start>(start).unwrap().task
    });
    check(folder, files, new);
    let undone = time(context, || context.call::<Undo>(Empty {}).unwrap().task);
    check(folder, files, |number| number);
    fs::remove_dir_all(folder).unwrap();
    [done, undone]
}

fn name(number: usize) -> String {
    format!("file {number}.txt")
}

fn check(folder: &Path, files: usize, new: fn(usize) -> usize) {
    for number in (0..files).step_by(files / 100 + 1) {
        let content = fs::read_to_string(folder.join(name(new(number)))).unwrap();
        assert_eq!(content, number.to_string());
    }
}

fn time(context: &Context, start: impl FnOnce() -> TaskId) -> Duration {
    let begin = Instant::now();
    let task = start();
    loop {
        let list = context.call::<ListOperations>(Empty {}).unwrap();
        let status = list.items.into_iter().find(|s| s.task == task).unwrap();
        match status.state {
            OperationState::Done => return begin.elapsed(),
            OperationState::Queued | OperationState::Preparing | OperationState::Running => {}
            _ => panic!("{status:?}"),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
