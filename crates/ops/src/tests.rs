//! The module as the interface and the other modules use it.

use super::*;
use crate::testing::Place;
use gf_contracts::ItemRef;
use gf_contracts::ops::{
    CheckTarget, ConflictDecision, ItemsChanged, JournalChangesQuery, JournalPart, JournalQuery,
    Operation, OperationState, OperationStatus, OperationStep, Origin, RecycleScope, Relocation,
    RenameChange, Resolution, ResolveConflicts, StartOperation, TransferOptions,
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
    // Elsewhere there is no recycle bin that could take the copy.
    assert_eq!(status.can_undo, cfg!(windows));
    assert!(status.failures.is_empty());
    assert_eq!(status.operation.sample.as_deref(), Some("a"));
    assert_eq!(f.changes()[0].created, [f.path("b/a")]);
    let after = f.place.tree();
    f.restart();
    let entry = f.journal(false).remove(0);
    assert!(entry.can_undo == cfg!(windows) && !entry.undone);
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
        replace_for_good: false,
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
fn archives_follow_the_rule_for_taken_names_and_never_ask_about_their_own() {
    let f = Fixture::new(&["a", "out/a"]);
    for _ in 0..2 {
        let status = f.run(Operation::Compress {
            items: vec![f.item("a")],
            archive: f.path("a.zip"),
            level: gf_contracts::ops::CompressionLevel::Normal,
            password: None,
        });
        assert_eq!(status.skipped_items, 0, "it only took another name");
    }
    for (own_folder, on_conflict) in [
        (true, None),
        (true, None),
        (false, Some(Resolution::KeepBoth)),
        (false, Some(Resolution::Skip)),
    ] {
        let status = f.run(Operation::Extract {
            archives: vec![f.item("a (2).zip")],
            target: f.path("out"),
            entries: vec![],
            own_folder,
            on_conflict,
            password: None,
        });
        let skipped = u32::from(on_conflict == Some(Resolution::Skip));
        assert_eq!(status.skipped_items, skipped);
    }
    let text = |path: &str| std::fs::read_to_string(f.place.at(path)).unwrap();
    assert_eq!(text("out/a"), "contents of out/a");
    for path in ["out/a (2)/a", "out/a (3)/a", "out/a (4)"] {
        assert_eq!(text(path), "contents of a", "{path}");
    }
    assert_eq!(std::fs::read_dir(f.place.at("out")).unwrap().count(), 4);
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
fn only_one_item_gets_a_name_together_with_attributes() {
    let f = Fixture::new(&["a", "b", "taken", "in/x"]);
    let before = f.place.tree();
    let set = |items: &[&str], name: &str| Operation::SetAttributes {
        items: items.iter().map(|item| f.item(item)).collect(),
        new_name: Some(name.into()),
        read_only: Some(true),
        hidden: None,
        recursive: true,
    };
    // Also when only one would be left of them.
    for items in [["a", "b"], ["a", "a"], ["in", "in/x"]] {
        let start = StartOperation {
            operation: set(&items, "c"),
            origin: Origin::User,
        };
        let error = f.call::<Start>(start).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }
    let read_only = |name: &str| {
        let facts = std::fs::metadata(f.place.at(name)).unwrap();
        facts.permissions().readonly()
    };
    let task = f.begin(set(&["a"], "taken"), Origin::User);
    let status = f.wait(task, OperationState::Failed);
    assert_eq!(status.failures[0].error.code, ErrorCode::AlreadyExists);
    assert!(!status.has_changes && !read_only("a") && !read_only("taken"));
    assert_eq!(f.place.tree(), before);
    f.run(set(&["a"], "free"));
    assert!(read_only("free"));
    f.undo(None);
    assert!(!read_only("a"));
}

#[test]
fn what_is_in_the_recycle_bin_is_only_restored_or_purged() {
    let f = Fixture::new(&["a"]);
    let inside = f.path("$Recycle.Bin/S-1/$RAB");
    let item = || ItemRef::Path {
        path: inside.clone(),
    };
    let options = TransferOptions::default();
    let operations = [
        Operation::Copy {
            items: vec![item()],
            target: f.path(""),
            options,
        },
        Operation::Move {
            items: vec![f.item("a")],
            target: inside.clone(),
            options,
        },
        Operation::Arrange {
            folders: vec![],
            moves: vec![gf_contracts::ops::Relocation {
                item: item(),
                path: f.path("b"),
            }],
            options,
        },
        Operation::Rename {
            changes: vec![RenameChange {
                item: item(),
                new_name: "b".into(),
            }],
        },
        Operation::Checksum {
            items: vec![item()],
            algorithm: gf_contracts::ops::ChecksumAlgorithm::Md5,
        },
        Operation::Compare {
            left: f.path(""),
            right: inside.clone(),
            contents: false,
            recursive: false,
        },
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

/// Two files whose names are taken in `b`, and one that is free.
fn taken_names(f: &Fixture) -> Operation {
    Operation::Copy {
        items: ["a/1", "a/2", "a/3"].map(|name| f.item(name)).into(),
        target: f.path("b"),
        options: TransferOptions::default(),
    }
}

fn decide_all(f: &Fixture, task: gf_contracts::TaskId, rest: Resolution) {
    f.call::<Resolve>(ResolveConflicts {
        replace_for_good: false,
        task,
        decisions: vec![],
        rest: Some(rest),
    })
    .unwrap();
}

#[test]
fn nothing_is_written_before_the_user_has_decided() {
    let f = Fixture::new(&["a/1", "a/2", "a/3", "b/1", "b/2"]);
    let before = f.place.tree();
    let task = f.begin(taken_names(&f), Origin::User);
    let status = f.wait(task, OperationState::NeedsDecision);
    assert_eq!(status.entry, None, "it has not ended");
    assert_eq!((status.open_conflicts, status.conflicts.len()), (2, 2));
    assert_eq!(status.conflicts[0].keep_both_name, "1 (2)");
    assert!(!status.has_changes);
    assert_eq!(f.place.tree(), before);
    f.call::<Cancel>(TaskParams { task }).unwrap();
    let status = f.wait(task, OperationState::Cancelled);
    assert!(!status.has_changes && !status.can_undo);
    assert_eq!(f.place.tree(), before);

    let task = f.begin(taken_names(&f), Origin::User);
    f.wait(task, OperationState::NeedsDecision);
    decide_all(&f, task, Resolution::Skip);
    let status = f.wait(task, OperationState::Done);
    assert!(status.has_changes);
    assert_eq!((status.skipped_items, status.failed_items), (2, 0));
    assert_eq!(f.place.tree()["b/3"], "contents of a/3");
}

#[test]
fn a_status_names_the_entry_with_which_the_operation_is_undone() {
    let f = Fixture::new(&["a", "b"]);
    let first = f.run(f.rename("a", "x"));
    f.run(f.rename("b", "y"));
    let entry = first.entry.unwrap();
    assert!(f.journal(false).iter().any(|e| e.id == entry));
    f.undo(Some(&entry));
    assert_eq!(f.place.tree().keys().collect::<Vec<_>>(), ["a", "y"]);

    // What only reads is not in the journal.
    let read = f.run(Operation::Checksum {
        items: vec![f.item("a")],
        algorithm: gf_contracts::ops::ChecksumAlgorithm::Sha256,
    });
    assert_eq!(read.entry, None);

    f.call::<ClearJournal>(Empty {}).unwrap();
    let items = f.call::<ListOperations>(Empty {}).unwrap().items;
    assert!(items.iter().all(|s| s.entry.is_none() && !s.can_undo));
}

#[test]
fn what_a_client_begins_does_not_wait_for_somebody_in_front_of_the_window() {
    let f = Fixture::new(&["a/1", "a/2", "a/3", "b/1", "b/2"]);
    let client = Origin::Mcp {
        client: "c".into(),
        plan: "p".into(),
    };
    let task = f.begin(taken_names(&f), client);
    let status = f.wait(task, OperationState::NeedsDecision);
    assert!(status.has_changes);
    assert_eq!(f.place.tree()["b/3"], "contents of a/3");
    decide_all(&f, task, Resolution::KeepBoth);
    f.wait(task, OperationState::Done);
    assert_eq!(f.place.tree()["b/1 (2)"], "contents of a/1");
}

#[test]
fn a_plan_creates_no_folder_before_names_are_decided() {
    let f = Fixture::new(&["1", "2", "3", "old/2"]);
    let before = f.place.tree();
    let relocation = |from: &str, to: &str| Relocation {
        item: f.item(from),
        path: f.path(to),
    };
    let sort = || Operation::Arrange {
        folders: vec![f.path("new")],
        moves: vec![
            relocation("1", "new/1"),
            relocation("2", "old/2"),
            // Its new name is free as soon as the other one has left.
            relocation("3", "1"),
        ],
        options: TransferOptions::default(),
    };
    let task = f.begin(sort(), Origin::User);
    let status = f.wait(task, OperationState::NeedsDecision);
    assert_eq!((status.open_conflicts, status.has_changes), (1, false));
    assert_eq!(f.place.tree(), before);
    decide_all(&f, task, Resolution::KeepBoth);
    f.wait(task, OperationState::Done);
    let tree = f.place.tree();
    let names: Vec<_> = tree.keys().map(String::as_str).collect();
    assert_eq!(names, ["1", "new/", "new/1", "old/", "old/2", "old/2 (2)"]);
    assert_eq!(tree["1"], "contents of 3");
    assert_eq!(tree["old/2 (2)"], "contents of 2");
}

#[test]
fn taken_names_are_found_without_starting() {
    let f = Fixture::new(&["a/x", "a/y", "b/x"]);
    let taken = |target: &str| {
        let check = CheckTarget {
            items: vec![f.item("a/x"), f.item("a/y")],
            target: f.path(target),
        };
        f.call::<CheckTargetNames>(check).unwrap().taken
    };
    assert_eq!(taken("b"), [true, false]);
    assert_eq!(taken("a"), [false, false], "they are there themselves");
    assert_eq!(taken("missing"), [false, false]);
}

#[test]
fn of_chosen_items_with_one_name_only_the_first_finds_it_free() {
    let f = Fixture::new(&["a/x", "a/y", "b/x", "c/X", "d/", "e/y"]);
    let taken = |items: &[&str], target: &str| {
        let check = CheckTarget {
            items: items.iter().map(|item| f.item(item)).collect(),
            target: f.path(target),
        };
        f.call::<CheckTargetNames>(check).unwrap().taken
    };
    let all = ["a/x", "a/y", "b/x", "c/X"];
    assert_eq!(taken(&all, "d"), [false, false, true, true]);
    assert_eq!(taken(&all, "e"), [false, true, true, true]);
    assert_eq!(taken(&all, "a"), [false, false, true, true]);
    assert_eq!(taken(&["b/x", "a/x"], "a"), [true, false]);
}

#[test]
fn what_was_left_alone_is_counted_in_the_journal() {
    let mut f = Fixture::new(&["a/1", "a/2", "a/3", "b/1", "b/2"]);
    let copy = Operation::Copy {
        items: ["a/1", "a/2", "a/3", "a/4", "a/5"]
            .map(|name| f.item(name))
            .into(),
        target: f.path("b"),
        options: TransferOptions {
            verify: false,
            on_conflict: Some(Resolution::Skip),
        },
    };
    let task = f.begin(copy, Origin::User);
    let status = f.wait(task, OperationState::Partial);
    assert_eq!((status.skipped_items, status.failed_items), (2, 2));
    let entry = f.journal(false).remove(0);
    assert_eq!((entry.items, entry.skipped_items), (1, 2));
    for (failure, skipped) in status.failures.iter().zip([3, 4]) {
        let failures = vec![failure.id];
        f.call::<SkipFailed>(gf_contracts::ops::SkipFailures { task, failures })
            .unwrap();
        let entry = f.journal(false).remove(0);
        assert_eq!((entry.items, entry.skipped_items), (1, skipped));
    }
    let status = f.wait(task, OperationState::Done);
    assert_eq!(status.skipped_items, 4);
    f.restart();
    assert_eq!(f.journal(false)[0].skipped_items, 4);
}

#[test]
fn what_only_reads_is_no_transfer() {
    let f = Fixture::new(&["a/x", "b/x"]);
    let compare = |left: &str| Operation::Compare {
        left: f.path(left),
        right: f.path("b"),
        contents: true,
        recursive: true,
    };
    let checksum = |item: &str| Operation::Checksum {
        items: vec![f.item(item)],
        algorithm: gf_contracts::ops::ChecksumAlgorithm::Sha256,
    };
    for operation in [compare("a"), checksum("a/x")] {
        f.run(operation);
    }
    let task = f.begin(checksum("missing"), Origin::User);
    f.wait(task, OperationState::Failed);
    for part in [JournalPart::Transfers, JournalPart::All] {
        let query = JournalQuery {
            limit: 100,
            part,
            before: None,
        };
        assert!(f.call::<GetJournal>(query).unwrap().entries.is_empty());
    }
}

#[test]
fn nothing_is_tried_again_after_undoing() {
    let f = Fixture::new(&["a", "b/"]);
    let task = f.begin(
        Operation::Move {
            items: vec![f.item("a"), f.item("missing")],
            target: f.path("b"),
            options: TransferOptions::default(),
        },
        Origin::User,
    );
    let status = f.wait(task, OperationState::Partial);
    assert!(status.can_undo && status.failed_items == 1);
    // As if the failure had gone meanwhile, with and without more rights.
    let gone = gf_contracts::ops::RetryFailures {
        task,
        failures: Some(vec![status.failures[0].id + 100]),
    };
    f.call::<RetryFailed>(gone.clone()).unwrap();
    f.call::<RetryElevated>(gone).unwrap();
    assert_eq!(f.wait(task, OperationState::Partial).failed_items, 1);

    let refused = |undone: bool| {
        let status = f.wait(task, OperationState::Partial);
        assert_eq!((status.failed_items, status.failures.len()), (0, 0));
        assert_eq!(status.can_undo, !undone);
        for failures in [None, Some(vec![1])] {
            let retry = gf_contracts::ops::RetryFailures { task, failures };
            let error = f.call::<RetryFailed>(retry.clone()).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest);
            let error = f.call::<RetryElevated>(retry).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest);
        }
    };
    f.undo(None);
    assert_eq!(f.place.tree().keys().collect::<Vec<_>>(), ["a", "b/"]);
    refused(true);
    f.place.put(&["missing"]);
    let redo = f.call::<Redo>(Empty {}).unwrap().task;
    f.wait(redo, OperationState::Done);
    refused(false);
    let tree = f.place.tree();
    assert!(tree.contains_key("missing") && tree.contains_key("b/a"));
}

#[test]
fn transfers_are_listed_and_cleared_and_can_still_be_undone() {
    let mut f = Fixture::new(&["a/x", "b/", "c/", "one"]);
    let list = |f: &Fixture, part| {
        let query = JournalQuery {
            limit: 100,
            part,
            before: None,
        };
        f.call::<GetJournal>(query).unwrap().entries
    };
    f.run(f.rename("one", "two"));
    f.run(f.copy("a", "b", None));
    let missing = f.begin(f.copy("missing", "b", None), Origin::User);
    let failed = f.wait(missing, OperationState::Failed);
    assert!(!failed.has_changes);
    let moved = |f: &Fixture, name: &str| Operation::Move {
        items: vec![f.item(name)],
        target: f.path("c"),
        options: TransferOptions::default(),
    };
    f.run(moved(&f, "two"));
    f.restart();
    let transfers = list(&f, JournalPart::Transfers);
    let states: Vec<_> = transfers.iter().map(|entry| entry.state).collect();
    use OperationState::{Done, Failed};
    assert_eq!(states, [Done, Failed, Done]);
    let copy = &transfers[2];
    assert!(copy.verified && copy.can_undo == cfg!(windows));
    assert_eq!((copy.items, copy.bytes), (2, 15.0));
    assert_eq!(copy.operation.chosen_items, 1);
    assert_eq!(
        copy.operation.sample_kind,
        Some(gf_contracts::FileKind::Folder)
    );
    assert!(transfers[0].at_ms >= copy.at_ms);
    assert_eq!(
        list(&f, JournalPart::All).len(),
        3,
        "without the failed one"
    );
    f.run(f.rename("a/x", "y"));

    // What can still be tried again stays, with its entry.
    let open = f.begin(moved(&f, "later"), Origin::User);
    let open = f.wait(open, OperationState::Failed);
    f.call::<ClearTransfers>(Empty {}).unwrap();
    let left = list(&f, JournalPart::Transfers);
    assert_eq!(left.len(), 1);
    assert_eq!(open.entry.as_ref(), Some(&left[0].id));
    let shown = f.call::<ListOperations>(Empty {}).unwrap().items;
    assert!(shown.len() == 1 && shown[0].task == open.task);
    f.place.put(&["later"]);
    let (task, failures) = (open.task, None);
    f.call::<RetryFailed>(gf_contracts::ops::RetryFailures { task, failures })
        .unwrap();
    assert_eq!(f.wait(task, OperationState::Done).entry, open.entry);
    f.call::<ClearTransfers>(Empty {}).unwrap();
    assert!(list(&f, JournalPart::Transfers).is_empty());
    assert!(f.call::<ListOperations>(Empty {}).unwrap().items.is_empty());
    assert_eq!(list(&f, JournalPart::All).len(), 5);
    for _ in 0..3 {
        f.undo(None);
    }
    let tree = f.place.tree();
    assert!(tree.contains_key("later") && tree.contains_key("two"));
}

#[test]
fn nothing_is_left_to_read_after_clearing_the_records() {
    let f = Fixture::new(&["a/x", "b/", "b/a/x", "one"]);
    f.run(f.rename("one", "two"));
    let waits = f.begin(f.copy("a", "b", None), Origin::User);
    f.wait(waits, OperationState::NeedsDecision);
    f.call::<ClearJournal>(Empty {}).unwrap();
    assert!(f.journal(false).is_empty());
    let left = f.call::<ListOperations>(Empty {}).unwrap().items;
    let left: Vec<_> = left.iter().map(|status| status.task).collect();
    assert_eq!(left, [waits], "only what is not over");
}

/// The application can run in the background for weeks.
#[test]
fn old_records_are_forgotten_while_the_application_runs() {
    let f = Fixture::new(&["one"]);
    f.run(f.rename("one", "two"));
    f.run(f.rename("two", "three"));
    let db = rusqlite::Connection::open(f.place.beside("data").join("operations.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    let older = "UPDATE operations SET at_ms = at_ms - 31 * 86400000 WHERE id = 1";
    assert_eq!(db.execute(older, []).unwrap(), 1);
    let start = Instant::now();
    while f.journal(false).len() > 1 {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(f.journal(false).len(), 1);
}

#[test]
fn what_makes_no_sense_for_a_task_is_refused() {
    let f = Fixture::new(&["a", "b/"]);
    let task = f.begin(f.copy("a", "b", None), Origin::User);
    f.wait(task, OperationState::Done);
    let target = f.path("b");
    let error = f.call::<Redirect>(gf_contracts::ops::ChangeTarget { task, target });
    assert_eq!(error.unwrap_err().code, ErrorCode::InvalidRequest);
    let failures = vec![];
    let error = f.call::<SkipFailed>(gf_contracts::ops::SkipFailures { task, failures });
    assert_eq!(error.unwrap_err().code, ErrorCode::InvalidRequest);
    for failures in [None, Some(vec![]), Some(vec![1])] {
        let retry = gf_contracts::ops::RetryFailures { task, failures };
        let error = f.call::<RetryFailed>(retry.clone());
        assert_eq!(error.unwrap_err().code, ErrorCode::InvalidRequest);
        let error = f.call::<RetryElevated>(retry);
        assert_eq!(error.unwrap_err().code, ErrorCode::InvalidRequest);
    }
    let speeds = f.call::<GetSpeedHistory>(TaskParams { task }).unwrap();
    assert!(speeds.points.len() <= 200);
}

#[test]
fn chosen_items_are_copied_later_and_others_given_up() {
    let f = Fixture::new(&["b/", "x"]);
    let copy = Operation::Copy {
        items: ["x", "1", "2", "3"].map(|name| f.item(name)).into(),
        target: f.path("b"),
        options: TransferOptions::default(),
    };
    let task = f.begin(copy, Origin::User);
    let status = f.wait(task, OperationState::Partial);
    let id = |name: &str| {
        let path = Some(f.path(name));
        let mut failures = status.failures.iter();
        failures.find(|f| f.error.path == path).unwrap().id
    };
    assert_eq!(status.failed_items, 3);
    f.place.put(&["1", "2", "3"]);
    f.call::<RetryFailed>(gf_contracts::ops::RetryFailures {
        task,
        failures: Some(vec![id("2")]),
    })
    .unwrap();
    let start = Instant::now();
    while !f.place.at("b/2").exists() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(f.wait(task, OperationState::Partial).failed_items, 2);
    f.call::<SkipFailed>(gf_contracts::ops::SkipFailures {
        task,
        failures: vec![id("1"), id("3")],
    })
    .unwrap();
    let status = f.wait(task, OperationState::Done);
    assert!(status.can_undo == cfg!(windows) && status.failures.is_empty());
    let tree = f.place.tree();
    assert!(tree.contains_key("b/x") && !tree.contains_key("b/1"));
    let journal = f.journal(false);
    assert_eq!(journal.len(), 1, "one entry for all attempts");
    assert_eq!((journal[0].items, journal[0].state), (2, status.state));
}

/// With the recycle bin of this computer; touches only what the test put there.
#[cfg(windows)]
#[test]
fn items_of_the_recycle_bin_have_names_in_the_list_of_operations() {
    use gf_contracts::ops::{RecycledQuery, RecycledSortKey};
    let names = [1, 2].map(|n| format!("gf-named-{}-{n}.txt", std::process::id()));
    let f = Fixture::new(&[&*names[0], &*names[1]]);
    for name in &names {
        f.run(Operation::Recycle {
            items: vec![f.item(name)],
        });
    }
    let find = || {
        let query = RecycledQuery {
            scope: RecycleScope::All {},
            sort: RecycledSortKey::Name,
            descending: false,
            collation: gf_contracts::browse::ChineseCollation::Pinyin,
            filter: format!("gf-named-{}", std::process::id()),
            kinds: vec![],
            deleted_after_ms: None,
            deleted_before_ms: None,
            limit: 10,
            after: None,
        };
        f.call::<GetRecycled>(query).unwrap().items
    };
    let found = find();
    let ids: Vec<String> = found.iter().map(|item| item.id.clone()).collect();
    assert_eq!(ids.len(), 2);
    let restore = Operation::Restore {
        items: ids[..1].into(),
        target: None,
    };
    let status = f.run(restore);
    let told = (status.operation.chosen_items, status.operation.sample);
    assert_eq!(told, (1, Some(names[0].clone())));
    assert!(status.operation.sample_kind.is_some());
    // So that others know which of several deleted items is back.
    let path = f.path(&names[0]);
    let changes = f.changes();
    let back: Vec<_> = changes.iter().flat_map(|told| &told.restored).collect();
    assert_eq!(back.len(), 1);
    assert_eq!((&back[0].from, &back[0].to), (&path, &path));
    assert_eq!(back[0].deleted_ms, Some(found[0].deleted_ms));
    let status = f.run(Operation::Purge {
        items: ids[1..].into(),
    });
    let told = (status.operation.chosen_items, status.operation.sample);
    assert_eq!(told, (1, Some(names[1].clone())));
    assert!(status.has_changes);
    // Another item can have that path by now.
    let gone = f.path(&names[1]);
    let task = status.task;
    let mut changes = f.changes().into_iter().filter(|change| change.task == task);
    assert!(!changes.any(|change| change.removed.contains(&gone)));
    assert!(find().is_empty());
}
