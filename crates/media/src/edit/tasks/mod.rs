//! Tasks that save many pictures: who is next, how far they are, and what became of each file.

use super::originals::{Usage, place_of};
use super::save::{Painter, Replaced, Saved, Saver, Work};
use gf_contracts::media::{EditProgress, EditResult, EditResults, EditResultsQuery};
use gf_contracts::{ErrorCode, ErrorInfo, TaskId, path_text};
use gf_runtime::CancelToken;
use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Files that are worked on at the same time. More of them only wait for the same disk and
/// the same processors.
const AT_ONCE: usize = 4;
/// Tasks whose results are remembered, and the same number that can be undone.
const REMEMBERED: usize = 20;
/// Results in one answer.
const PAGE: usize = 200;
/// Between two reports about a task.
const REPORT: Duration = Duration::from_millis(250);
/// After this time, the request that started a task has certainly been answered: sending the
/// number of the task is all that is left to do.
const ANSWERED: Duration = Duration::from_millis(200);
/// Between two looks at whether it has been answered.
const LOOK: Duration = Duration::from_millis(5);
/// Files at the head of a task that may wait for others before the next task gets its turn.
const LOOK_AHEAD: usize = 64;

/// One file of a task.
pub struct Item {
    /// Empty when the interface named something that is gone.
    pub path: PathBuf,
    pub todo: Todo,
}

pub enum Todo {
    Work(Work),
    /// Whatever the other task has done to it, which is known when its turn has come.
    Undo,
}

/// Tells the interface about a task.
pub struct Report {
    pub send: Box<dyn Fn(EditProgress) + Send + Sync>,
    /// Whether the interface certainly knows the number of the task. Until then nothing is
    /// sent, but not for ever, because this may also be impossible to tell.
    pub answered: Box<dyn Fn() -> bool + Send + Sync>,
}

pub struct Task {
    id: TaskId,
    items: Vec<Item>,
    can_be_undone: bool,
    /// Undoes another task. A file that is in the request twice needs the opposite order.
    backwards: bool,
    /// The other one, until this is finished.
    undoes: Mutex<Option<Arc<Task>>>,
    cancel: CancelToken,
    begun: Instant,
    report: Report,
    results: Mutex<Results>,
}

struct Results {
    all: Vec<Option<Saved>>,
    done: u32,
    failed: u32,
    /// When progress was told last, and how many were done.
    told: Option<(Instant, u32)>,
    closed: bool,
    /// What it takes to undo it is gone.
    cleared: bool,
}

/// What a new task does.
pub struct Request {
    pub items: Vec<Item>,
    pub can_be_undone: bool,
    pub report: Report,
}

