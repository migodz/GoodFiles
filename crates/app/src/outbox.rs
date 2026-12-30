//! Carries messages from worker threads to the window thread.

use gf_runtime::{Sink, WindowId, WindowTask};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Tells the dispatcher window that the outbox has content.
pub const WM_OUTBOX: u32 = WM_APP + 1;

pub enum Outgoing {
    /// JSON for one window, or for all of them.
    Message(Option<WindowId>, String),
    Frame(WindowId, Vec<u8>),
    Task(WindowId, WindowTask),
    /// Runs on the window thread without a window.
    Do(Box<dyn FnOnce() + Send>),
}

#[derive(Default)]
pub struct Outbox {
    queue: Mutex<VecDeque<Outgoing>>,
    dispatcher: AtomicIsize,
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
            let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            queue.push_back(item);
            queue.len() == 1
        };
        if first {
            self.wake();
        }
    }

    pub fn take(&self) -> VecDeque<Outgoing> {
        std::mem::take(&mut *self.queue.lock().unwrap_or_else(|e| e.into_inner()))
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
        self.push(Outgoing::Message(to, message));
    }

    fn frame(&self, to: WindowId, bytes: Vec<u8>) {
        self.push(Outgoing::Frame(to, bytes));
    }

    fn run(&self, on: WindowId, task: WindowTask) {
        self.push(Outgoing::Task(on, task));
    }
}
