//! What the shell module may ask of the windows.

use crate::outbox::{Outbox, Outgoing};
use crate::window::windows;
use gf_runtime::WindowId;
use gf_shell::Desktop;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;

/// For the global shortcut and for clicks on notifications.
pub struct Front(pub Arc<Outbox>);

impl Desktop for Front {
    fn show(&self, window: Option<WindowId>) -> Option<WindowId> {
        let (answer, shown) = sync_channel(1);
        self.0.push(Outgoing::Do(Box::new(move || {
            let shown = windows().and_then(|windows| windows.bring_forward(window));
            let _ = answer.send(shown);
        })));
        // The outbox drops the task when the application ends, and with it the sender.
        shown.recv().ok().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::Prefs;
    use crate::window::opening::Opening;
    use crate::window::tests::{TestWindows, visible};
    use std::thread::JoinHandle;

    fn ask(test: &TestWindows, window: Option<WindowId>) -> JoinHandle<Option<WindowId>> {
        let front = Front(test.windows.outbox.clone());
        std::thread::spawn(move || front.show(window))
    }

    fn shown(test: &TestWindows, window: Option<WindowId>) -> Option<WindowId> {
        let asking = ask(test, window);
        test.settle_until(|| asking.is_finished());
        asking.join().unwrap()
    }

    #[test]
    fn the_window_that_is_asked_for_answers_or_the_one_used_last() {
        let test = TestWindows::new("front", Prefs::default());
        let first = test.open(None);
        let second = test.open(None);
        assert_eq!(shown(&test, Some(first.id)), Some(first.id));
        test.windows.used(&second);
        assert_eq!(shown(&test, None), Some(second.id));
        assert_eq!(shown(&test, Some(WindowId(99))), Some(second.id));
        // One that opens behind the others appears in front now.
        let opening = test.loading(Opening {
            quiet: true,
            ..Opening::default()
        });
        assert_eq!(shown(&test, Some(opening.id)), Some(opening.id));
        assert!(!opening.contents.quiet.get());
    }

    #[test]
    fn the_window_in_the_background_appears() {
        let test = TestWindows::new("front-hidden", Prefs::default());
        test.windows.close(&test.open(None));
        let hidden = test.windows.background_window().unwrap();
        test.ready(&hidden);
        assert!(!visible(&hidden));
        assert_eq!(shown(&test, None), Some(hidden.id));
        assert!(visible(&hidden));
    }

    #[test]
    fn nobody_waits_for_an_application_that_ends() {
        let test = TestWindows::new("front-end", Prefs::default());
        test.open(None);
        let before = ask(&test, None);
        while test.windows.outbox.is_empty() {
            std::thread::yield_now();
        }
        test.windows.outbox.close();
        assert_eq!(before.join().unwrap(), None);
        assert_eq!(ask(&test, None).join().unwrap(), None);
    }
}
