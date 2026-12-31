//! Finds newer versions of the application, downloads and prepares them. See
//! installer/README.md.

mod engine;
mod feed;
#[cfg(windows)]
mod http;
mod priority;

pub use engine::{Settings, Setup, Status, Transport, Updater, Web};
pub use feed::Channel;
#[cfg(windows)]
pub use http::Internet;

use std::fmt;
use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    /// There is no network, or no secure connection to the server. With the error of Windows.
    Unreachable(u32),
    Timeout,
    /// The server answered with this HTTP status.
    Server(u16),
    /// The answer is not what was asked for.
    Unexpected(&'static str),
    Cancelled,
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(code) => write!(f, "no connection to the server (error {code})"),
            Self::Timeout => f.write_str("the server did not answer in time"),
            Self::Server(status) => write!(f, "the server answered with status {status}"),
            Self::Unexpected(what) => write!(f, "unexpected answer: {what}"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for FetchError {}

/// Never of the kind `Interrupted`, after which readers would try again.
impl From<FetchError> for io::Error {
    fn from(error: FetchError) -> Self {
        Self::other(error)
    }
}
