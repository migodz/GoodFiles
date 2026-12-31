use super::*;
use crate::disk::faulty::{Fault, Faulty};
use crate::disk::frail::Frail;
use crate::testing::{Place, Real};
use crate::transfer::{Entry, Mode, Transfer};
use crate::work::Tools;
use gf_contracts::ErrorInfo;
use gf_contracts::ops::OperationKind;
use std::sync::mpsc;
use std::time::Instant;

mod changed;
mod later;

/// Work that ends when the test says so.
struct Steps {
    begun: mpsc::Sender<&'static str>,
    name: &'static str,
    go: Arc<Mutex<bool>>,
    failures: Vec<ErrorInfo>,
}

impl Work for Steps {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        self.begun.send(self.name).unwrap();
        tools.watch.total(3, 0);
        tools.watch.phase(crate::transfer::Phase::Running);
        while !*self.go.lock().unwrap() {
            tools.control.check()?;
            std::thread::sleep(Duration::from_millis(1));
        }
        for _ in 0..3 {
            tools.control.finished_item();
        }
        Ok(std::mem::take(&mut self.failures))
    }
}

struct Fixture {
    tasks: Tasks,
    out: mpsc::Receiver<Out>,
    begun: mpsc::Receiver<&'static str>,
    begin: mpsc::Sender<&'static str>,
    go: Arc<Mutex<bool>>,
    place: Place,
    journal: Journal,
}

impl Fixture {
    fn new() -> Self {
        let place = Place::new();
        let disk = crate::disk::system();
        let journal = place.journal(disk.clone());
        let (send, out) = mpsc::channel();
        let send = Mutex::new(send);
        let tasks = Tasks::new(disk, journal.clone(), Arc::default(), move |out| {
            let _ = send.lock().unwrap().send(out);
        });
        let (begin, begun) = mpsc::channel();
        Self {
            tasks,
            out,
            begun,
            begin,
            go: Arc::default(),
            place,
            journal,
        }
    }

    fn start(&self, name: &'static str, heavy: bool, failures: Vec<ErrorInfo>) -> TaskId {
        self.start_work(
            heavy,
            Steps {
                begun: self.begin.clone(),
                name,
                go: self.go.clone(),
                failures,
            },
        )
    }

    fn start_work(&self, heavy: bool, work: impl Work + 'static) -> TaskId {
        self.tasks.start(Self::plan_of(heavy, work)).unwrap()
    }

    fn plan_of(heavy: bool, work: impl Work + 'static) -> Plan {
        Plan {
            sample: None,
            verified: false,
            request: None,
            summary: OperationSummary {
                kind: OperationKind::Copy,
                origin: Origin::User,
                source: None,
                target: None,
                chosen_items: 0,
                sample: None,
                sample_kind: None,
            },
            step: Step::Do,
            work: Box::new(work),
            heavy,
            recorded: true,
            rest: None,
            passes: false,
            destination: None,
        }
    }

