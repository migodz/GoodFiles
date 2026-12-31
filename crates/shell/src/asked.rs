//! Answers that take long, and that nobody waits for any more when the window has closed or asks
//! the same again.

use gf_contracts::{Command, ErrorCode};
use gf_runtime::{CancelToken, Context, Result, WindowId};
use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How soon it is noticed that an answer is not wanted any more.
const NOTICE: Duration = Duration::from_millis(50);

/// The requests that are being answered: one of each command and window, because a dialog that
/// asks again has no use for the first answer. That one fails with `cancelled`.
#[derive(Clone, Default)]
pub struct Asked(Arc<Mutex<Running>>);

#[derive(Default)]
struct Running {
    last: u64,
    windows: HashMap<(WindowId, &'static str), (u64, CancelToken)>,
}

/// What is answered when the task needs more than this time. It is stopped then.
pub struct Late<T> {
    after: Duration,
    answer: T,
}

impl<T> Late<T> {
    pub fn after(after: Duration, answer: T) -> Self {
        Self { after, answer }
    }
}

impl Asked {
    /// Runs `task` on a thread of its own. When it hangs, for example because a server does not
    /// answer, it is left alone and ends by itself.
    pub fn answer<C: Command>(
        &self,
        context: &Context,
        late: Option<Late<C::Result>>,
        task: impl FnOnce(&CancelToken) -> Result<C::Result> + Send + 'static,
    ) -> Result<C::Result>
    where
        C::Result: Send + 'static,
    {
        let key = (context.window(), C::NAME);
        let start = Instant::now();
        let stop = CancelToken::new();
        let number = {
            let mut running = self.lock();
            running.last += 1;
            let number = running.last;
            if let Some((_, before)) = running.windows.insert(key, (number, stop.clone())) {
                before.cancel();
            }
            number
        };
        let (done, answer) = mpsc::channel();
        let seen = stop.clone();
        std::thread::spawn(move || done.send(task(&seen)));
        let answer = loop {
            match answer.recv_timeout(NOTICE) {
                Ok(answer) => break answer,
                Err(RecvTimeoutError::Disconnected) => break Err(ErrorCode::Internal.into()),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if stop.is_cancelled() || context.window_closed() {
                stop.cancel();
                break Err(ErrorCode::Cancelled.into());
            }
            if late
                .as_ref()
                .is_some_and(|late| start.elapsed() >= late.after)
            {
                stop.cancel();
                break late
                    .map(|late| late.answer)
                    .ok_or(ErrorCode::Internal.into());
            }
        };
        let mut running = self.lock();
        let last = running.windows.get(&key);
        if last.is_some_and(|(last, _)| *last == number) {
            running.windows.remove(&key);
        }
        answer
    }

    /// Ends everything that is read for a window.
    pub fn stop(&self, window: WindowId) {
        for ((of, _), (_, stop)) in &self.lock().windows {
            if *of == window {
                stop.cancel();
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Running> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::NoWindow;
    use gf_contracts::Empty;
    use gf_runtime::{Builder, Runtime};

    enum Ask {}
    impl Command for Ask {
        const NAME: &'static str = "test.ask";
        type Params = Empty;
        type Result = u32;
    }

    enum Other {}
    impl Command for Other {
        const NAME: &'static str = "test.other";
        type Params = Empty;
        type Result = u32;
    }

    fn runtime() -> Runtime {
        Builder::new().build(Arc::new(NoWindow))
    }

    /// Hangs until the end of the test, whatever it is asked. Tells when it began, and returns
    /// what it was told in the end.
    fn hang(began: mpsc::Sender<CancelToken>) -> impl FnOnce(&CancelToken) -> Result<u32> + Send {
        move |stop| {
            began.send(stop.clone()).unwrap();
            std::thread::sleep(Duration::from_secs(3));
            Ok(1)
        }
    }

    #[test]
    fn a_new_request_of_the_window_ends_the_one_before() {
        let runtime = runtime();
        let asked = Asked::default();
        let window = |number| runtime.context().for_window(WindowId(number));
        let (began, begun) = mpsc::channel();
        let ask = |number| {
            let (asked, context, began) = (asked.clone(), window(number), began.clone());
            std::thread::spawn(move || {
                let answer = asked.answer::<Ask>(&context, None, hang(began));
                (answer, Instant::now())
            })
        };
        let first = ask(1);
        let stop = begun.recv().unwrap();
        // Another window has nothing to do with it, nor has another question.
        assert_eq!(asked.answer::<Ask>(&window(2), None, |_| Ok(2)), Ok(2));
        assert_eq!(asked.answer::<Other>(&window(1), None, |_| Ok(2)), Ok(2));
        assert!(!stop.is_cancelled());
        let again = Instant::now();
        assert_eq!(asked.answer::<Ask>(&window(1), None, |_| Ok(3)), Ok(3));
        let (answer, ended) = first.join().unwrap();
        assert_eq!(answer, Err(ErrorCode::Cancelled.into()));
        assert!(ended - again < Duration::from_millis(200));
        assert!(stop.is_cancelled());
        assert!(asked.lock().windows.is_empty());
    }

    #[test]
    fn nothing_is_read_for_a_window_that_has_closed() {
        let runtime = runtime();
        let context = runtime.context().for_window(WindowId(1));
        let (began, begun) = mpsc::channel();
        let answering = {
            let context = context.clone();
            std::thread::spawn(move || {
                let answer = Asked::default().answer::<Ask>(&context, None, hang(began));
                (answer, Instant::now())
            })
        };
        let stop = begun.recv().unwrap();
        let closed = Instant::now();
        runtime.window_closed(WindowId(1));
        let (answer, ended) = answering.join().unwrap();
        assert_eq!(answer, Err(ErrorCode::Cancelled.into()));
        assert!(ended - closed < Duration::from_millis(200));
        assert!(stop.is_cancelled());
    }

    #[test]
    fn a_window_can_stop_everything_it_asked() {
        let runtime = runtime();
        let asked = Asked::default();
        let (began, begun) = mpsc::channel();
        let ask = |number, other: bool| {
            let context = runtime.context().for_window(WindowId(number));
            let (asked, began) = (asked.clone(), began.clone());
            std::thread::spawn(move || {
                let answer = match other {
                    true => asked.answer::<Other>(&context, None, hang(began)),
                    false => asked.answer::<Ask>(&context, None, hang(began)),
                };
                (answer, Instant::now())
            })
        };
        let answers = [ask(1, false), ask(1, true), ask(2, false)];
        for _ in &answers {
            begun.recv().unwrap();
        }
        let stopped = Instant::now();
        asked.stop(WindowId(1));
        let [first, second, other] = answers.map(|answer| answer.join().unwrap());
        for (answer, ended) in [first, second] {
            assert_eq!(answer, Err(ErrorCode::Cancelled.into()));
            assert!(ended - stopped < Duration::from_millis(200));
        }
        assert_eq!(other.0, Ok(1));
    }

    #[test]
    fn a_task_that_takes_too_long_is_stopped_and_answered_without() {
        let runtime = runtime();
        let context = runtime.context().for_window(WindowId(1));
        let (began, begun) = mpsc::channel();
        let start = Instant::now();
        let late = Late::after(Duration::from_millis(100), 7);
        let answer = Asked::default().answer::<Ask>(&context, Some(late), hang(began));
        assert_eq!(answer, Ok(7));
        assert!(start.elapsed() < Duration::from_millis(300));
        assert!(begun.recv().unwrap().is_cancelled());
        let late = Late::after(Duration::from_secs(5), 7);
        let answer = Asked::default().answer::<Ask>(&context, Some(late), |_| Ok(1));
        assert_eq!(answer, Ok(1));
    }
}
