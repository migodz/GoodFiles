//! Reads a folder outside the index while it is searched.

use crate::crawl::{Effort, Excluded, Job, Outcome, Progress, crawl, lock};
use crate::paths::is_same;
use crate::store::{ROOT, Reading, Store};
use gf_contracts::ErrorInfo;
use gf_runtime::CancelToken;
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

pub struct Live {
    pub path: String,
    pub store: Arc<RwLock<Store>>,
    /// As the user has set them when the reading began.
    excluded: Excluded,
    state: Mutex<State>,
    changed: Condvar,
    cancel: CancelToken,
}

#[derive(Clone, Default)]
pub struct State {
    pub progress: Progress,
    pub reading: bool,
    read_at: Option<Instant>,
    pub error: Option<ErrorInfo>,
}

impl Live {
    /// Later queries see what has changed since then.
    const FRESH: Duration = Duration::from_secs(10);

    pub fn new(path: &str, excluded: Excluded) -> Arc<Self> {
        Arc::new(Self {
            path: path.to_owned(),
            store: Arc::new(RwLock::new(Store::new(path))),
            excluded,
            state: Mutex::default(),
            changed: Condvar::new(),
            cancel: CancelToken::new(),
        })
    }

    /// Whether what was read here answers a query for this folder.
    pub fn is_for(&self, folder: &str, excluded: &Excluded) -> bool {
        is_same(&self.path, folder) && self.excluded.0 == excluded.0
    }

    /// Reads the folder, unless that was done a moment ago or is being done.
    pub fn refresh(self: &Arc<Self>) {
        let mut state = lock(&self.state);
        if state.reading || state.read_at.is_some_and(|at| at.elapsed() < Self::FRESH) {
            return;
        }
        let this = self.clone();
        let thread = std::thread::Builder::new().name("search-folder".into());
        state.reading = thread.spawn(move || this.read()).is_ok();
    }

    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }

    /// Waits until everything is read, but not longer than this. Whether it is.
    pub fn wait(&self, time: Duration) -> bool {
        let state = lock(&self.state);
        let waited = self
            .changed
            .wait_timeout_while(state, time, |state| state.reading);
        !waited.unwrap_or_else(|e| e.into_inner()).0.reading
    }

    /// Ends the reading.
    pub fn close(&self) {
        self.cancel.cancel();
    }

    fn read(&self) {
        let effort = Effort {
            threads: 4,
            quiet: None,
        };
        let jobs = vec![Job::new(ROOT, self.path.clone(), true)];
        // A link must not lead to what the user has excluded.
        let excluded = self.excluded.resolved(&self.path);
        let outcome = excluded.map_or_else(Outcome::default, |excluded| {
            let between = |progress: &Progress, _: &mut Reading| {
                lock(&self.state).progress.clone_from(progress);
                usize::MAX
            };
            crawl(&self.store, jobs, effort, &excluded, &self.cancel, between)
        });
        if outcome.error.is_none() && !self.cancel.is_cancelled() {
            let mut store = self.store.write().unwrap_or_else(|e| e.into_inner());
            store.remove_unseen(&outcome.reading);
            store.settle();
        }
        let mut state = lock(&self.state);
        state.progress = outcome.progress;
        state.error = outcome.error;
        state.reading = false;
        state.read_at = Some(Instant::now());
        drop(state);
        self.changed.notify_all();
    }
}
