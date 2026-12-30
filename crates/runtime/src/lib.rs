//! Connects modules to each other and to the interface.
//!
//! A module implements [`Module`] and registers its commands. Everything else reaches it
//! through [`Context::call`] or through events, so modules compile, test and fail on their own.

mod cancel;
pub mod perf;
mod registry;

pub use cancel::CancelToken;
pub use registry::{Builder, Context, Module, Runtime, Sink, WeakContext};

pub type Result<T> = std::result::Result<T, gf_contracts::ErrorInfo>;
