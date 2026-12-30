//! The only way in which this crate reaches a network, so that one switch closes it.

use gf_contracts::ErrorCode;
use gf_runtime::{CancelToken, Result};
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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
}

pub struct Response {
    pub status: u16,
    /// Names in lower case.
    pub headers: Vec<(String, String)>,
    /// Arrives while it is read. Reading fails within 200 ms after the request was cancelled,
    /// but not with `Interrupted`, after which `read_to_end` and others would go on.
    pub body: Box<dyn Read + Send>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }
}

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
}

impl Http for Gate {
    fn send(&self, request: &Request, cancel: &CancelToken) -> Result<Response> {
        cancel.check()?;
        if !self.open.load(Ordering::SeqCst) {
            return Err(ErrorCode::Unavailable.into());
        }
        self.http.send(request, cancel)
    }
}
