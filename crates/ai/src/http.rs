//! The only way in which this crate reaches a network, so that one switch closes it.

use gf_contracts::ErrorCode;
use gf_runtime::{CancelToken, Result};
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

/// Not `Debug`: headers carry keys.
#[derive(Clone)]
pub struct Request {
    pub method: Method,
    /// `https`, or `http` for this computer only.
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// How long the server may send nothing, before the first byte and between two pieces.
    /// `None` leaves it the minutes that a model can think or load before it writes.
    pub quiet: Option<Duration>,
}

pub struct Response {
    pub status: u16,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    /// Arrives while it is read. Reading fails within 200 ms after the request was cancelled,
    /// but not with `Interrupted`, after which `read_to_end` and others would go on. It fails
    /// with `TimedOut` when nothing more arrives in time.
    pub body: Box<dyn Read + Send>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }
}

/// `ErrorInfo::os_code` when a request was sent and its answer does not arrive in time. The
/// service may still work on it, so sending it again could cost the user twice.
pub const TIMED_OUT: u32 = 0x8007_2EE2;

/// Blocks until the head of the answer has arrived. An answer with an error status is not an
/// error here.
pub trait Http: Send + Sync {
    fn send(&self, request: &Request, cancel: &CancelToken) -> Result<Response>;
}

/// Lets nothing through unless the user has turned AI on. Closing it also ends what is on its
/// way, because the tasks are cancelled then.
#[derive(Clone)]
pub struct Gate {
    open: Arc<AtomicBool>,
    http: Arc<dyn Http>,
}

impl Gate {
    pub fn new(http: Arc<dyn Http>) -> Self {
        Self {
            open: Arc::default(),
            http,
        }
    }

    pub fn set(&self, open: bool) {
        self.open.store(open, Ordering::SeqCst);
    }

    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }
}

impl Http for Gate {
    fn send(&self, request: &Request, cancel: &CancelToken) -> Result<Response> {
        cancel.check()?;
        if !self.is_open() {
            return Err(ErrorCode::Unavailable.into());
        }
        self.http.send(request, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct Counted(AtomicUsize);

    impl Http for Counted {
        fn send(&self, _request: &Request, _cancel: &CancelToken) -> Result<Response> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Response {
                status: 204,
                headers: Vec::new(),
                body: Box::new(std::io::empty()),
            })
        }
    }

    #[test]
    fn nothing_leaves_while_the_gate_is_closed() {
        let inner = Arc::new(Counted::default());
        let gate = Gate::new(inner.clone());
        // Tasks hold copies.
        let copy = gate.clone();
        let request = Request {
            method: Method::Get,
            url: "https://api.example.com".into(),
            headers: Vec::new(),
            body: Vec::new(),
            quiet: None,
        };
        let send = || copy.send(&request, &CancelToken::new());

        assert_eq!(send().err().unwrap().code, ErrorCode::Unavailable);
        assert_eq!(inner.0.load(Ordering::SeqCst), 0);
        gate.set(true);
        assert_eq!(send().unwrap().status, 204);
        gate.set(false);
        assert_eq!(send().err().unwrap().code, ErrorCode::Unavailable);
        assert_eq!(inner.0.load(Ordering::SeqCst), 1);
    }
}