impl Task {
    fn lock(&self) -> MutexGuard<'_, Results> {
        self.results.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn finish(&self, item: usize, saved: Saved) {
        let mut results = self.lock();
        results.done += 1;
        results.failed += u32::from(saved.error.is_some());
        results.all[item] = Some(saved);
        if results.done as usize == self.items.len() {
            // Its copies are no longer needed when it is forgotten.
            *self.undoes.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    /// The change that this item is to undo. `None` when it had failed or changed nothing.
    fn to_undo(&self, item: usize) -> Result<Option<Replaced>, ErrorInfo> {
        let task = self.undoes.lock().unwrap_or_else(|e| e.into_inner());
        let task = task.clone().ok_or(ErrorCode::NotFound)?;
        // Not in the condition, where the lock would be held until the end.
        let cleared = task.lock().cleared;
        match cleared {
            true => Err(ErrorCode::NotFound.into()),
            false => Ok(task.replaced(item)),
        }
    }

    /// In the order in which they are worked on.
    fn places(&self) -> Vec<usize> {
        let all = 0..self.items.len();
        match self.backwards {
            true => all.rev().collect(),
            false => all.collect(),
        }
    }

    fn is_finished(&self) -> bool {
        self.lock().done as usize == self.items.len()
    }

    /// It cannot be undone any more.
    fn clear(&self) {
        let mut results = self.lock();
        results.cleared = true;
        for saved in results.all.iter_mut().flatten() {
            saved.replaced = None;
        }
    }

    /// It is finished, and that was told.
    fn is_closed(&self) -> bool {
        self.lock().closed
    }

    fn replaced(&self, item: usize) -> Option<Replaced> {
        match self.lock().all.get(item) {
            Some(Some(saved)) => saved.replaced.clone(),
            _ => None,
        }
    }
}

/// Runs tasks until [`Tasks::stop`].
pub struct Tasks<P> {
    saver: Saver<P>,
    queue: Mutex<Queue>,
    changed: Condvar,
}

#[derive(Default)]
struct Queue {
    last: u32,
    /// Running and remembered ones, the oldest first.
    tasks: VecDeque<Arc<Task>>,
    /// Files that wait, by task. The front task has its turn.
    waiting: VecDeque<(Arc<Task>, VecDeque<usize>)>,
    /// Who waits for the same file, in the order of arrival.
    places: HashMap<String, VecDeque<(u32, usize)>>,
    busy: HashSet<String>,
    threads: usize,
    reports: bool,
    stopped: bool,
    /// Later tasks wait until the originals are cleared.
    last_before_clearing: Option<TaskId>,
}

struct Job {
    task: Arc<Task>,
    item: usize,
    place: String,
}

impl Queue {
    /// The next file that nobody works on and for which nobody else waits longer. Tasks take
    /// turns, so that a single picture does not wait for a thousand others.
    fn next(&mut self) -> Option<Job> {
        for _ in 0..self.waiting.len() {
            let (task, mut items) = self.waiting.pop_front()?;
            if self
                .last_before_clearing
                .is_some_and(|last| task.id.0 > last.0)
            {
                self.waiting.push_back((task, items));
                continue;
            }
            let ready = items.iter().take(LOOK_AHEAD).position(|&item| {
                let place = place_of(&task.items[item].path);
                let first = self.places.get(&place).and_then(|all| all.front());
                first == Some(&(task.id.0, item)) && !self.busy.contains(&place)
            });
            let item = ready.and_then(|at| items.remove(at));
            if !items.is_empty() {
                self.waiting.push_back((task.clone(), items));
            }
            if let Some(item) = item {
                let place = place_of(&task.items[item].path);
                self.leave(&place, (task.id.0, item));
                self.busy.insert(place.clone());
                return Some(Job { task, item, place });
            }
        }
        None
    }

    fn leave(&mut self, place: &str, who: (u32, usize)) {
        if let Some(all) = self.places.get_mut(place) {
            all.retain(|&one| one != who);
            if all.is_empty() {
                self.places.remove(place);
            }
        }
    }

    /// Everything of a task that has not begun.
    fn drop_waiting(&mut self, task: &Task) {
        let Some(at) = self.waiting.iter().position(|(one, _)| one.id == task.id) else {
            return;
        };
        for item in self.waiting.remove(at).into_iter().flat_map(|(_, all)| all) {
            self.leave(&place_of(&task.items[item].path), (task.id.0, item));
            task.finish(item, Saved::from(ErrorInfo::from(ErrorCode::Cancelled)));
        }
    }

    fn forget_old(&mut self) {
        let mut newer_undoable = 0;
        let mut kept: VecDeque<_> = VecDeque::with_capacity(self.tasks.len());
        for (newer, task) in self.tasks.drain(..).rev().enumerate() {
            let latest = newer < REMEMBERED || task.can_be_undone && newer_undoable < REMEMBERED;
            newer_undoable += usize::from(task.can_be_undone);
            if latest || !task.is_closed() {
                kept.push_front(task);
            }
        }
        self.tasks = kept;
    }
}

impl<P: Painter> Tasks<P> {
    pub fn new(saver: Saver<P>) -> Self {
        Self {
            saver,
            queue: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn start(self: &Arc<Self>, request: Request) -> Result<TaskId, ErrorInfo> {
        self.start_with(request, None)
    }

    fn start_with(
        self: &Arc<Self>,
        request: Request,
        undoes: Option<Arc<Task>>,
    ) -> Result<TaskId, ErrorInfo> {
        let mut queue = self.lock();
        if queue.stopped {
            return Err(ErrorCode::Unavailable.into());
        }
        queue.last += 1;
        let results = Results {
            all: request.items.iter().map(|_| None).collect(),
            done: 0,
            failed: 0,
            told: None,
            closed: false,
            cleared: false,
        };
        let task = Arc::new(Task {
            id: TaskId(queue.last),
            items: request.items,
            can_be_undone: request.can_be_undone,
            backwards: undoes.as_ref().is_some_and(|other| !other.backwards),
            undoes: Mutex::new(undoes),
            cancel: CancelToken::new(),
            begun: Instant::now(),
            report: request.report,
            results: Mutex::new(results),
        });
        let items = task.places();
        for &item in &items {
            let place = place_of(&task.items[item].path);
            let place = queue.places.entry(place).or_default();
            place.push_back((task.id.0, item));
        }
        if !items.is_empty() {
            queue.waiting.push_back((task.clone(), items.into()));
        }
        queue.tasks.push_back(task.clone());
        queue.forget_old();
        while queue.threads < AT_ONCE.min(queue.busy.len() + task.items.len()) {
            let this = self.clone();
            let thread = std::thread::Builder::new().name("save pictures".into());
            if thread.spawn(move || this.work()).is_err() {
                break;
            }
            queue.threads += 1;
        }
        if !queue.reports {
            let this = self.clone();
            let thread = std::thread::Builder::new().name("report edits".into());
            queue.reports = thread.spawn(move || this.report()).is_ok();
        }
        if !task.items.is_empty() && queue.threads == 0 || !queue.reports {
            // Without a thread nobody would ever do it, or tell that it is done.
            task.cancel.cancel();
            queue.drop_waiting(&task);
            queue.tasks.retain(|one| one.id != task.id);
            return Err(ErrorCode::Unavailable.into());
        }
        self.changed.notify_all();
        Ok(task.id)
    }

    /// Undoes a task, or repeats what an undone one had changed.
    pub fn undo(self: &Arc<Self>, task: TaskId, report: Report) -> Result<TaskId, ErrorInfo> {
        let task = self.find(task);
        let task = task.filter(|task| task.can_be_undone && !task.lock().cleared);
        let task = task.ok_or(ErrorCode::NotFound)?;
        let item = |item: &Item| Item {
            path: item.path.clone(),
            todo: Todo::Undo,
        };
        let request = Request {
            items: task.items.iter().map(item).collect(),
            can_be_undone: true,
            report,
        };
        self.start_with(request, Some(task))
    }

    fn find(&self, id: TaskId) -> Option<Arc<Task>> {
        self.lock().tasks.iter().find(|task| task.id == id).cloned()
    }

    /// What is finished stays. The others follow within moments.
    pub fn cancel(&self, id: TaskId) {
        let Some(task) = self.find(id) else { return };
        task.cancel.cancel();
        self.lock().drop_waiting(&task);
        self.changed.notify_all();
    }

    /// Removes all originals, and with them what it takes to undo the tasks so far. Those that
    /// have begun are finished first, so that every picture of them starts from what it was
    /// when the user asked for it. Later ones wait until this is done.
    pub fn clear(&self) -> Result<Usage, ErrorInfo> {
        let mut queue = self.lock();
        while queue.last_before_clearing.is_some() && !queue.stopped {
            queue = self.wait(queue);
        }
        let last = TaskId(queue.last);
        queue.last_before_clearing = Some(last);
        let begun = |task: &Arc<Task>| task.id.0 <= last.0 && !task.is_finished();
        while !queue.stopped && queue.tasks.iter().any(begun) {
            queue = self.wait(queue);
        }
        let result = if queue.stopped {
            Err(ErrorCode::Unavailable.into())
        } else {
            let tasks = queue.tasks.iter();
            let before: Vec<_> = tasks.filter(|task| task.id.0 <= last.0).cloned().collect();
            drop(queue);
            let result = self.saver.originals.clear();
            if result.is_ok() {
                before.iter().for_each(|task| task.clear());
            }
            queue = self.lock();
            result
        };
        queue.last_before_clearing = None;
        self.changed.notify_all();
        result
    }

    fn wait<'a>(&self, queue: MutexGuard<'a, Queue>) -> MutexGuard<'a, Queue> {
        self.changed.wait(queue).unwrap_or_else(|e| e.into_inner())
    }

    pub fn results(&self, query: EditResultsQuery) -> Result<EditResults, ErrorInfo> {
        let task = self.find(query.task).ok_or(ErrorCode::NotFound)?;
        let results = task.lock();
        let all = results.all.iter().enumerate();
        let known = all.filter_map(|(item, saved)| Some((item, saved.as_ref()?)));
        let wanted = known.filter(|(_, saved)| !query.failed || saved.error.is_some());
        let wanted: Vec<_> = wanted.collect();
        let page = wanted.iter().skip(query.offset as usize).take(PAGE);
        let items = page.map(|&(item, saved)| EditResult {
            item: item as u32,
            paths: saved.paths.iter().map(path_text).collect(),
            error: saved.error.clone(),
        });
        Ok(EditResults {
            items: items.collect(),
            total: wanted.len() as u32,
        })
    }

    /// Ends everything. A file that is being exchanged is finished first, if that does not
    /// take longer.
    pub fn stop(&self, limit: Duration) {
        let mut queue = self.lock();
        queue.stopped = true;
        for task in queue.tasks.clone() {
            task.cancel.cancel();
            queue.drop_waiting(&task);
        }
        self.changed.notify_all();
        let busy = |queue: &mut Queue| queue.threads > 0;
        drop(self.changed.wait_timeout_while(queue, limit, busy));
    }

    fn work(&self) {
        let mut queue = self.lock();
        loop {
            if let Some(job) = queue.next() {
                drop(queue);
                // A mistake in here must not leave the others waiting.
                let run = || self.run(&job);
                let result = catch_unwind(AssertUnwindSafe(run));
                let result = result.unwrap_or(Err(ErrorCode::Internal.into()));
                let mut saved = result.unwrap_or_else(Saved::from);
                if let Some(error) = &mut saved.error {
                    let path = || path_text(&job.task.items[job.item].path);
                    error.path.get_or_insert_with(path);
                }
                queue = self.lock();
                queue.busy.remove(&job.place);
                job.task.finish(job.item, saved);
                self.changed.notify_all();
            } else if queue.waiting.is_empty() {
                break;
            } else {
                queue = self.wait(queue);
            }
        }
        queue.threads -= 1;
        let last = queue.threads == 0;
        self.changed.notify_all();
        drop(queue);
        if last {
            self.saver.originals.back_up();
        }
    }

    fn run(&self, job: &Job) -> Result<Saved, ErrorInfo> {
        let item = &job.task.items[job.item];
        let cancel = &job.task.cancel;
        match &item.todo {
            Todo::Work(_) if item.path.as_os_str().is_empty() => Err(ErrorCode::NotFound.into()),
            Todo::Work(work) => self.saver.save(&item.path, work, cancel),
            Todo::Undo => match job.task.to_undo(job.item)? {
                Some(replaced) => self.saver.save(&item.path, &Work::Undo(replaced), cancel),
                None => Ok(Saved::default()),
            },
        }
    }

    /// Tells how far the tasks are, a few times a second, and once that they are finished.
    fn report(&self) {
        let mut queue = self.lock();
        loop {
            let now = Instant::now();
            let mut news = vec![];
            let mut open = false;
            let mut early = false;
            for task in &queue.tasks {
                let mut results = task.lock();
                if results.closed {
                    continue;
                }
                let finished = results.done as usize == results.all.len();
                open |= !finished;
                let due = match results.told {
                    Some((at, done)) => done < results.done && now - at >= REPORT,
                    None => results.done > 0,
                };
                let known = results.told.is_some()
                    || now.saturating_duration_since(task.begun) >= ANSWERED
                    || (task.report.answered)();
                if (finished || due) && !known {
                    early = true;
                } else if finished || due {
                    results.told = Some((now, results.done));
                    results.closed = finished;
                    let progress = EditProgress {
                        task: task.id,
                        done: results.done,
                        total: results.all.len() as u32,
                        failed: results.failed,
                        finished,
                    };
                    news.push((task.clone(), progress));
                }
            }
            if !news.is_empty() {
                drop(queue);
                for (task, progress) in news {
                    (task.report.send)(progress);
                }
                queue = self.lock();
            } else if open || early {
                let pause = if early { LOOK } else { REPORT };
                let waited = self.changed.wait_timeout(queue, pause);
                (queue, _) = waited.unwrap_or_else(|e| e.into_inner());
            } else {
                queue.reports = false;
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
