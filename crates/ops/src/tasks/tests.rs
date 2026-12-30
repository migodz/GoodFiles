use super::*;
use crate::testing::Place;
use gf_contracts::ops::{OperationKind, Origin};
use std::sync::mpsc;
use std::time::Instant;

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
    _place: Place,
}

impl Fixture {
    fn new() -> Self {
        let place = Place::new();
        let disk = crate::disk::system();
        let journal = place.journal(disk.clone());
        let (send, out) = mpsc::channel();
        let send = Mutex::new(send);
        let tasks = Tasks::new(disk, journal, Arc::default(), move |out| {
            let _ = send.lock().unwrap().send(out);
        });
        let (begin, begun) = mpsc::channel();
        Self {
            tasks,
            out,
            begun,
            begin,
            go: Arc::default(),
            _place: place,
        }
    }

    fn start(&self, name: &'static str, heavy: bool, failures: Vec<ErrorInfo>) -> TaskId {
        let plan = Plan {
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
            work: Box::new(Steps {
                begun: self.begin.clone(),
                name,
                go: self.go.clone(),
                failures,
            }),
            heavy,
            recorded: true,
            rest: None,
            passes: false,
        };
        self.tasks.start(plan).unwrap()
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

    fn state(&self, task: TaskId) -> OperationState {
        let list = self.tasks.list();
        list.iter().find(|s| s.task == task).unwrap().state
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
    f.tasks.retry(task, None).unwrap();
    f.wait(task, OperationState::Done);
    assert!(f.tasks.retry(task, None).is_err(), "nothing is left");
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
        summary,
        step: Step::Do,
        work: Box::new(Broken),
        heavy: true,
        recorded: true,
        rest: None,
        passes: false,
    });
    f.wait(broken.unwrap(), OperationState::Failed);
    f.open();
    f.wait(task, OperationState::Done);
}
