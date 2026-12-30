//! Thumbnails, previews and picture edits. Contract: `gf_contracts::media`.
//!
//! Files are read in `goodfiles-worker.exe`, see [`register_isolated`]. This side only
//! decides what to read and checks what comes back.

mod extract;
mod pictures;
mod source;
mod text;

use gf_runtime::{Builder, Module};
use gf_worker::Services;
use std::path::PathBuf;
use std::sync::Arc;

/// The functions that run in the separate process.
pub fn register_isolated(services: &mut Services) {
    text::register(services);
    pictures::register_isolated(services);
}

pub struct Media {
    extractions: extract::Extractions,
    pictures: pictures::Pictures,
}

impl Default for Media {
    fn default() -> Self {
        Self::build(None, None)
    }
}

impl Media {
    /// Uses another program than `goodfiles-worker.exe` beside the application. For tests.
    pub fn with_worker(program: PathBuf) -> Self {
        Self::build(Some(program), None)
    }

    /// Also keeps the pictures below another folder. For tests.
    pub fn with_worker_and_data(program: PathBuf, data: PathBuf) -> Self {
        Self::build(Some(program), Some(data))
    }

    fn build(program: Option<PathBuf>, data: Option<PathBuf>) -> Self {
        Self {
            extractions: extract::Extractions::new(program.clone()),
            pictures: pictures::Pictures::new(program, data),
        }
    }
}

impl Module for Media {
    fn name(&self) -> &'static str {
        "media"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        extract::register(&self, builder);
        pictures::register(&self, builder);
    }

    fn stop(&self) {
        self.pictures.stop();
    }
}