    fn next(&self) -> Option<&'static str> {
        self.begun.recv_timeout(Duration::from_millis(100)).ok()
    }

    fn began(&self) -> &'static str {
        self.begun.recv_timeout(Duration::from_secs(20)).unwrap()
    }

    fn open(&self) {
        *self.go.lock().unwrap() = true;
    }

    fn status(&self, task: TaskId) -> OperationStatus {
        let list = self.tasks.list();
        list.into_iter().find(|s| s.task == task).unwrap()
    }

    fn state(&self, task: TaskId) -> OperationState {
        self.status(task).state
    }

    fn wait(&self, task: TaskId, wanted: OperationState) {
        let start = Instant::now();
        while self.state(task) != wanted {
            let state = self.state(task);
            assert!(start.elapsed() < Duration::from_secs(20), "{state:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn heavy_operations_take_turns_and_quick_ones_do_not_wait() {
    let f = Fixture::new();
    for name in ["1", "2", "3"] {
        f.start(name, true, vec![]);
    }
    let mut first = [f.began(), f.began(), f.began()];
    first.sort_unstable();
    assert_eq!(first, ["1", "2", "3"]);
    let four = f.start("4", true, vec![]);
    let five = f.start("5", true, vec![]);
    assert_eq!(f.next(), None);
    assert_eq!(f.state(four), OperationState::Queued);
    f.start("quick", false, vec![]);
    assert_eq!(f.began(), "quick");

    // One that is paused gives its place away, and gets one again when its turn comes.
    let one = TaskId(1);
    f.tasks.pause(one).unwrap();
    assert_eq!(f.began(), "4");
    assert_eq!(f.state(one), OperationState::Paused);
    f.tasks.resume(one).unwrap();
    assert_eq!(f.state(one), OperationState::Queued);
    // One that has not begun is cancelled at once.
    f.tasks.cancel(five).unwrap();
    assert_eq!(f.state(five), OperationState::Cancelled);
    f.tasks.cancel(TaskId(2)).unwrap();
    f.wait(TaskId(2), OperationState::Cancelled);
    f.wait(one, OperationState::Running);
    f.open();
    for task in [one, TaskId(3), four] {
        f.wait(task, OperationState::Done);
    }
    assert_eq!(f.next(), None, "a cancelled operation never begins");
}

#[test]
fn a_paused_operation_that_has_not_begun_waits_for_the_user() {
    let f = Fixture::new();
    for name in ["1", "2", "3", "4"] {
        f.start(name, true, vec![]);
    }
    let four = TaskId(4);
    f.tasks.pause(four).unwrap();
    f.open();
    for task in 1..=3 {
        f.wait(TaskId(task), OperationState::Done);
    }
    assert_eq!(f.state(four), OperationState::Paused);
    f.tasks.resume(four).unwrap();
    f.wait(four, OperationState::Done);
}

#[test]
fn failures_are_listed_and_tried_again() {
    let f = Fixture::new();
    f.open();
    let failure = |name: &str| ErrorInfo::new(ErrorCode::InUse).at(name);
    let task = f.start("1", true, vec![failure("a"), failure("b")]);
    f.wait(task, OperationState::Partial);
    let status = f.tasks.list().remove(0);
    assert_eq!((status.failed_items, status.done_items), (2, 3));
    let page = f.tasks.failures(task, 1, 5).unwrap();
    assert!(page.len() == 1 && page[0].error == failure("b"));
    f.tasks.retry(task, None, None).unwrap();
    f.wait(task, OperationState::Done);
    assert!(f.tasks.retry(task, None, None).is_err(), "nothing is left");
    assert!(f.tasks.pause(task).is_err());
    let all = f.start("2", false, vec![failure("a"), failure("b"), failure("c")]);
    f.wait(all, OperationState::Failed);
}

#[test]
fn the_last_status_is_the_final_one() {
    let f = Fixture::new();
    f.open();
    let tasks: Vec<TaskId> = (0..20).map(|_| f.start("1", true, vec![])).collect();
    for task in &tasks {
        f.wait(*task, OperationState::Done);
    }
    f.tasks.stop(Duration::from_secs(20));
    let mut last = std::collections::HashMap::new();
    for out in f.out.try_iter() {
        if let Out::Status(status) = out {
            last.insert(status.task, status.state);
        }
    }
    assert_eq!(last.len(), tasks.len());
    assert!(last.values().all(|state| *state == OperationState::Done));
}

#[test]
fn stopping_cancels_what_runs() {
    let f = Fixture::new();
    let task = f.start("1", true, vec![]);
    f.began();
    f.tasks.pause(task).unwrap();
    let start = Instant::now();
    f.tasks.stop(Duration::from_secs(20));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(f.state(task), OperationState::Cancelled);
}

#[test]
fn work_that_panics_ends_as_failed() {
    struct Broken;
    impl Work for Broken {
        fn run(&mut self, _: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
            panic!("broken work");
        }
    }
    let f = Fixture::new();
    let task = f.start("1", true, vec![]);
    let summary = f.tasks.list().remove(0).operation;
    let broken = f.tasks.start(Plan {
        sample: None,
        verified: false,
        request: None,
        summary,
        step: Step::Do,
        work: Box::new(Broken),
        heavy: true,
        recorded: true,
        rest: None,
        passes: false,
        destination: None,
    });
    f.wait(broken.unwrap(), OperationState::Failed);
    f.open();
    f.wait(task, OperationState::Done);
}

/// Work whose steps are written in the test.
struct Doing<F>(F);

impl<F: FnMut(&Tools<'_>) -> Result<Vec<ErrorInfo>> + Send> Work for Doing<F> {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        (self.0)(tools)
    }
}

#[test]
fn an_operation_that_halts_says_why_and_gives_its_place_away() {
    let f = Fixture::new();
    let full = PauseReason::DiskFull {
        path: "D:\\".into(),
        missing_bytes: 5.0,
    };
    let halting = (0..PLACES).map(|_| {
        let reason = full.clone();
        let mut halted = false;
        let work = move |tools: &Tools<'_>| {
            if !std::mem::replace(&mut halted, true) {
                tools.control.halt(reason.clone())?;
            }
            tools.watch.total(1, 0);
            tools.control.finished_item();
            Ok(vec![])
        };
        f.start_work(true, Doing(work))
    });
    let halting: Vec<TaskId> = halting.collect();
    for task in &halting {
        f.wait(*task, OperationState::Paused);
        let status = f.status(*task);
        assert_eq!(status.paused, Some(full.clone()));
        assert!(!status.has_changes);
    }
    let next = f.start("next", true, vec![]);
    assert_eq!(f.began(), "next");
    f.tasks.resume(halting[0]).unwrap();
    f.wait(halting[0], OperationState::Done);
    f.tasks.cancel(halting[1]).unwrap();
    f.wait(halting[1], OperationState::Cancelled);
    f.tasks.pause(halting[2]).unwrap();
    assert_eq!(f.status(halting[2]).paused, Some(PauseReason::User));
    f.tasks.resume(halting[2]).unwrap();
    f.wait(halting[2], OperationState::Done);
    f.open();
    f.wait(next, OperationState::Done);
}

