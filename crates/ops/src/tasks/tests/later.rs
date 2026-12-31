//! Undoing while something else still runs.

use super::*;
use crate::tasks::Wanted;
use gf_contracts::ItemRef;
use gf_contracts::ops::RenameChange;

type Test = Asked<Faulty<Real>>;

fn place(items: &[&str]) -> Test {
    let place = Place::new();
    place.put(items);
    let disk = Faulty::new(place.real(), 0, Fault::Call).quick();
    let disk = disk.with_bin(Some(place.beside("bin")));
    Asked::new(place, Arc::new(disk))
}

impl Test {
    fn rename(&self, from: &str, to: &str) -> Plan {
        let changes = vec![RenameChange {
            item: ItemRef::Path {
                path: self.path(from),
            },
            new_name: to.into(),
        }];
        self.plan(Operation::Rename { changes }, Origin::User)
            .unwrap()
    }

    /// Renames once `go` says so, and begins now.
    fn rename_later(&self, from: &str, to: &str, go: &Arc<Mutex<bool>>) -> TaskId {
        let mut plan = self.rename(from, to);
        let (go, mut work) = (go.clone(), plan.work);
        plan.work = Box::new(Doing(move |tools: &Tools<'_>| {
            while !*go.lock().unwrap() {
                tools.control.check()?;
                std::thread::sleep(Duration::from_millis(1));
            }
            work.run(tools)
        }));
        self.tasks.start(plan).unwrap()
    }

    fn of(&self, task: TaskId) -> OperationStatus {
        let mut all = self.tasks.list().into_iter();
        all.find(|status| status.task == task).unwrap()
    }

    fn ends(&self, task: TaskId, state: OperationState) {
        let start = Instant::now();
        while self.of(task).state != state {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{:?}",
                self.of(task)
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn names(&self) -> Vec<String> {
        self.place.tree().into_keys().collect()
    }
}

/// The requests are answered at once, and take back what was the latest change when they came.
#[test]
fn undoing_during_a_long_change_holds_up_nobody() {
    let f = place(&["1", "2", "3"]);
    let first = f.tasks.start(f.rename("1", "one")).unwrap();
    f.ends(first, OperationState::Done);
    let go = Arc::default();
    let long = f.rename_later("2", "two", &go);
    let start = Instant::now();
    let undo = f.tasks.turn_back(Wanted::Latest).unwrap();
    let again = f.tasks.turn_back(Wanted::Latest).unwrap();
    // This is newer than what the user saw.
    let other = f.tasks.start(f.rename("3", "three")).unwrap();
    f.ends(other, OperationState::Done);
    assert!(start.elapsed() < Duration::from_secs(4));
    for task in [undo, again] {
        let status = f.of(task);
        assert_eq!(status.state, OperationState::Preparing);
        assert_eq!(status.step, OperationStep::Undo);
        assert!(!status.has_changes);
    }
    assert_eq!(f.of(undo).operation.sample.as_deref(), Some("2"));
    assert_eq!(f.names(), ["2", "one", "three"]);

    *go.lock().unwrap() = true;
    f.ends(long, OperationState::Done);
    f.ends(undo, OperationState::Done);
    f.ends(again, OperationState::Done);
    assert_eq!(f.of(again).operation.sample.as_deref(), Some("1"));
    assert_eq!(f.names(), ["1", "2", "three"]);
}

#[test]
fn undoing_that_waits_can_be_cancelled() {
    let f = place(&["1"]);
    let go = Arc::default();
    let long = f.rename_later("1", "one", &go);
    let undo = f.tasks.turn_back(Wanted::Latest).unwrap();
    f.tasks.cancel(undo).unwrap();
    f.ends(undo, OperationState::Cancelled);
    let status = f.of(undo);
    assert!(!status.has_changes && status.failed_items == 0);
    assert_eq!(f.of(long).state, OperationState::Preparing);
    *go.lock().unwrap() = true;
    f.ends(long, OperationState::Done);
    assert_eq!(f.names(), ["one"]);
}

/// The one before it is not what the user meant.
#[test]
fn a_newer_change_of_the_same_file_stops_undoing() {
    let f = place(&["1", "2"]);
    let first = f.tasks.start(f.rename("1", "one")).unwrap();
    f.ends(first, OperationState::Done);
    let second = f.tasks.start(f.rename("2", "two")).unwrap();
    f.ends(second, OperationState::Done);
    let go = Arc::default();
    let long = f.rename_later("missing", "found", &go);
    let undo = f.tasks.turn_back(Wanted::Latest).unwrap();
    let other = f.tasks.start(f.rename("two", "deux")).unwrap();
    f.ends(other, OperationState::Done);
    *go.lock().unwrap() = true;
    f.ends(long, OperationState::Failed);
    f.ends(undo, OperationState::Failed);
    let error = f.tasks.failures(undo, 0, 9).unwrap().remove(0).error;
    assert_eq!(error.code, ErrorCode::Superseded);
    assert_eq!(f.names(), ["deux", "one"]);
    // Nothing is left that could be tried again.
    assert!(f.tasks.retry(undo, None, None).is_err());
}

#[test]
fn what_was_undone_is_done_again_in_the_order_of_the_requests() {
    let f = place(&["1", "2"]);
    let go = Arc::default();
    let long = f.rename_later("1", "one", &go);
    let undo = f.tasks.turn_back(Wanted::Latest).unwrap();
    let redo = f.tasks.turn_back(Wanted::Redo).unwrap();
    // Without the wait, this would leave nothing to do again.
    let other = f.tasks.start(f.rename("2", "two")).unwrap();
    f.ends(other, OperationState::Done);
    *go.lock().unwrap() = true;
    for task in [long, undo, redo] {
        f.ends(task, OperationState::Done);
    }
    assert_eq!(f.of(redo).step, OperationStep::Redo);
    assert_eq!(f.names(), ["one", "two"]);
}

#[test]
fn undoing_does_not_wait_for_ever_for_a_change_that_is_paused() {
    let f = place(&["1"]);
    let go = Arc::default();
    let long = f.rename_later("1", "one", &go);
    f.tasks.pause(long).unwrap();
    let undo = f.tasks.turn_back(Wanted::Latest).unwrap();
    f.ends(undo, OperationState::Failed);
    let error = f.tasks.failures(undo, 0, 9).unwrap().remove(0).error;
    assert_eq!(error.code, ErrorCode::InUse);
    f.tasks.cancel(long).unwrap();
}

#[test]
fn an_entry_that_is_not_there_is_refused_at_once() {
    let f = place(&["1"]);
    let go = Arc::default();
    let long = f.rename_later("1", "one", &go);
    let result = f.tasks.turn_back(Wanted::Entry("77".into()));
    assert_eq!(result.unwrap_err().code, ErrorCode::NotFound);
    f.tasks.cancel(long).unwrap();
}

/// It began before all others, and its failures are of interest.
#[test]
fn a_long_operation_stays_in_the_list_after_many_short_ones() {
    let f = place(&["1"]);
    let go = Arc::default();
    let long = f.rename_later("1", "one", &go);
    for number in 0..110 {
        let missing = format!("missing {number}");
        let task = f.tasks.start(f.rename(&missing, "found")).unwrap();
        f.ends(task, OperationState::Failed);
    }
    *go.lock().unwrap() = true;
    f.ends(long, OperationState::Done);
    let next = f.tasks.start(f.rename("one", "1")).unwrap();
    f.ends(next, OperationState::Done);
    assert_eq!(f.of(long).state, OperationState::Done);
    assert!(f.tasks.list().len() <= 101);
}
