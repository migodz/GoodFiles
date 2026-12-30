//! Thumbnails, previews and picture edits. Contract: `gf_contracts::media`.
//!
//! Files are read in `goodfiles-worker.exe`, see [`register_isolated`]. This side only
//! decides what to read and checks what comes back.

mod extract;
mod pictures;
mod playback;
mod requests;
mod source;
mod text;

use gf_contracts::media::Preview;
use gf_runtime::{Builder, CancelToken, Module, Result};
use gf_worker::Services;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The functions that run in the separate process.
pub fn register_isolated(services: &mut Services) {
    text::register(services);
    pictures::register_isolated(services);
    playback::isolated::register(services);
}

pub struct Media {
    extractions: extract::Extractions,
    pictures: pictures::Pictures,
    playback: playback::Playback,
    requests: Arc<requests::Requests>,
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
            pictures: pictures::Pictures::new(program.clone(), data),
            playback: playback::Playback::new(program),
            requests: Arc::default(),
        }
    }
}

impl Media {
    /// `Preview::Media` of a file with sound or video, for `media.preview`. Fails with
    /// `unsupported` for contents that this computer cannot read.
    pub fn preview_playable(&self, path: &Path, cancel: &CancelToken) -> Result<Preview> {
        self.playback.preview(&self.pictures, path, cancel)
    }
}

impl Module for Media {
    fn name(&self) -> &'static str {
        "media"
    }

    fn register(self: Arc<Self>, builder: &mut Builder) {
        extract::register(&self, builder);
        pictures::register(&self, builder);
        playback::register(&self, builder);
        requests::Requests::register(&self.requests, builder);
    }

    fn stop(&self) {
        self.pictures.stop();
    }
}
