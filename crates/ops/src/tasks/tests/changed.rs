//! What others are told about the items that an operation changed.

use super::*;
use crate::journal::now_ms;
use gf_contracts::ItemRef;
use gf_contracts::ops::{
    ItemsChanged, JournalPart, JournalQuery, RenameChange, RestoredItem, TransferOptions,
};

type Test = Asked<Faulty<Real>>;

fn place(items: &[&str]) -> Test {
    let place = Place::new();
    place.put(items);
    let disk = with_bin(&place);
    Asked::new(place, Arc::new(disk))
}

fn with_bin(place: &Place) -> Faulty<Real> {
    let disk = Faulty::new(place.real(), 0, Fault::Call).quick();
    disk.with_bin(Some(place.beside("bin")))
}

impl Test {
    fn item(&self, name: &str) -> ItemRef {
        ItemRef::Path {
            path: self.path(name),
        }
    }

    fn begin(&self, operation: Operation, origin: Origin) -> TaskId {
        let plan = self.plan(operation, origin).unwrap();
        self.tasks.start(plan).unwrap()
    }

    /// What is told until the operation has ended.
    fn told(&self, task: TaskId, state: OperationState) -> Vec<ItemsChanged> {
        let start = Instant::now();
        let status = || {
            let mut all = self.tasks.list().into_iter();
            all.find(|status| status.task == task).unwrap()
        };
        while status().state != state {
            assert!(start.elapsed() < Duration::from_secs(20), "{:?}", status());
            std::thread::sleep(Duration::from_millis(2));
        }
        let told = self.out.try_iter().filter_map(|out| match out {
            Out::Items(items) => Some(items),
            _ => None,
        });
        told.filter(|told| told.task == task).collect()
    }

    fn done(&self, operation: Operation) -> Vec<ItemsChanged> {
        self.told(self.begin(operation, Origin::User), OperationState::Done)
    }

    fn turn(&self, redo: bool) -> Vec<ItemsChanged> {
        let (step, next) = if redo {
            let next = self.journal.redoable().unwrap().unwrap();
            (Step::Redo(next.entry), next)
        } else {
            let next = self.journal.undoable().unwrap().unwrap();
            (Step::Undo(next.entry), next)
        };
        let plan = crate::commands::reversal(step, next, false);
        self.told(self.tasks.start(plan).unwrap(), OperationState::Done)
    }

    fn transfer(&self, moves: bool, items: &[&str], target: &str) -> Operation {
        let items = items.iter().map(|name| self.item(name)).collect();
        let target = self.path(target);
        let options = TransferOptions {
            verify: false,
            on_conflict: Some(Resolution::Replace),
        };
        if moves {
            Operation::Move {
                items,
                target,
                options,
            }
        } else {
            Operation::Copy {
                items,
                target,
                options,
            }
        }
    }

    /// From and to the same path.
    fn back(&self, name: &str) -> RestoredItem {
        RestoredItem {
            from: self.path(name),
            to: self.path(name),
            deleted_ms: None,
        }
    }
}

fn places(items: &[RestoredItem]) -> Vec<(&str, &str)> {
    items.iter().map(|item| (&*item.from, &*item.to)).collect()
}