#[test]
fn a_connection_that_is_there_again_lets_the_operation_go_on() {
    let f = Fixture::new();
    let share = f.place.at("share");
    let path = crate::paths::shown(&share);
    let mut tries = 0;
    let work = move |tools: &Tools<'_>| {
        while tools.disk.facts(&share).is_err() {
            tries += 1;
            assert!(tries < 5, "asked again and again");
            tools
                .control
                .halt(PauseReason::ConnectionLost { path: path.clone() })?;
        }
        Ok(vec![])
    };
    let task = f.start_work(true, Doing(work));
    f.wait(task, OperationState::Paused);
    std::thread::sleep(Duration::from_millis(1300));
    assert_eq!(f.state(task), OperationState::Paused);
    f.place.put(&["share/"]);
    f.wait(task, OperationState::Done);
}

/// Fails for some names, one after another when the test lets it.
struct Names {
    begun: mpsc::Sender<&'static str>,
    names: Vec<&'static str>,
    bad: Vec<&'static str>,
    go: Arc<Mutex<bool>>,
}

impl Work for Names {
    fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
        tools.watch.total(self.names.len() as i64, 0);
        for name in &self.names {
            self.begun.send(name).unwrap();
            tools.control.finished_item();
        }
        while !*self.go.lock().unwrap() {
            tools.control.check()?;
            std::thread::sleep(Duration::from_millis(1));
        }
        self.names.retain(|name| self.bad.contains(name));
        self.bad.retain(|name| *name == "never");
        let errors = self.names.iter();
        Ok(errors
            .map(|name| ErrorInfo::new(ErrorCode::InUse).at(*name))
            .collect())
    }

    fn split(&mut self, chosen: &[usize]) -> Option<Box<dyn Work>> {
        Some(Box::new(Self {
            begun: self.begun.clone(),
            names: crate::work::take_chosen(&mut self.names, chosen),
            bad: self.bad.clone(),
            go: self.go.clone(),
        }))
    }
}

