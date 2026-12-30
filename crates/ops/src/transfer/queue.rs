use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};

/// Hands work to the threads of one operation. Holds few pieces at a time, so that a large
/// folder is read at the speed at which it is copied.
pub struct Queue<T> {
    state: Mutex<State<T>>,
    /// Work arrived, or the end.
    filled: Condvar,
    /// Work was taken or finished.
    drained: Condvar,
}

struct State<T> {
    waiting: VecDeque<T>,
    /// Taken and not finished.
    busy: usize,
    closed: bool,
}

const ROOM: usize = 512;

impl<T> Queue<T> {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                waiting: VecDeque::new(),
                busy: 0,
                closed: false,
            }),
            filled: Condvar::new(),
            drained: Condvar::new(),
        }
    }

    /// Waits for room.
    pub fn push(&self, work: T) {
        let mut state = self
            .drained
            .wait_while(self.lock(), |state| state.waiting.len() >= ROOM)
            .unwrap_or_else(|e| e.into_inner());
        state.waiting.push_back(work);
        drop(state);
        self.filled.notify_one();
    }

    /// Waits for work; `None` after [`Queue::close`]. Every piece is reported with
    /// [`Queue::finished`].
    pub fn next(&self) -> Option<T> {
        let state = self
            .filled
            .wait_while(self.lock(), |state| {
                state.waiting.is_empty() && !state.closed
            })
            .unwrap_or_else(|e| e.into_inner());
        self.take(state)
    }

    /// Takes work only when some is waiting.
    pub fn try_next(&self) -> Option<T> {
        self.take(self.lock())
    }

    fn take(&self, mut state: MutexGuard<'_, State<T>>) -> Option<T> {
        let work = state.waiting.pop_front()?;
        state.busy += 1;
        drop(state);
        self.drained.notify_all();
        Some(work)
    }

    pub fn finished(&self, pieces: usize) {
        self.lock().busy -= pieces;
        self.drained.notify_all();
    }

    /// Waits until everything that was pushed is finished.
    pub fn wait_idle(&self) {
        drop(
            self.drained
                .wait_while(self.lock(), |state| {
                    state.busy > 0 || !state.waiting.is_empty()
                })
                .unwrap_or_else(|e| e.into_inner()),
        );
    }

    pub fn close(&self) {
        self.lock().closed = true;
        self.filled.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}