#[test]
fn a_change_names_the_folder_that_the_user_chose() {
    let f = place(&["a/x", "a/y", "a/z", "b/"]);
    let before = now_ms();
    let copied = f.done(f.transfer(false, &["a/x"], "b"));
    assert_eq!(copied.len(), 1);
    assert_eq!(copied[0].destination, Some(f.path("b")));
    assert_eq!(copied[0].created, [f.path("b/x")]);
    let first = copied[0].started_ms;
    assert!((before..=now_ms()).contains(&first));
    // Nobody chose anything now, and it begins anew.
    std::thread::sleep(Duration::from_millis(5));
    let undone = f.turn(false);
    assert_eq!(undone[0].destination, None);
    assert!(undone[0].started_ms > first);
    std::thread::sleep(Duration::from_millis(5));
    let redone = f.turn(true);
    assert_eq!(redone[0].destination, None);
    assert!(redone[0].started_ms > undone[0].started_ms);

    let moved = f.done(f.transfer(true, &["a/y"], "b"));
    assert_eq!(moved[0].destination, Some(f.path("b")));
    let plan = Origin::Ai { plan: "1".into() };
    let task = f.begin(f.transfer(false, &["a/z"], "b"), plan);
    let by_assistant = f.told(task, OperationState::Done);
    assert_eq!(by_assistant[0].destination, None);

    let folder = |items| Operation::CreateFolder {
        parent: f.path("b"),
        name: "new".into(),
        items,
        copy: false,
    };
    let filled = f.done(folder(vec![f.item("b/x"), f.item("b/y")]));
    let made = f.place.at("b").join("new");
    let made = made.exists().then(|| f.path("b/new"));
    assert!(made.is_some());
    assert!(filled.iter().all(|told| told.destination == made));
    let empty = f.done(Operation::CreateFolder {
        parent: f.path("a"),
        name: "empty".into(),
        items: vec![],
        copy: false,
    });
    assert_eq!(empty[0].destination, None);
    assert_eq!(empty[0].created, [f.path("a/empty")]);
}

#[test]
fn trying_again_begins_anew() {
    let f = place(&["a/x", "b/"]);
    let missing = f.transfer(false, &["a/x", "a/later"], "b");
    let task = f.begin(missing, Origin::User);
    let first = f.told(task, OperationState::Partial).remove(0);
    std::thread::sleep(Duration::from_millis(5));
    f.place.put(&["a/later"]);
    let error = f.tasks.failures(task, 0, 9).unwrap().remove(0);
    assert_eq!(error.error.code, ErrorCode::NotFound);
    f.tasks.retry(task, None, None).unwrap();
    let second = f.told(task, OperationState::Done).remove(0);
    assert!(second.started_ms > first.started_ms);
    assert_eq!(second.destination, Some(f.path("b")));
    assert_eq!(second.created, [f.path("b/later")]);
}

/// A target that is neither among the removed items nor a source was free before.
#[test]
fn what_is_replaced_is_told_with_its_successor() {
    for moves in [false, true] {
        for bin in [true, false] {
            let place = Place::new();
            place.put(&["a/new", "a/x", "b/x"]);
            let disk = match bin {
                true => with_bin(&place),
                false => with_bin(&place).with_bin(None),
            };
            let f = Asked::new(place, Arc::new(disk));
            let task = f.begin(f.transfer(moves, &["a/new", "a/x"], "b"), Origin::User);
            if !bin {
                let status = f.until(OperationState::NeedsDecision);
                let replace = ConflictDecision {
                    conflict: status.conflicts[0].id,
                    resolution: Resolution::Replace,
                };
                f.tasks.resolve(task, &[replace], None).unwrap();
            }
            let told = f.told(task, OperationState::Done);
            let arrived = |told: &ItemsChanged, path: &str| {
                let moved = told.moved.iter().map(|change| &change.to);
                moved.chain(&told.created).any(|to| *to == f.path(path))
            };
            let with = told.iter().find(|told| arrived(told, "b/x")).unwrap();
            assert_eq!(with.removed, [f.path("b/x")], "{moves} {bin}");
            assert!(told.iter().any(|told| arrived(told, "b/new")));
            let removed = told.iter().map(|told| told.removed.len()).sum::<usize>();
            assert_eq!(removed, 1);
        }
    }
}

#[test]
fn items_that_come_back_are_restored_and_not_created() {
    let f = place(&["a/x", "a/f/y", "b/x"]);
    f.done(f.transfer(false, &["a/x", "a/f"], "b"));
    // The copies leave before what they replaced comes back.
    let undone = f.turn(false);
    let removed: Vec<_> = undone
        .iter()
        .flat_map(|told| told.removed.clone())
        .collect();
    assert_eq!(removed.len(), 2, "{undone:?}");
    let last = undone.last().unwrap();
    assert!(last.removed.is_empty() && last.created.is_empty());
    assert_eq!(places(&last.restored), places(&[f.back("b/x")]));
    // The copies come from the recycle bin again.
    let redone = f.turn(true);
    let restored: Vec<_> = redone
        .iter()
        .flat_map(|told| told.restored.clone())
        .collect();
    let mut restored = places(&restored);
    restored.sort_unstable();
    assert_eq!(restored, places(&[f.back("b/f"), f.back("b/x")]));
    assert!(redone.iter().all(|told| told.created.is_empty()));
    let removed: Vec<_> = redone
        .iter()
        .flat_map(|told| told.removed.clone())
        .collect();
    assert_eq!(removed, [f.path("b/x")]);
}

