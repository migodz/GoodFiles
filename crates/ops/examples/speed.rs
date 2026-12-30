//! Compares copying and deleting with File Explorer's own engine, on Windows only:
//! `cargo run --release -p gf-ops --example speed -- <new folder> <small files> <GB of one file>`

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a measurement that goes wrong ends at once"
)]

#[cfg(windows)]
fn main() {
    windows::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Runs on Windows only.");
}

#[cfg(windows)]
mod windows {
    use ::windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use ::windows::Win32::UI::Shell::{
        FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_SILENT, FileOperation,
        IFileOperation, IShellItem, SHCreateItemFromParsingName,
    };
    use ::windows::core::HSTRING;
    use gf_contracts::ItemRef;
    use gf_contracts::ops::{
        ListOperations, Operation, OperationState, Origin, Start, StartOperation, TransferOptions,
    };
    use gf_runtime::{Builder, Context, EventData, Sink, WindowId, WindowTask};
    use std::fs;
    use std::io::Write;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    const ROUNDS: usize = 3;
    const FOLDERS: usize = 1000;

    struct Nobody;

    impl Sink for Nobody {
        fn event(&self, _: Option<WindowId>, _: &'static str, _: EventData) {}
        fn frame(&self, _: WindowId, _: Vec<u8>) {}
        fn run(&self, _: WindowId, _: WindowTask) {}
    }

    pub fn main() {
        let arguments: Vec<String> = std::env::args().skip(1).collect();
        let [folder, files, gigabytes] = &arguments[..] else {
            panic!("folder, number of small files and size of one file in GB are missing");
        };
        let folder = Path::new(folder);
        fs::create_dir(folder).expect("a new folder");
        // SAFETY: this thread uses COM from here to its end.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
        let runtime = Builder::new()
            .module(gf_ops::Ops::default())
            .build(Arc::new(Nobody));

        let small = folder.join("small");
        let files: usize = files.parse().unwrap();
        make_small(&small, files);
        compare(runtime.context(), folder, &small, &format!("{files} files"));
        fs::remove_dir_all(&small).unwrap();

        let big = folder.join("big");
        fs::create_dir(&big).unwrap();
        make_big(&big.join("one"), gigabytes.parse().unwrap());
        let what = format!("{gigabytes} GB");
        compare(runtime.context(), folder, &big, &what);
        drop(runtime);
        fs::remove_dir_all(folder).unwrap();
    }

    /// Both copy in turns, so that caches and other work on the machine concern both.
    fn compare(context: &Context, folder: &Path, source: &Path, what: &str) {
        let mut times = [const { Vec::new() }; 4];
        for round in 0..=ROUNDS {
            for engine in [round % 2, 1 - round % 2] {
                let target = folder.join("target");
                fs::create_dir(&target).unwrap();
                let start = Instant::now();
                if engine == 0 {
                    explorer(source, Some(&target));
                } else {
                    let operation = Operation::Copy {
                        items: vec![item(source)],
                        target: target.to_str().unwrap().into(),
                        options: TransferOptions::default(),
                    };
                    ours(context, operation);
                }
                let copied = start.elapsed();
                let start = Instant::now();
                if engine == 0 {
                    explorer(&target, None);
                } else {
                    let items = vec![item(&target)];
                    ours(context, Operation::DeletePermanently { items });
                }
                let deleted = start.elapsed();
                assert!(!target.exists());
                // The first round warms up.
                if round > 0 {
                    times[engine].push(copied);
                    times[2 + engine].push(deleted);
                }
            }
        }
        for (name, pair) in [("copy", 0), ("delete", 2)] {
            let [theirs, ours] = [0, 1].map(|engine| {
                let times = &mut times[pair + engine];
                times.sort();
                times[times.len() / 2].as_secs_f64()
            });
            println!(
                "{name} {what}: File Explorer {theirs:.2} s, GoodFiles {ours:.2} s, speed {:.0} %, all {:.2?} {:.2?}",
                theirs / ours * 100.0,
                times[pair],
                times[pair + 1]
            );
        }
    }

    fn item(path: &Path) -> ItemRef {
        ItemRef::Path {
            path: path.to_str().unwrap().into(),
        }
    }

    fn ours(context: &Context, operation: Operation) {
        let start = StartOperation {
            operation,
            origin: Origin::User,
        };
        let task = context.call::<Start>(start).unwrap().task;
        loop {
            let list = context.call::<ListOperations>(gf_contracts::Empty {});
            let status = list.unwrap().items.into_iter().find(|s| s.task == task);
            let status = status.unwrap();
            match status.state {
                OperationState::Done => return,
                OperationState::Queued | OperationState::Preparing | OperationState::Running => {}
                _ => panic!("{status:?}"),
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Copies into the target, or deletes for good without one.
    fn explorer(source: &Path, target: Option<&Path>) {
        let item = |path: &Path| -> IShellItem {
            // SAFETY: the text lives until the call returns.
            unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.unwrap()
        };
        // SAFETY: COM is initialised on this thread.
        unsafe {
            let operation: IFileOperation =
                CoCreateInstance(&FileOperation, None, CLSCTX_ALL).unwrap();
            let flags = FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_NOCONFIRMMKDIR;
            operation.SetOperationFlags(flags).unwrap();
            match target {
                Some(target) => operation.CopyItem(&item(source), &item(target), None, None),
                None => operation.DeleteItem(&item(source), None),
            }
            .unwrap();
            operation.PerformOperations().unwrap();
            assert!(!operation.GetAnyOperationsAborted().unwrap().as_bool());
        }
    }

    /// Files of 1 to 16 KB.
    fn make_small(folder: &Path, files: usize) {
        std::thread::scope(|scope| {
            for worker in 0..8 {
                scope.spawn(move || {
                    for number in (worker..FOLDERS).step_by(8) {
                        let folder = folder.join(format!("folder {number}"));
                        fs::create_dir_all(&folder).unwrap();
                        for file in (number..files).step_by(FOLDERS) {
                            let content = vec![b'x'; (file % 16 + 1) << 10];
                            fs::write(folder.join(format!("file {file}.txt")), content).unwrap();
                        }
                    }
                });
            }
        });
    }

    fn make_big(path: &Path, gigabytes: usize) {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let block: Vec<u8> = std::iter::repeat_with(|| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()
        })
        .take(1 << 20)
        .flatten()
        .collect();
        let mut file = fs::File::create(path).unwrap();
        for _ in 0..gigabytes * 128 {
            file.write_all(&block).unwrap();
        }
        file.sync_all().unwrap();
    }
}
