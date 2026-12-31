//! Thumbnails, previews and picture edits. Contract: `gf_contracts::media`.
//!
//! Files are read in `goodfiles-worker.exe`, see [`register_isolated`]. This side only
//! decides what to read and checks what comes back.

mod extract;
mod source;
mod text;

use gf_runtime::{Builder, Module};
use gf_worker::Services;
use std::path::PathBuf;
use std::sync::Arc;

/// The functions that run in the separate process.
pub fn register_isolated(services: &mut Services) {
    text::register(services);
}

#[derive(Default)]
pub struct Media {
    extractions: extract::Extractions,
}

impl Media {
    /// Uses another program than `goodfiles-worker.exe` beside the application. For tests.
    pub fn with_worker(program: PathBuf) -> Self {
        Self {
            extractions: extract::Extractions::new(Some(program)),
        }
    }
}

impl Module for Media {
    fn name(&self) -> &'static str {
        "media"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        extract::register(&self, builder);
    }
}