impl Fixture {
    fn names(&self, names: &[&'static str], bad: &[&'static str]) -> TaskId {
        self.start_work(
            true,
            Names {
                begun: self.begin.clone(),
                names: names.to_vec(),
                bad: bad.to_vec(),
                go: self.go.clone(),
            },
        )
    }

    fn failed(&self, task: TaskId) -> Vec<(u32, String)> {
        let failures = self.tasks.failures(task, 0, 100).unwrap().into_iter();
        failures.map(|f| (f.id, f.error.path.unwrap())).collect()
    }

    fn close(&self) {
        *self.go.lock().unwrap() = false;
    }
}

#[test]
fn chosen_failures_are_tried_again_also_while_others_are() {
    let f = Fixture::new();
    f.open();
    let task = f.names(&["good", "a", "b", "never"], &["a", "b", "never"]);
    f.wait(task, OperationState::Partial);
    let ids = f.failed(task);
    let id = |index: usize| ids[index].0;
    for _ in 0..4 {
        f.began();
    }
    f.close();
    f.tasks.retry(task, Some(&[id(1)]), None).unwrap();
    assert_eq!(f.began(), "b");
    assert_eq!(f.failed(task), [ids[0].clone(), ids[2].clone()]);
    f.tasks.retry(task, Some(&[id(1)]), None).unwrap();
    assert_eq!(f.failed(task).len(), 2, "it is being tried already");
    f.tasks.skip(task, &[id(1)]).unwrap();
    assert_eq!(f.status(task).skipped_items, 0);
    assert!(f.tasks.retry(task, Some(&[]), None).is_err());
    // One that is no longer there is passed over, also with more rights.
    f.tasks.retry(task, Some(&[99]), None).unwrap();
    assert!(!f.tasks.can_retry(task, Some(&[99])).unwrap());
    f.tasks.retry(task, Some(&[id(2)]), None).unwrap();
    assert_eq!(f.next(), None, "one after another");
    f.open();
    assert_eq!(f.began(), "never");
    f.wait(task, OperationState::Partial);
    let left = f.failed(task);
    assert_eq!(left[0], ids[0]);
    assert!(left.len() == 2 && left[1].1 == "never" && left[1].0 > id(2));
    f.tasks.retry(task, Some(&[id(0)]), None).unwrap();
    f.wait(task, OperationState::Partial);
    assert_eq!(f.failed(task).len(), 1);
}

#[test]
fn an_operation_has_no_entry_while_it_is_tried_again() {
    let f = Fixture::new();
    f.open();
    let task = f.names(&["good", "a", "never"], &["a", "never"]);
    f.wait(task, OperationState::Partial);
    let entry = f.status(task).entry;
    assert!(entry.is_some());
    for _ in 0..3 {
        f.began();
    }
    f.close();
    f.tasks.retry(task, None, None).unwrap();
    assert_eq!(f.began(), "a");
    assert_eq!(f.status(task).entry, None);
    f.open();
    f.wait(task, OperationState::Partial);
    assert_eq!(f.status(task).entry, entry);
}

#[test]
fn giving_failures_up_decides_how_an_operation_ended() {
    let f = Fixture::new();
    f.open();
    let ended = |task| {
        let query = gf_contracts::ops::JournalQuery {
            limit: 10,
            part: gf_contracts::ops::JournalPart::Transfers,
            before: None,
        };
        let entries = f.journal.entries(&query).unwrap().entries;
        assert_eq!(entries[0].state, f.state(task));
        entries[0].state
    };
    let some = f.names(&["good", "a", "b"], &["a", "b"]);
    f.wait(some, OperationState::Partial);
    let ids = f.failed(some);
    assert!(f.tasks.skip(some, &[]).is_err());
    f.tasks.skip(some, &[99]).unwrap();
    assert_eq!(f.failed(some), ids);
    f.tasks.skip(some, &[ids[0].0]).unwrap();
    assert_eq!(f.failed(some), ids[1..]);
    assert_eq!(ended(some), OperationState::Partial);
    f.tasks.skip(some, &[ids[1].0]).unwrap();
    assert_eq!(ended(some), OperationState::Done);
    assert_eq!(f.status(some).skipped_items, 2);
    assert!(f.tasks.can_retry(some, None).is_err());
    let none = f.names(&["a"], &["a"]);
    f.wait(none, OperationState::Failed);
    assert_eq!(ended(none), OperationState::Failed);
    f.tasks.skip(none, &[f.failed(none)[0].0]).unwrap();
    assert_eq!(ended(none), OperationState::Cancelled);
}