/// Uniting folders deletes the source folder, which undoing creates again.
#[test]
fn a_folder_that_is_made_again_has_no_date() {
    let f = place(&["a/f/x", "b/f/y"]);
    let united = f.done(f.transfer(true, &["a/f"], "b"));
    let removed: Vec<_> = united
        .iter()
        .flat_map(|told| told.removed.clone())
        .collect();
    assert_eq!(removed, [f.path("a/f")]);
    let undone = f.turn(false);
    let restored: Vec<_> = undone
        .iter()
        .flat_map(|told| told.restored.clone())
        .collect();
    assert_eq!(places(&restored), places(&[f.back("a/f")]));
    assert_eq!(restored[0].deleted_ms, None);
    let moved = undone.iter().flat_map(|told| &told.moved);
    assert_eq!(
        moved.map(|change| &*change.to).collect::<Vec<_>>(),
        [f.path("a/f/x")]
    );
    // The folder is there before anything goes into it.
    assert!(undone[0].moved.is_empty() || !undone[0].restored.is_empty());
}

/// The bin cannot take the copies again, as with a drive that has none.
#[test]
fn an_operation_that_would_need_a_missing_bin_cannot_be_undone() {
    let place = Place::new();
    place.put(&["a/x", "b/", "z"]);
    let disk = with_bin(&place).with_bin(None);
    let f = Asked::new(place, Arc::new(disk));
    let rename = Operation::Rename {
        changes: vec![RenameChange {
            item: f.item("z"),
            new_name: "zz".into(),
        }],
    };
    f.done(rename);
    f.done(f.transfer(false, &["a/x"], "b"));
    let status = f.tasks.list();
    let copy = status
        .iter()
        .find(|status| status.operation.kind == OperationKind::Copy);
    assert!(!copy.unwrap().can_undo);
    let entries = f.journal.entries(&JournalQuery {
        limit: 9,
        part: JournalPart::All,
        before: None,
    });
    let entries = entries.unwrap().entries;
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.can_undo)
            .collect::<Vec<_>>(),
        [false, true]
    );

    // Whoever tries it all the same is told, and the change before is the next.
    let next = f.journal.undoable().unwrap().unwrap();
    let plan = crate::commands::reversal(Step::Undo(next.entry), next, true);
    let undo = f.tasks.start(plan).unwrap();
    f.told(undo, OperationState::Failed);
    let error = f.tasks.failures(undo, 0, 9).unwrap().remove(0).error;
    assert_eq!(error.code, ErrorCode::NoRecycleBin);
    assert!(f.place.tree().contains_key("b/x"));
    f.turn(false);
    assert!(f.place.tree().contains_key("z"));
}

/// What the first attempt put into the recycle bin takes up room there also for the second one.
#[test]
fn trying_again_does_not_make_room_in_the_recycle_bin() {
    let place = Place::new();
    place.put(&["1", "2"]);
    // For one of the two.
    let disk = with_bin(&place).with_purging_bin("contents of 1".len() as u64 + 5);
    let f = Asked::new(place, Arc::new(disk));
    let recycle = Operation::Recycle {
        items: vec![f.item("1"), f.item("2")],
    };
    let task = f.begin(recycle, Origin::User);
    f.told(task, OperationState::Partial);
    for _ in 0..2 {
        let error = f.tasks.failures(task, 0, 9).unwrap().remove(0).error;
        assert_eq!(error.code, ErrorCode::NoRecycleBin);
        assert_eq!(error.path, Some(f.path("2")));
        assert_eq!(f.place.contents().len(), 2);
        f.tasks.retry(task, None, None).unwrap();
        f.told(task, OperationState::Partial);
    }
    f.turn(false);
    assert_eq!(f.place.tree().len(), 2);
}
