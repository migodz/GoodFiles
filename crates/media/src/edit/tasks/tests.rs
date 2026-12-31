use super::*;
use crate::edit::isolated::{Looked, Made, Wanted};
use crate::edit::originals::Originals;
use gf_contracts::media::{EditChange, ImageEdit, ImageFormat, SaveMode};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

const PATIENCE: Duration = Duration::from_secs(60);
/// Longer than the time between two reports.
const NOTHING_FOLLOWS: Duration = Duration::from_millis(300);

/// Pretends that every file is a picture, and adds the edit to its contents.
#[derive(Default)]
struct Pretend {
    takes: Duration,
    at_once: AtomicUsize,
    most_at_once: AtomicUsize,
}

impl Painter for Pretend {
    fn look(&self, file: &Path, _: &CancelToken) -> Result<Looked, ErrorInfo> {
        let contents = std::fs::read(file).map_err(|error| ErrorInfo::from_io(&error))?;
        match contents.first() {
            Some(0xFF) => Ok(Looked {
                width: 40,
                height: 30,
                format: Some(ImageFormat::Jpeg),
                replaceable: true,
            }),
            _ => Err(ErrorCode::Corrupt.into()),
        }
    }

    fn make(&self, wanted: &Wanted, cancel: &CancelToken) -> Result<(Made, Vec<u8>), ErrorInfo> {
        let now = self.at_once.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_at_once.fetch_max(now, Ordering::SeqCst);
        let end = Instant::now() + self.takes;
        let mut waited = Ok(());
        while waited.is_ok() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
            waited = cancel.check();
        }
        self.at_once.fetch_sub(1, Ordering::SeqCst);
        waited?;
        let mut contents = std::fs::read(&wanted.file.0).unwrap();
        contents.extend(serde_json::to_vec(&wanted.edit).unwrap());
        let made = Made {
            width: 40,
            height: 30,
        };
        Ok((made, contents))
    }
}

struct Scratch {
    folder: PathBuf,
    tasks: Arc<Tasks<Pretend>>,
}

