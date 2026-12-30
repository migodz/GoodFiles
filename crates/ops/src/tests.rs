//! The module as the interface and the other modules use it.

use super::*;
use crate::testing::Place;
use gf_contracts::ItemRef;
use gf_contracts::ops::{
    ConflictDecision, ItemsChanged, JournalChangesQuery, JournalPart, JournalQuery, Operation,
    OperationState, OperationStatus, OperationStep, Origin, RecycleScope, Relocation, RenameChange,
    Resolution, ResolveConflicts, StartOperation, TransferOptions,
};
use gf_runtime::{EventData, Runtime, Sink, WindowId, WindowTask};
use std::time::Instant;

#[derive(Default)]
struct Window(Mutex<Vec<(&'static str, EventData)>>);

impl Sink for Window {
    fn event(&self, _: Option<WindowId>, name: &'static str, data: EventData) {
        lock(&self.0).push((name, data));
    }
    fn frame(&self, _: WindowId, _: Vec<u8>) {}
    fn run(&self, _: WindowId, _: WindowTask) {}
}

struct Fixture {
    runtime: Runtime,
    window: Arc<Window>,
    place: Place,
}

impl Fixture {
    fn new(items: &[&str]) -> Self {
        let place = Place::new();
        place.put(items);
        let (runtime, window) = start(&place);
        Self {
            runtime,
            window,
            place,
        }
    }

    /// Closes the application and opens it again.
    fn restart(&mut self) {
        (self.runtime, self.window) = start(&self.place);
    }

    fn item(&self, path: &str) -> ItemRef {
        ItemRef::Path {
            path: self.path(path),
        }
    }

    fn path(&self, path: &str) -> String {
        paths::shown(&self.place.at(path))
    }

    fn call<C: gf_contracts::Command>(&self, params: C::Params) -> Result<C::Result> {
        self.runtime.context().call::<C>(params)
    }

    fn begin(&self, operation: Operation, origin: Origin) -> gf_contracts::TaskId {
        let start = StartOperation { operation, origin };
        self.call::<Start>(start).unwrap().task
    }

    fn run(&self, operation: Operation) -> OperationStatus {
        let task = self.begin(operation, Origin::User);
        self.wait(task, OperationState::Done)
    }

    fn wait(&self, task: gf_contracts::TaskId, wanted: OperationState) -> OperationStatus {
        let start = Instant::now();
        loop {
            let list = self.call::<ListOperations>(Empty {}).unwrap().items;
            let status = list.into_iter().find(|status| status.task == task).unwrap();
            if status.state == wanted {
                return status;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{status:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn undo(&self, entry: Option<&str>) -> OperationStatus {
        let task = match entry {
            None => self.call::<Undo>(Empty {}),
            Some(entry) => self.call::<UndoEntry>(gf_contracts::ops::JournalEntryParams {
                entry: entry.into(),
            }),
        };
        self.wait(task.unwrap().task, OperationState::Done)
    }

    fn journal(&self, automated_only: bool) -> Vec<gf_contracts::ops::JournalEntry> {
        let query = JournalQuery {
            limit: 100,
            part: if automated_only {
                JournalPart::Automated
            } else {
                JournalPart::All
            },
            before: None,
        };
        self.call::<GetJournal>(query).unwrap().entries
    }

    fn rename(&self, from: &str, to: &str) -> Operation {
        Operation::Rename {
            changes: vec![RenameChange {
                item: self.item(from),
                new_name: to.into(),
            }],
        }
    }

    fn copy(&self, from: &str, to: &str, on_conflict: Option<Resolution>) -> Operation {
        Operation::Copy {
            items: vec![self.item(from)],
            target: self.path(to),
            options: TransferOptions {
                verify: true,
                on_conflict,
            },
        }
    }

    fn changes(&self) -> Vec<ItemsChanged> {
        let events = lock(&self.window.0);
        let changes = events
            .iter()
            .filter(|(name, _)| *name == "ops.itemsChanged");
        changes
            .map(|(_, data)| serde_json::from_value(data.clone()).unwrap())
            .collect()
    }
}

fn start(place: &Place) -> (Runtime, Arc<Window>) {
    let window = Arc::new(Window::default());
    let ops = Ops::new(place.beside("data"));
    let runtime = Builder::new().module(ops).build(window.clone());
    (runtime, window)
}

#[test]
fn a_copy_is_seen_undone_and_repeated_after_a_restart() {
    let mut f = Fixture::new(&["a/x", "a/sub/y", "b/"]);
    let before = f.place.tree();
    let status = f.run(f.copy("a", "b", None));
    assert_eq!((status.done_items, status.total_items), (4, 4));
    assert!(status.can_undo && status.failures.is_empty());
    assert_eq!(status.operation.sample.as_deref(), Some("a"));
    assert_eq!(f.changes()[0].created, [f.path("b/a")]);
    let after = f.place.tree();
    f.restart();
    let entry = f.journal(false).remove(0);
    assert!(entry.can_undo && !entry.undone);
    let what = JournalChangesQuery {
        entry: entry.id,
        offset: 0,
        limit: 10,
    };
    let changes = f.call::<GetJournalChanges>(what).unwrap().changes;
    assert_eq!(changes[0].after, Some(f.path("b/a")));
    if cfg!(windows) {
        // Elsewhere there is no recycle bin.
        f.undo(None);
        assert_eq!(f.place.tree(), before);
        assert!(!f.changes().is_empty(), "tags follow undoing");
        let redo = f.call::<Redo>(Empty {}).unwrap().task;
        assert_eq!(f.wait(redo, OperationState::Done).step, OperationStep::Redo);
        assert_eq!(f.place.tree(), after);
    }
}

#[test]
fn undoing_waits_for_the_change_that_was_just_made() {
    let f = Fixture::new(&["a", "b"]);
    f.run(f.rename("b", "c"));
    for _ in 0..20 {
        f.begin(f.rename("a", "x"), Origin::User);
        // At once, as when the user presses the keys quickly.
        let undo = f.call::<Undo>(Empty {}).unwrap().task;
        f.wait(undo, OperationState::Done);
        assert_eq!(f.place.tree().keys().collect::<Vec<_>>(), ["a", "c"]);
    }
}

#[test]
fn conflicts_are_asked_and_decided() {
    let f = Fixture::new(&["a/x", "b/x"]);
    let task = f.begin(f.copy("a/x", "b", None), Origin::User);
    let start = Instant::now();
    let conflict = loop {
        let mut status = f.wait(task, OperationState::NeedsDecision);
        // The contents are compared while the user thinks.
        if status.conflicts[0].identical.is_some() {
            break status.conflicts.remove(0);
        }
        assert!(start.elapsed() < Duration::from_secs(20));
    };
    assert_eq!(conflict.identical, Some(false));
    assert_eq!(conflict.existing.path, f.path("b/x"));
    let decide = |resolution| ResolveConflicts {
        task,
        decisions: vec![ConflictDecision {
            conflict: conflict.id,
            resolution,
        }],
        rest: None,
    };
    f.call::<Resolve>(decide(Resolution::KeepBoth)).unwrap();
    f.wait(task, OperationState::Done);
    let tree = f.place.tree();
    assert_eq!(tree["b/x"], "contents of b/x");
    assert_eq!(tree["b/x (2)"], "contents of a/x");
}

#[test]
fn one_change_of_an_assistant_is_undone_alone() {
    let f = Fixture::new(&["1", "2", "new/"]);
    let moves = ["1", "2"].map(|name| Relocation {
        item: f.item(name),
        path: f.path(&format!("sorted/{name}")),
    });
    let sort = Operation::Arrange {
        folders: vec![f.path("sorted")],
        moves: moves.into(),
        options: TransferOptions::default(),
    };
    let plan = Origin::Ai { plan: "7".into() };
    let task = f.begin(sort, plan.clone());
    f.wait(task, OperationState::Done);
    f.run(f.rename("new", "other"));
    let mut found = f.journal(true);
    assert_eq!(found.len(), 1);
    let entry = found.remove(0);
    assert_eq!(entry.operation.origin, plan);

    // A later change of the same files stands in the way until it is undone.
    f.run(f.rename("sorted/1", "one"));
    let params = gf_contracts::ops::JournalEntryParams {
        entry: entry.id.clone(),
    };
    let error = f.call::<UndoEntry>(params).unwrap_err();
    assert_eq!(error.code, ErrorCode::Superseded);
    f.undo(None);
    if cfg!(windows) {
        f.undo(Some(&entry.id));
        let tree = f.place.tree();
        assert_eq!(tree.keys().collect::<Vec<_>>(), ["1", "2", "other/"]);
    }
}

#[test]
fn a_changed_file_stops_undoing_and_the_change_before_is_next() {
    let f = Fixture::new(&["a", "b"]);
    f.run(f.rename("a", "a2"));
    f.run(f.rename("b", "b2"));
    std::fs::write(f.place.at("b2"), "something new and longer").unwrap();
    let task = f.call::<Undo>(Empty {}).unwrap().task;
    let status = f.wait(task, OperationState::Failed);
    assert_eq!(status.failures[0].error.code, ErrorCode::Changed);
    assert_eq!(status.failures[0].error.path, Some(f.path("b2")));
    f.undo(None);
    let tree = f.place.tree();
    assert_eq!(tree.keys().collect::<Vec<_>>(), ["a", "b2"]);
    assert_eq!(tree["b2"], "something new and longer");
}

#[test]
fn a_password_is_told_to_nobody() {
    const PASSWORD: &str = "très-secret-42";
    let f = Fixture::new(&["a"]);
    let secret = || Some(gf_contracts::Secret(PASSWORD.into()));
    f.run(Operation::Compress {
        items: vec![f.item("a")],
        archive: f.path("a.zip"),
        level: gf_contracts::ops::CompressionLevel::Normal,
        password: secret(),
    });
    let extract = |password| Operation::Extract {
        archives: vec![f.item("a.zip")],
        target: f.path("out"),
        entries: vec![],
        own_folder: false,
        on_conflict: None,
        password,
    };
    std::fs::create_dir(f.place.at("out")).unwrap();
    let wrong = gf_contracts::Secret(format!("{PASSWORD}?"));
    let task = f.begin(extract(Some(wrong)), Origin::User);
    let status = f.wait(task, OperationState::Failed);
    assert_eq!(status.failures[0].error.code, ErrorCode::PasswordRequired);
    f.run(extract(secret()));
    let content = std::fs::read_to_string(f.place.at("out/a")).unwrap();
    assert_eq!(content, "contents of a");

    let told = format!("{:?}", lock(&f.window.0));
    assert!(!told.contains(PASSWORD));
    let data = f.place.beside("data");
    for file in std::fs::read_dir(data).unwrap() {
        // Another process may not read the lock on Windows.
        let bytes = std::fs::read(file.unwrap().path()).unwrap_or_default();
        let found = bytes
            .windows(PASSWORD.len())
            .any(|part| part == PASSWORD.as_bytes());
        assert!(!found);
    }
}

#[test]
fn requests_that_make_no_sense_are_refused() {
    let f = Fixture::new(&["a"]);
    let options = TransferOptions::default();
    for operation in [
        Operation::Recycle { items: vec![] },
        Operation::Purge { items: vec![] },
        Operation::Restore {
            items: vec![],
            target: None,
        },
        Operation::Rename { changes: vec![] },
        Operation::Move {
            items: vec![f.item("a")],
            target: "b".into(),
            options,
        },
        Operation::DeletePermanently {
            items: vec![ItemRef::Path {
                path: f.path("a") + "/../a",
            }],
        },
    ] {
        let start = StartOperation {
            operation,
            origin: Origin::User,
        };
        let error = f.call::<Start>(start).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }
    for limit in [Some(0.0), Some(-1.0)] {
        let limit = SpeedLimit {
            bytes_per_second: limit,
        };
        assert!(f.call::<SetSpeedLimit>(limit).is_err());
    }
    assert_eq!(f.place.tree().len(), 1);
    assert!(f.journal(false).is_empty());
}

#[test]
fn what_is_in_the_recycle_bin_is_only_restored_or_purged() {
    let f = Fixture::new(&["a"]);
    let inside = f.path("$Recycle.Bin/S-1/$RAB");
    let item = || ItemRef::Path {
        path: inside.clone(),
    };
    let operations = [
        Operation::Recycle {
            items: vec![f.item("a"), item()],
        },
        Operation::DeletePermanently {
            items: vec![item()],
        },
        Operation::CreateFolder {
            parent: inside.clone(),
            name: "new".into(),
            items: vec![],
            copy: false,
        },
        Operation::CreateFolder {
            parent: f.path(""),
            name: "new".into(),
            items: vec![item()],
            copy: true,
        },
        Operation::CreateFile {
            parent: inside.clone(),
            name: "new".into(),
            template: None,
        },
        Operation::CreateFromClipboard {
            parent: inside.clone(),
            name: None,
        },
        Operation::CreateShortcut {
            items: vec![item()],
            target: f.path(""),
        },
        Operation::SetAttributes {
            items: vec![item()],
            new_name: None,
            read_only: Some(true),
            hidden: None,
            recursive: false,
        },
        Operation::RestoreVersion {
            version: f.path("a"),
            target: inside.clone(),
        },
    ];
    let before = f.place.tree();
    for operation in operations {
        let start = StartOperation {
            operation: operation.clone(),
            origin: Origin::User,
        };
        let error = f.call::<Start>(start).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{operation:?}");
        assert_eq!(error.path.as_ref(), Some(&inside), "{operation:?}");
    }
    assert_eq!(f.place.tree(), before);
    assert!(f.journal(false).is_empty());
}

#[test]
fn a_drive_without_a_bin_is_not_found() {
    let f = Fixture::new(&["a"]);
    let scope = RecycleScope::Drive { drive: f.path("a") };
    for operation in [
        Operation::EmptyRecycleBin {
            scope: scope.clone(),
        },
        Operation::RestoreAll { scope },
    ] {
        let start = StartOperation {
            operation,
            origin: Origin::User,
        };
        assert_eq!(
            f.call::<Start>(start).unwrap_err().code,
            ErrorCode::NotFound
        );
    }
    let bins = f.call::<GetRecycleBins>(Empty {}).unwrap().bins;
    assert!(bins.iter().all(|bin| bin.drive.ends_with('\\')));
}