/// Operations as the user begins them.
struct Asked<D> {
    place: Place,
    disk: Arc<D>,
    journal: Journal,
    tasks: Tasks,
    out: mpsc::Receiver<Out>,
}

/// The disk is full.
fn narrow(items: &[&str]) -> Asked<Frail<Real>> {
    let place = Place::new();
    place.put(items);
    let disk = place.frail();
    disk.has(Some(3));
    Asked::new(place, disk)
}

impl<D: Disk + 'static> Asked<D> {
    fn new(place: Place, disk: Arc<D>) -> Self {
        let journal = place.journal(disk.clone());
        let (send, out) = mpsc::channel();
        let send = Mutex::new(send);
        let tasks = Tasks::new(disk.clone(), journal.clone(), Arc::default(), move |out| {
            let _ = send.lock().unwrap().send(out);
        });
        Self {
            place,
            disk,
            journal,
            tasks,
            out,
        }
    }

    fn path(&self, name: &str) -> String {
        crate::paths::shown(&self.place.at(name))
    }

    fn plan(&self, operation: Operation, origin: Origin) -> Result<Plan> {
        let resolve = |item: &gf_contracts::ItemRef| match item {
            gf_contracts::ItemRef::Path { path } => crate::paths::exact(path.as_ref()),
            _ => Err(ErrorCode::NotFound.into()),
        };
        crate::commands::plan(operation, origin, &*self.disk, &resolve)
    }

    fn copy(&self, items: &[&str], target: &str, on_conflict: Option<Resolution>) -> TaskId {
        let item = |name: &&str| gf_contracts::ItemRef::Path {
            path: self.path(name),
        };
        let copy = Operation::Copy {
            items: items.iter().map(item).collect(),
            target: self.path(target),
            options: gf_contracts::ops::TransferOptions {
                verify: false,
                on_conflict,
            },
        };
        let plan = self.plan(copy, Origin::User).unwrap();
        self.tasks.start(plan).unwrap()
    }

    fn status(&self) -> OperationStatus {
        self.tasks.list().remove(0)
    }

    fn until(&self, state: OperationState) -> OperationStatus {
        let start = Instant::now();
        loop {
            let status = self.status();
            if status.state == state {
                return status;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{status:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn until_full(&self) -> OperationStatus {
        let status = self.until(OperationState::Paused);
        assert!(matches!(status.paused, Some(PauseReason::DiskFull { .. })));
        status
    }

    fn to(&self, target: &str) -> Result<()> {
        let target = self.path(target);
        self.tasks.redirect(TaskId(1), |request, origin| {
            self.plan(crate::commands::with_target(request, target)?, origin)
        })
    }
}

#[test]
fn an_operation_without_space_goes_somewhere_else() {
    let f = narrow(&["a/x", "a/y", "full/", "other/"]);
    let task = f.copy(&["a"], "full", None);
    assert!(!f.until_full().has_changes);
    // Nowhere is more space yet.
    f.to("other").unwrap();
    f.until_full();
    f.disk.has(None);
    f.to("other").unwrap();
    let end = f.until(OperationState::Done);
    assert_eq!((end.task, f.tasks.list().len()), (task, 1));
    assert_eq!(end.operation.target, Some(f.path("other")));
    assert_eq!(
        end.operation.sample_kind,
        Some(gf_contracts::FileKind::Folder)
    );
    assert!(f.to("full").is_err(), "it is over");
    let tree = f.place.tree();
    assert!(tree.contains_key("other/a/x") && !tree.contains_key("full/a/"));
    let query = gf_contracts::ops::JournalQuery {
        limit: 10,
        part: gf_contracts::ops::JournalPart::Transfers,
        before: None,
    };
    let entries = f.journal.entries(&query).unwrap().entries;
    assert_eq!(entries.len(), 1);
    assert!(entries[0].items == 3 && entries[0].bytes > 0.0);
    assert_eq!(end.entry.as_ref(), Some(&entries[0].id));
}

#[test]
fn an_archive_gets_the_next_free_name_at_another_place() {
    let f = narrow(&["a/x", "a/y", "full/", "other/a.zip"]);
    let compress = Operation::Compress {
        items: vec![gf_contracts::ItemRef::Path { path: f.path("a") }],
        archive: f.path("full/a.zip"),
        level: gf_contracts::ops::CompressionLevel::Store,
        password: None,
    };
    let mut plan = f.plan(compress, Origin::User).unwrap();
    // The disk of the test cannot fill up while an archive is written.
    let path = f.path("full");
    plan.work = Box::new(Doing(move |tools: &Tools<'_>| {
        let (path, missing_bytes) = (path.clone(), 1.0);
        tools.control.halt(PauseReason::DiskFull {
            path,
            missing_bytes,
        })?;
        Ok(vec![])
    }));
    f.tasks.start(plan).unwrap();
    assert!(!f.until_full().has_changes);
    f.disk.has(None);
    f.to("other/a.zip").unwrap();
    let status = f.until(OperationState::Done);
    assert_eq!((status.open_conflicts, status.skipped_items), (0, 0));
    let before = std::fs::read_to_string(f.place.at("other/a.zip")).unwrap();
    assert_eq!(before, "contents of other/a.zip");
    assert!(f.place.at("other/a (2).zip").exists() && !f.place.at("full/a.zip").exists());
}

#[test]
fn another_target_makes_every_decision_void() {
    for in_advance in [None, Some(Resolution::Replace)] {
        let f = narrow(&[
            "a/x", "a/y", "a/z", "full/x", "full/y", "other/x", "other/y",
        ]);
        let task = f.copy(&["a/x", "a/y", "a/z"], "full", in_advance);
        let mut last = 0;
        if in_advance.is_none() {
            let status = f.until(OperationState::NeedsDecision);
            let ids: Vec<u32> = status.conflicts.iter().map(|c| c.id).collect();
            last = ids[1];
            let skip = ConflictDecision {
                conflict: ids[0],
                resolution: Resolution::Skip,
            };
            let resolution = Resolution::Replace;
            let for_good = true;
            let rest = Some(Rest {
                resolution,
                for_good,
            });
            f.tasks.resolve(task, &[skip], rest).unwrap();
        }
        assert!(!f.until_full().has_changes);
        f.to("other").unwrap();
        // The names there are looked at from the beginning, and nothing was decided about them.
        let status = f.until(OperationState::NeedsDecision);
        assert_eq!((status.open_conflicts, status.skipped_items), (2, 0));
        assert_eq!((status.done_items, status.total_items), (0, 3));
        let ids: Vec<u32> = status.conflicts.iter().map(|c| c.id).collect();
        assert!(ids.iter().all(|id| *id > last), "{ids:?} after {last}");
        let paths = status.conflicts.iter().map(|c| c.existing.path.clone());
        let expected = ["other/x", "other/y"].map(|path| f.path(path));
        assert_eq!(paths.collect::<Vec<_>>(), expected);
        // Decisions that were on their way find nothing.
        let late = (1..=last).map(|conflict| ConflictDecision {
            conflict,
            resolution: Resolution::Replace,
        });
        f.tasks
            .resolve(task, &late.collect::<Vec<_>>(), None)
            .unwrap();
        assert_eq!(f.status().open_conflicts, 2);
        let both = Some(Resolution::KeepBoth.into());
        f.tasks.resolve(task, &[], both).unwrap();
        // And so is the space.
        f.until_full();
        f.disk.has(None);
        f.tasks.resume(task).unwrap();
        f.until(OperationState::Done);
        let tree = f.place.tree();
        assert_eq!(tree["other/x"], "contents of other/x");
        assert_eq!(tree["other/x (2)"], "contents of a/x");
        assert!(tree["full/x"] == "contents of full/x" && !tree.contains_key("full/z"));
    }
}

#[test]
fn an_operation_that_has_written_something_keeps_its_target() {
    // Nothing but a new folder is there, or nothing but a file that is not complete.
    for item in ["a", "a/x"] {
        let f = narrow(&["a/x", "a/y", "full/", "other/"]);
        f.disk.claims_at_first(1 << 30);
        f.copy(&[item], "full", None);
        assert!(f.until_full().has_changes, "{item}");
        let error = f.to("other").unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(matches!(
            f.status().paused,
            Some(PauseReason::DiskFull { .. })
        ));
        f.disk.has(None);
        f.tasks.resume(TaskId(1)).unwrap();
        f.until(OperationState::Done);
        assert!(
            !f.place
                .tree()
                .keys()
                .any(|path| path.starts_with("other/a"))
        );
    }
}

#[test]
fn only_operations_with_a_target_get_another_one() {
    let path = |path: &str| gf_contracts::ItemRef::Path { path: path.into() };
    let refused = [
        Operation::Recycle {
            items: vec![path("a")],
        },
        Operation::EmptyRecycleBin {
            scope: gf_contracts::ops::RecycleScope::All {},
        },
    ];
    for operation in refused {
        assert!(crate::commands::with_target(operation, "c".into()).is_err());
    }
}

#[test]
fn what_was_replaced_without_a_recycle_bin_does_not_come_back() {
    for bin in [true, false] {
        let place = Place::new();
        place.put(&["a/x", "b/x"]);
        let kept = bin.then(|| place.beside("bin"));
        let disk = Faulty::new(place.real(), 0, Fault::Call).with_bin(kept);
        let f = Asked::new(place, Arc::new(disk));
        f.copy(&["a/x"], "b", None);
        let status = f.until(OperationState::NeedsDecision);
        let replace = ConflictDecision {
            conflict: status.conflicts[0].id,
            resolution: Resolution::Replace,
        };
        f.tasks.resolve(TaskId(1), &[replace], None).unwrap();
        let status = f.until(OperationState::Done);
        assert_eq!((status.can_undo, status.has_changes), (bin, true));
        assert!(status.entry.is_some(), "it is in the list all the same");
        assert_eq!(f.place.tree()["b/x"], "contents of a/x");
    }
}

#[test]
fn an_operation_goes_on_only_with_the_drive_that_was_removed() {
    let place = Place::new();
    place.put(&["there/"]);
    let disk = place.frail();
    let journal = place.journal(disk.clone());
    let tasks = Tasks::new(disk.clone(), journal, Arc::default(), |_| {});
    let there = place.at("there");
    let drive = trouble::root(&there).unwrap_or(there);
    let work = move |tools: &Tools<'_>| {
        trouble::know(tools.disk, tools.control, &drive);
        let path = crate::paths::shown(&drive);
        tools.control.halt(PauseReason::DriveRemoved { path })?;
        Ok(vec![])
    };
    let task = tasks.start(Fixture::plan_of(true, Doing(work))).unwrap();
    let state = || tasks.list().remove(0);
    let until = |state_wanted: OperationState| {
        let start = Instant::now();
        while state().state != state_wanted {
            assert!(start.elapsed() < Duration::from_secs(20), "{:?}", state());
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    until(OperationState::Paused);
    disk.swap(true);
    tasks.resume(task).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let status = state();
    assert_eq!(status.state, OperationState::Paused);
    assert!(matches!(
        status.paused,
        Some(PauseReason::DriveRemoved { .. })
    ));
    disk.swap(false);
    tasks.resume(task).unwrap();
    until(OperationState::Done);
}

#[test]
fn changes_that_follow_from_each_other_are_told_one_after_another() {
    let f = Fixture::new();
    let work = |tools: &Tools<'_>| {
        let path = |name: &str| PathBuf::from(format!("/{name}"));
        tools.watch.moved(&path("a"), &path("b"));
        tools.watch.moved(&path("x"), &path("y"));
        tools.watch.moved(&path("b").join("in"), &path("c"));
        for number in 0..12_000 {
            tools.watch.created(&path(&format!("n{number}")));
        }
        tools.watch.replaced(&path("z"));
        tools.watch.created(&path("z"));
        Ok(vec![])
    };
    let task = f.start_work(false, Doing(work));
    f.wait(task, OperationState::Done);
    assert!(f.status(task).has_changes);
    let groups: Vec<ItemsChanged> = f
        .out
        .try_iter()
        .filter_map(|out| match out {
            Out::Items(items) => Some(items),
            _ => None,
        })
        .collect();
    let size = |g: &ItemsChanged| g.created.len() + g.moved.len() + g.removed.len();
    assert_eq!(groups[0].moved.len(), 2);
    assert_eq!(size(&groups[0]), 2);
    assert_eq!(groups[1].moved.len(), 1);
    assert!(
        groups
            .iter()
            .all(|group| size(group) <= 200 && !group.continues)
    );
    assert_eq!(groups.iter().map(size).sum::<usize>(), 12_005);
    assert_eq!(groups.last().unwrap().removed.len(), 1);
}

#[test]
fn groups_of_changes_keep_a_distance() {
    let f = Fixture::new();
    let work = |tools: &Tools<'_>| {
        for number in 0..150 {
            tools.watch.created(&PathBuf::from(format!("/n{number}")));
            std::thread::sleep(Duration::from_millis(3));
        }
        Ok(vec![])
    };
    let start = Instant::now();
    let task = f.start_work(false, Doing(work));
    f.wait(task, OperationState::Done);
    let groups = f.out.try_iter().filter(|out| matches!(out, Out::Items(_)));
    let most = start.elapsed().as_millis() / 100 + 1;
    assert!(groups.count() as u128 <= most);
}

/// Cancelling does not bring back what is deleted for good, of which there is no record.
#[test]
fn deleting_for_good_counts_as_a_change_from_its_beginning() {
    let f = Fixture::new();
    let work = |tools: &Tools<'_>| {
        tools.recorder.erasing();
        loop {
            tools.control.check()?;
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let task = f.start_work(false, Doing(work));
    let start = Instant::now();
    while !f.status(task).has_changes {
        assert!(start.elapsed() < Duration::from_secs(20));
    }
    f.tasks.cancel(task).unwrap();
    f.wait(task, OperationState::Cancelled);
    assert!(f.status(task).has_changes, "a part of it is gone");
}

/// Tasks that ended stay in the list, and there can be a hundred of them.
#[test]
fn a_task_that_ended_keeps_only_what_another_attempt_needs() {
    struct Copies(PathBuf, PathBuf);
    impl Work for Copies {
        fn run(&mut self, tools: &Tools<'_>) -> Result<Vec<ErrorInfo>> {
            let entry = |name: &str| Entry {
                source: self.0.join(name),
                target: self.1.join(name),
                decision: None,
            };
            let entries = ["x", "y"].map(entry).into();
            let outcome = Transfer::new(tools, Mode::Copy).run(entries, vec![]);
            Ok(outcome.failures.into_iter().map(|f| f.error).collect())
        }
    }
    for (missing, state, count) in [
        (false, OperationState::Done, 0),
        (true, OperationState::Partial, 1),
    ] {
        let f = Fixture::new();
        f.place.put(&["a/x", "a/y", "b/"]);
        let work = Copies(f.place.at("a"), f.place.at("b"));
        if missing {
            std::fs::remove_file(f.place.at("a/y")).unwrap();
        }
        let id = f.start_work(true, work);
        f.wait(id, state);
        // The state is shown a moment before.
        let start = Instant::now();
        loop {
            let task = f.tasks.get(id).unwrap();
            let left = task.lock().attempt.conflicts.remembers();
            if left == count {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "{left}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
