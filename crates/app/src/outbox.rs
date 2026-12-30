//! Carries messages from worker threads to the window thread.

use gf_runtime::{Resource, Sink, WindowId, WindowTask};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Tells the dispatcher window that the outbox has content. One is under way for as long as
/// that is so.
pub const WM_OUTBOX: u32 = WM_APP + 1;

pub enum Outgoing {
    /// JSON for one window, or for all of them.
    Message(Option<WindowId>, String),
    /// An event for one window, with its name.
    Event(WindowId, &'static str, String),
    Frame(WindowId, Vec<u8>),
    Task(WindowId, WindowTask),
    /// Answers the question with this number.
    Resource(WindowId, u32, Resource),
    /// Runs on the window thread without a window.
    Do(Box<dyn FnOnce() + Send>),
}

#[derive(Default)]
pub struct Outbox {
    queue: Mutex<Queue>,
    dispatcher: AtomicIsize,
}

#[derive(Default)]
struct Queue {
    items: VecDeque<Outgoing>,
    closed: bool,
}

impl Outbox {
    /// Sets the window that receives `WM_OUTBOX`.
    pub fn attach(&self, dispatcher: HWND) {
        self.dispatcher
            .store(dispatcher.0 as isize, Ordering::Release);
        self.wake();
    }

    pub fn push(&self, item: Outgoing) {
        let first = {
            let mut queue = self.queue();
            if queue.closed {
                // Not while the queue is locked: a task may own something that pushes at its end.
                drop(queue);
                drop(item);
                return;
            }
            queue.items.push_back(item);
            queue.items.len() == 1
        };
        if first {
            self.wake();
        }
    }

    /// Drops everything, now and from now on, because the message loop is over. Threads that wait
    /// for the window thread learn from that that nobody will answer.
    pub fn close(&self) {
        let items = {
            let mut queue = self.queue();
            queue.closed = true;
            std::mem::take(&mut queue.items)
        };
        drop(items);
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.queue().items.is_empty()
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes one item. When more wait, another message follows, so that they are also delivered
    /// while the item runs a message loop of its own, such as a dialog, and stay in order.
    pub fn next(&self) -> Option<Outgoing> {
        let (item, more) = {
            let mut queue = self.queue();
            (queue.items.pop_front(), !queue.items.is_empty())
        };
        if more {
            self.wake();
        }
        item
    }

    fn wake(&self) {
        let dispatcher = self.dispatcher.load(Ordering::Acquire);
        if dispatcher != 0 {
            // SAFETY: posting to a window that is gone only returns an error.
            let _ = unsafe {
                PostMessageW(
                    Some(HWND(dispatcher as *mut _)),
                    WM_OUTBOX,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
    }
}

impl Sink for Outbox {
    fn event(&self, to: Option<WindowId>, name: &'static str, data: Value) {
        let message = json!({ "event": name, "data": data }).to_string();
        self.push(match to {
            Some(window) => Outgoing::Event(window, name, message),
            None => Outgoing::Message(None, message),
        });
    }

    fn frame(&self, to: WindowId, bytes: Vec<u8>) {
        self.push(Outgoing::Frame(to, bytes));
    }

    fn run(&self, on: WindowId, task: WindowTask) {
        self.push(Outgoing::Task(on, task));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::w;

    type Seen = Rc<RefCell<Vec<String>>>;

    thread_local! {
        static TEST: RefCell<Option<(Rc<Outbox>, Seen)>> =
            const { RefCell::new(None) };
    }

    unsafe extern "system" fn deliver(
        window: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        if message == WM_OUTBOX {
            let (outbox, seen) = TEST.with_borrow(|test| test.clone()).unwrap();
            match outbox.next() {
                Some(Outgoing::Message(_, text)) => seen.borrow_mut().push(text),
                Some(Outgoing::Do(task)) => task(),
                _ => {}
            }
            return Default::default();
        }
        // SAFETY: forwards the arguments Windows passed.
        unsafe { DefWindowProcW(window, message, w, l) }
    }

    /// Handles all messages that wait, as the loop of a dialog does.
    fn pump() {
        let mut message = MSG::default();
        // SAFETY: the usual loop; `message` outlives every call.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }

    #[test]
    fn a_nested_message_loop_keeps_the_order() {
        let outbox = Rc::new(Outbox::default());
        let seen = Seen::default();
        TEST.set(Some((outbox.clone(), seen.clone())));
        let message = |text: &str| Outgoing::Message(None, text.into());
        outbox.push(message("1"));
        outbox.push(Outgoing::Do(Box::new(pump)));
        outbox.push(message("2"));
        outbox.push(message("3"));
        // SAFETY: a window that only receives messages, with a procedure of this thread.
        unsafe {
            let class = WNDCLASSW {
                lpszClassName: w!("GoodFiles.Test"),
                lpfnWndProc: Some(deliver),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class.lpszClassName,
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            );
            outbox.attach(window.unwrap());
        }
        pump();
        outbox.push(message("4"));
        pump();
        assert_eq!(*seen.borrow(), ["1", "2", "3", "4"]);
    }
}