impl Scratch {
    fn new(name: &str, takes: Duration) -> Self {
        let name = format!("gf-tasks-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("photos")).unwrap();
        let originals = Arc::new(Originals::new(folder.join("originals")));
        let painter = Pretend {
            takes,
            ..Pretend::default()
        };
        let tasks = Arc::new(Tasks::new(Saver::new(originals, painter)));
        Self { folder, tasks }
    }

    /// Files whose contents are their numbers.
    fn files(&self, count: usize) -> Vec<PathBuf> {
        let file = |number| {
            let path = self.folder.join("photos").join(format!("{number}.jpg"));
            std::fs::write(&path, contents(number)).unwrap();
            path
        };
        (0..count).map(file).collect()
    }

    fn begin(&self, paths: &[PathBuf], work: &Work) -> (TaskId, Receiver<EditProgress>) {
        let (report, news) = reporter();
        let item = |path: &PathBuf| Item {
            path: path.clone(),
            todo: Todo::Work(work.clone()),
        };
        let request = Request {
            items: paths.iter().map(item).collect(),
            can_be_undone: true,
            report,
        };
        (self.tasks.start(request).unwrap(), news)
    }

    fn undo(&self, task: TaskId) -> TaskId {
        let (report, news) = reporter();
        let task = self.tasks.undo(task, report).unwrap();
        finished(&news);
        task
    }

    fn results(&self, task: TaskId, failed: bool, offset: u32) -> EditResults {
        let query = EditResultsQuery {
            task,
            failed,
            offset,
        };
        self.tasks.results(query).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        self.tasks.stop(PATIENCE);
        self.tasks.saver.originals.close();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn contents(number: usize) -> Vec<u8> {
    format!("..\u{0}{number:05}")
        .bytes()
        .enumerate()
        .map(|(place, byte)| *[0xFF, 0xD8, 0xFF].get(place).unwrap_or(&byte))
        .collect()
}

fn reporter() -> (Report, Receiver<EditProgress>) {
    let (send, news) = channel();
    let report = move |progress| {
        let _ = send.send(progress);
    };
    let report = Report {
        send: Box::new(report),
        answered: Box::new(|| true),
    };
    (report, news)
}

/// Everything that was told until the task was finished.
fn finished(news: &Receiver<EditProgress>) -> Vec<EditProgress> {
    let mut all = vec![];
    loop {
        let progress = news.recv_timeout(PATIENCE).unwrap();
        let ended = progress.finished;
        all.push(progress);
        if ended {
            // Nothing follows.
            assert!(news.recv_timeout(NOTHING_FOLLOWS).is_err());
            return all;
        }
    }
}

fn turn(quarter_turns: u8) -> Work {
    Work::Apply {
        change: EditChange::Turn {
            quarter_turns,
            flip_horizontal: false,
            flip_vertical: false,
        },
        mode: SaveMode::Replace,
        version: None,
    }
}

fn turns_in(path: &Path) -> u8 {
    let contents = std::fs::read(path).unwrap();
    if contents.len() == 8 {
        return 0;
    }
    let edit: ImageEdit = serde_json::from_slice(&contents[8..]).unwrap();
    edit.quarter_turns
}

#[test]
fn many_files_are_cancelled_in_the_middle_and_undone() {
    let scratch = Scratch::new("many", Duration::from_millis(10));
    let mut paths = scratch.files(200);
    std::fs::write(&paths[3], "damaged").unwrap();
    let missing = scratch.folder.join("photos").join("missing.jpg");
    paths.insert(5, missing);
    paths.insert(6, PathBuf::new());
    let (task, news) = scratch.begin(&paths, &turn(1));
    let begun = Instant::now();
    let first = news.recv_timeout(PATIENCE).unwrap();
    assert!(!first.finished && first.total == 202);
    while news.recv_timeout(PATIENCE).unwrap().done < 40 {}
    scratch.tasks.cancel(task);
    let cancelled = Instant::now();
    let rest = finished(&news);
    // The time in which nothing follows is not part of it.
    assert!(cancelled.elapsed() < NOTHING_FOLLOWS + Duration::from_millis(200));
    // A few times a second, and at the end.
    assert!(rest.len() <= 3 + begun.elapsed().as_millis() as usize / 250);
    let last = rest.last().unwrap();
    assert_eq!((last.done, last.total), (202, 202));
    let saved = last.total - last.failed;
    assert!((37..198).contains(&saved), "{saved}");

    // In pages, and in the order of the request.
    let all = scratch.results(task, false, 0);
    assert_eq!((all.items.len(), all.total), (200, 202));
    assert!(all.items.iter().map(|one| one.item).eq(0..200));
    assert_eq!(scratch.results(task, false, 200).items.len(), 2);
    let failed = scratch.results(task, true, 0);
    assert_eq!(failed.total, last.failed);
    let code = |item: u32| {
        let mut all = failed.items.iter();
        let one = all.find(|one| one.item == item).unwrap();
        one.error.as_ref().unwrap().code
    };
    assert_eq!(code(3), ErrorCode::Corrupt);
    assert_eq!(code(5), ErrorCode::NotFound);
    assert_eq!(code(6), ErrorCode::NotFound);
    assert_eq!(code(199), ErrorCode::Cancelled);
    let files = scratch.files(0).len() + paths.len() - 2;
    let entries = std::fs::read_dir(scratch.folder.join("photos")).unwrap();
    assert_eq!(entries.count(), files);
    let count = |turns: u8| {
        let whole = paths.iter().filter(|path| path.is_file());
        let photos = whole.filter(|path| std::fs::read(path).unwrap() != b"damaged");
        photos.filter(|path| turns_in(path) == turns).count()
    };
    assert_eq!(count(1), saved as usize);

    let undone = scratch.undo(task);
    assert_eq!((count(0), count(1)), (199, 0));
    assert_eq!(scratch.results(undone, true, 0).total, 0);
    let redone = scratch.undo(undone);
    assert_eq!(count(1), saved as usize);
    scratch.undo(redone);
    assert_eq!(count(0), 199);
    // Undoing the same twice finds other contents than it had left.
    let again = scratch.undo(task);
    assert_eq!(scratch.results(again, true, 0).total, saved);
    assert_eq!(count(0), 199);
}

#[test]
fn tasks_for_one_file_run_in_order_and_others_do_not_wait() {
    let scratch = Scratch::new("order", Duration::from_millis(20));
    let paths = scratch.files(60);
    let (long, long_news) = scratch.begin(&paths, &turn(1));
    // Twice in one request, too.
    let twice = [paths[59].clone(), paths[59].clone()];
    let (second, _) = scratch.begin(&twice, &turn(1));
    let set = Work::Apply {
        change: EditChange::Replace {
            edit: ImageEdit {
                quarter_turns: 2,
                ..ImageEdit::default()
            },
        },
        mode: SaveMode::Replace,
        version: None,
    };
    let (_, last_news) = scratch.begin(&paths[59..], &set);
    let other = scratch.folder.join("photos").join("other.jpg");
    std::fs::write(&other, contents(99_999)).unwrap();
    let (_, other_news) = scratch.begin(std::slice::from_ref(&other), &turn(3));
    // Not `finished`, which waits.
    while !other_news.recv_timeout(PATIENCE).unwrap().finished {}
    assert_eq!(turns_in(&other), 3);
    assert!(scratch.results(long, false, 0).total < 60);
    finished(&last_news);
    finished(&long_news);
    assert_eq!(turns_in(&paths[59]), 2);
    let most = &scratch.tasks.saver.painter.most_at_once;
    assert!((2..=AT_ONCE).contains(&most.load(Ordering::SeqCst)));
    // The later one has changed it since.
    let undone = scratch.undo(second);
    assert_eq!(scratch.results(undone, true, 0).total, 2);
    assert_eq!(turns_in(&paths[59]), 2);
    let twice = [paths[0].clone(), paths[0].clone()];
    let (task, news) = scratch.begin(&twice, &turn(1));
    finished(&news);
    assert_eq!(turns_in(&paths[0]), 3);
    let undone = scratch.undo(task);
    assert_eq!(turns_in(&paths[0]), 1);
    scratch.undo(undone);
    assert_eq!(turns_in(&paths[0]), 3);
}

#[test]
fn the_latest_tasks_are_remembered_with_what_they_replaced() {
    let scratch = Scratch::new("latest", Duration::ZERO);
    let paths = scratch.files(1);
    let copies = || {
        let folder = scratch.folder.join("originals").join("undo");
        std::fs::read_dir(folder).unwrap().count()
    };
    let run = |work: &Work| {
        let (task, news) = scratch.begin(&paths, work);
        finished(&news);
        task
    };
    let first = run(&turn(1));
    let second = run(&turn(1));
    let mut last = second;
    for _ in 0..REMEMBERED - 1 {
        last = run(&turn(1));
    }
    let missing = |task| {
        let query = EditResultsQuery {
            task,
            failed: false,
            offset: 0,
        };
        let undone = scratch.tasks.undo(task, reporter().0);
        let codes = (
            scratch.tasks.results(query).err().map(|error| error.code),
            undone.err().map(|error| error.code),
        );
        codes == (Some(ErrorCode::NotFound), Some(ErrorCode::NotFound))
    };
    assert!(missing(first));
    assert!(copies() <= REMEMBERED);
    // Undoing and repeating makes no chain that holds everything.
    for _ in 0..REMEMBERED + 5 {
        last = scratch.undo(last);
    }
    assert!(missing(second));
    assert!(copies() <= REMEMBERED, "{}", copies());
    // An empty request is finished at once.
    let (empty, news) = scratch.begin(&[], &turn(1));
    let told = finished(&news);
    assert_eq!((told.len(), told[0].total), (1, 0));
    assert_eq!(scratch.results(empty, false, 0).total, 0);
}

#[test]
fn every_task_is_told_to_be_finished_however_many_begin() {
    let scratch = Scratch::new("quick", Duration::ZERO);
    // The interface takes its time with the first one.
    let (go_on, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let report = move |_| {
        let _ = wait.lock().unwrap().recv_timeout(PATIENCE);
    };
    let request = Request {
        items: vec![],
        can_be_undone: false,
        report: Report {
            send: Box::new(report),
            answered: Box::new(|| true),
        },
    };
    scratch.tasks.start(request).unwrap();
    let begin = |_| scratch.begin(&[], &turn(1)).1;
    let all: Vec<_> = (0..REMEMBERED * 2).map(begin).collect();
    drop(go_on);
    for news in all {
        assert!(news.recv_timeout(Duration::from_secs(5)).unwrap().finished);
    }
    begin(0).recv_timeout(PATIENCE).unwrap();
    begin(0);
    assert!(scratch.tasks.lock().tasks.len() <= REMEMBERED + 2);
}

#[test]
fn nothing_is_told_before_the_number_of_the_task_is_known() {
    let scratch = Scratch::new("answered", Duration::ZERO);
    let begin = |answered: Arc<AtomicBool>| {
        let (mut report, news) = reporter();
        report.answered = Box::new(move || answered.load(Ordering::SeqCst));
        let request = Request {
            items: vec![],
            can_be_undone: false,
            report,
        };
        (Instant::now(), scratch.tasks.start(request).unwrap(), news)
    };
    let answered = Arc::new(AtomicBool::new(false));
    let (_, _, news) = begin(answered.clone());
    let early = news.recv_timeout(Duration::from_millis(50));
    assert!(early.is_err());
    answered.store(true, Ordering::SeqCst);
    assert!(news.recv_timeout(PATIENCE).unwrap().finished);
    // When that cannot be found out, it is told all the same.
    let (begun, _, news) = begin(Arc::default());
    assert!(news.recv_timeout(PATIENCE).unwrap().finished);
    assert!(begun.elapsed() >= ANSWERED);
}

#[test]
fn stopping_ends_everything_soon() {
    let scratch = Scratch::new("stopped", Duration::from_secs(30));
    let paths = scratch.files(20);
    let (_, news) = scratch.begin(&paths, &turn(1));
    std::thread::sleep(Duration::from_millis(50));
    let begun = Instant::now();
    scratch.tasks.stop(Duration::from_millis(800));
    assert!(begun.elapsed() < Duration::from_millis(400));
    assert!(finished(&news).last().unwrap().failed == 20);
    assert!(paths.iter().all(|path| turns_in(path) == 0));
    let request = Request {
        items: vec![],
        can_be_undone: true,
        report: reporter().0,
    };
    let refused = scratch.tasks.start(request);
    assert_eq!(refused.unwrap_err().code, ErrorCode::Unavailable);
}

#[test]
fn clearing_lets_what_has_begun_finish_and_forgets_how_to_undo_it() {
    let scratch = Scratch::new("cleared", Duration::from_millis(20));
    let paths = scratch.files(12);
    let (first, news) = scratch.begin(&paths, &turn(1));
    finished(&news);
    // Every file starts from its original, also those whose turn comes after the request to
    // clear.
    let (second, news) = scratch.begin(&paths, &turn(1));
    let tasks = scratch.tasks.clone();
    let clearing = std::thread::spawn(move || tasks.clear());
    while scratch.tasks.lock().last_before_clearing.is_none() && !clearing.is_finished() {
        std::thread::sleep(Duration::from_millis(1));
    }
    let (third, later) = scratch.begin(&paths[..1], &turn(1));
    let (report, undone) = reporter();
    let undoing = scratch.tasks.undo(first, report).unwrap();
    assert_eq!(finished(&news).last().unwrap().failed, 0);
    let cleared = clearing.join().unwrap().unwrap();
    assert_eq!(cleared.count, 12);
    assert_eq!(finished(&undone).last().unwrap().failed, 12);
    let results = scratch.results(undoing, true, 0).items;
    let code = |one: &EditResult| one.error.as_ref().unwrap().code;
    assert!(results.iter().all(|one| code(one) == ErrorCode::NotFound));
    for path in &paths[1..] {
        assert_eq!(turns_in(path), 2);
    }
    for task in [first, second] {
        let error = scratch.tasks.undo(task, reporter().0).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
    }

    // The later one starts from the picture that the others have made.
    assert_eq!(finished(&later).last().unwrap().failed, 0);
    let made = std::fs::read(&paths[0]).unwrap();
    let edits = serde_json::Deserializer::from_slice(&made[8..]).into_iter::<ImageEdit>();
    let turns: Vec<_> = edits.map(|edit| edit.unwrap().quarter_turns).collect();
    assert_eq!(turns, [2, 1]);
    scratch.undo(third);
    assert_eq!(turns_in(&paths[0]), 2);
}

#[test]
fn stopping_ends_the_wait_for_clearing() {
    let scratch = Scratch::new("cleared-stopped", Duration::from_secs(20));
    let paths = scratch.files(1);
    let (_, news) = scratch.begin(&paths, &turn(1));
    let tasks = scratch.tasks.clone();
    let clearing = std::thread::spawn(move || tasks.clear());
    std::thread::sleep(Duration::from_millis(50));
    scratch.tasks.stop(PATIENCE);
    finished(&news);
    let error = clearing.join().unwrap().unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
}
