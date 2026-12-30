//! Runs code that may crash, hang or be attacked by a damaged file in `goodfiles-worker.exe`.
//!
//! A module declares each function as a [`Call`], registers it on the side of the separate
//! process with [`Services::add`] (see `crates/worker-process`), and calls it through
//! [`Workers`]:
//!
//! ```
//! use gf_worker::{Answer, Call, FilePath, Profile, Services, Workers};
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Serialize, Deserialize)]
//! struct CountParams {
//!     file: FilePath,
//! }
//!
//! enum CountPages {}
//! impl Call for CountPages {
//!     const NAME: &'static str = "media.countPages";
//!     type Params = CountParams;
//!     type Result = u32;
//! }
//!
//! // In the separate process:
//! fn register(services: &mut Services) {
//!     services.add::<CountPages>(|_task, params| {
//!         let _ = params.file;
//!         Ok(Answer::from(12))
//!     });
//! }
//!
//! // In the application; processes start with the first call:
//! let workers = Workers::new(Profile::Files, 4);
//! # let _ = (register, workers);
//! // let pages = workers.call::<CountPages>(&params, &cancel)?.result;
//! ```
//!
//! Every process handles one call at a time, so a crash concerns exactly one file. Calls wait
//! for their answer: never make them on a window's thread.
//!
//! Tests of a module can start the test program itself as the separate process, as
//! `tests/isolation.rs` does, because `goodfiles-worker` is not built for them.

mod host;
mod process;
mod serve;
#[cfg(windows)]
mod system;
mod wire;

pub use host::{Worker, Workers};
pub use serve::{Services, Task, run};
pub use wire::FilePath;

use gf_contracts::{ErrorCode, ErrorInfo};
use serde::{Serialize, de::DeserializeOwned};
use std::time::Duration;

/// A function that runs in a separate process.
pub trait Call: 'static {
    /// `<module>.<function>`, unique among all calls.
    const NAME: &'static str;
    /// The process counts as hung when nothing is heard from it for this long: neither the
    /// answer nor [`Task::alive`]. `None` only for calls that wait for the user, such as a
    /// command of another application that shows a dialog; such a call also finishes when
    /// the application ends before it.
    const LIMIT: Option<Duration> = Some(Duration::from_secs(10));
    /// The JSON text may have up to 16 MB: pass a folder and names, not a full path per file.
    type Params: Serialize + DeserializeOwned;
    /// Comes from a process that may be under the control of a malicious file: check numbers
    /// before using them as sizes or positions.
    ///
    /// The same type has to read what it wrote. JSON has no NaN and no infinity, so replace
    /// them first: a result that cannot be read counts as a crash. Long text belongs in
    /// [`Answer::bytes`], because the JSON text may have up to 16 MB.
    type Result: Serialize + DeserializeOwned;
}

/// Result of a call, with binary contents such as pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer<T> {
    pub result: T,
    pub bytes: Vec<u8>,
}

impl<T> From<T> for Answer<T> {
    fn from(result: T) -> Self {
        Self {
            result,
            bytes: Vec::new(),
        }
    }
}

/// What the separate process may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// Reads files that nobody checked. It cannot change files or settings of the user, start
    /// programs, or use more than 2 GB of memory. Calls run in a multithreaded COM apartment.
    ///
    /// Windows refuses the changes because the process has low integrity. On Windows Server
    /// 2025 this was checked to hold for exFAT drives and for a share of the same computer.
    /// Shares of other computers decide by themselves and have not been checked.
    Files,
    /// Runs extensions of other applications, with the rights of the user. Calls run on a
    /// single-threaded COM apartment that handles window messages between calls.
    Extensions,
}

impl Profile {
    const ALL: [Self; 2] = [Self::Files, Self::Extensions];

    /// Command line argument.
    fn name(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Extensions => "extensions",
        }
    }
}

/// Why a call has no result.
#[derive(Debug)]
pub enum Failure {
    /// The function ran and reported this.
    Refused(ErrorInfo),
    /// The process ended during the call.
    Crashed,
    /// Nothing was heard within [`Call::LIMIT`]; the process was ended.
    NoAnswer,
    Cancelled,
    /// The process could not be started, or not be prepared. Says nothing about the file.
    NotStarted(std::io::Error),
}

/// Modules that can say more about a crash, such as "this file is damaged", match on
/// [`Failure`] instead.
impl From<Failure> for ErrorInfo {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Refused(error) => error,
            Failure::Cancelled => ErrorCode::Cancelled.into(),
            Failure::NotStarted(error) => Self {
                code: ErrorCode::Unavailable,
                ..Self::from_io(&error)
            },
            Failure::Crashed | Failure::NoAnswer => ErrorCode::Internal.into(),
        }
    }
}
