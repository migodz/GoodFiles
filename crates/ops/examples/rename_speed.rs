//! Measures renaming many files at once and undoing it, as a chain (each takes the name of the
//! next one) and in pairs that exchange their names. Also how long new folders and the journal wait
//! for it that somebody asks for meanwhile:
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
    GetJournal, JournalEntryParams, JournalPart, JournalQuery, ListOperations, Operation,
    OperationKind, OperationState, Origin, RenameChange, Start, StartOperation, UndoEntry,
};
use gf_contracts::{Empty, ItemRef, TaskId};
use gf_runtime::{Builder, Context, EventData, Sink, WindowId, WindowTask};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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
        let busy = AtomicBool::new(true);
        std::thread::scope(|scope| {
            let others =
                scope.spawn(|| meanwhile(context, &folder.with_extension("others"), &busy));
            let times = measure(context, folder, files, new).map(|time| time.as_secs_f64());
            busy.store(false, Ordering::Relaxed);
            let [done, undone] = times;
            println!("{what} of {files} files: renamed in {done:.2} s, undone in {undone:.2} s");
            for (what, mut times) in others.join().unwrap() {
                times.sort();
                let at = |part: usize| times[(times.len() - 1) * part / 100].as_millis();
                let (count, half, most, all) = (times.len(), at(50), at(95), at(100));
                println!("  {what}, {count} times: P50 {half} ms, P95 {most} ms, longest {all} ms");
            }
        });
    }
}

/// How long small operations and reading the journal take while the files are renamed.
fn meanwhile(
    context: &Context,
    folder: &Path,
    busy: &AtomicBool,
) -> [(&'static str, Vec<Duration>); 2] {
    fs::create_dir(folder).expect("a new folder");
    let (mut created, mut read) = (vec![], vec![]);
    while busy.load(Ordering::Relaxed) {
        let operation = Operation::CreateFolder {
            parent: folder.to_str().unwrap().into(),
            name: format!("new {}", created.len()),
            items: vec![],
            copy: false,
        };
        created.push(time(context, || {
            let start = StartOperation {
                operation,
                origin: Origin::User,
            };
            context.call::<Start>(start).unwrap().task
        }));
        let begin = Instant::now();
        let query = JournalQuery {
            part: JournalPart::All,
            before: None,
            limit: 50,
        };
        context.call::<GetJournal>(query).unwrap();
        read.push(begin.elapsed());
        std::thread::sleep(Duration::from_millis(100));
    }
    fs::remove_dir_all(folder).unwrap();
    [("new folders", created), ("the journal", read)]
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
    let list = context.call::<ListOperations>(Empty {}).unwrap().items;
    let done_last = list
        .into_iter()
        .rev()
        .find(|s| s.operation.kind == OperationKind::Rename);
    let entry = done_last.unwrap().entry.unwrap();
    let undone = time(context, || {
        let params = JournalEntryParams { entry };
        context.call::<UndoEntry>(params).unwrap().task
    });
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
