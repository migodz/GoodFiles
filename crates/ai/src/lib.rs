//! Optional AI features. Contract: `gf_contracts::ai`.

pub mod address;
pub mod asking;
pub mod clock;
pub mod cloud;
pub mod credential;
pub mod documents;
#[cfg(not(windows))]
mod elsewhere;
pub mod find;
pub mod http;
pub mod interpret;
pub mod job;
pub mod local;
pub mod model;
pub mod plans;
pub mod reading;
pub mod schema;
pub mod searches;
pub mod setup;
pub mod sse;
#[cfg(test)]
pub mod testing;
#[cfg(windows)]
mod winhttp;

#[cfg(not(windows))]
pub use elsewhere::{CredentialManager, WinHttp};
#[cfg(windows)]
pub use {credential::CredentialManager, winhttp::WinHttp};

use gf_runtime::{Builder, Module};
use std::sync::Arc;

#[derive(Default)]
pub struct Ai {}

impl Module for Ai {
    fn name(&self) -> &'static str {
        "ai"
    }

    fn register(self: Arc<Self>, _builder: &mut Builder) {}
}
