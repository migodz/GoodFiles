//! Thumbnails, previews and picture edits. Contract: `gf_contracts::media`.
//!
//! Files are read in `goodfiles-worker.exe`, see [`register_isolated`]. This side only
//! decides what to read and checks what comes back.

mod edit;
mod extract;
mod location;
mod pictures;
mod playback;
mod preview;
mod properties;
mod requests;
mod source;
mod text;

pub use edit::Usage as OriginalsUsage;
use gf_contracts::media::Preview;
use gf_runtime::{Builder, CancelToken, Context, Module, Result, WindowId};
use gf_worker::Services;
pub use pictures::Reduced;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The functions that run in the separate process.
pub fn register_isolated(services: &mut Services) {
    text::register(services);
    pictures::register_isolated(services);
    preview::register(services);
    let mut readers = properties::Readers::default();
    preview::add_properties(&mut readers);
    playback::isolated::add_properties(&mut readers);
    readers.register(services);
    playback::isolated::register(services);
    edit::register_isolated(services);
}

pub struct Media {
    extractions: extract::Extractions,
    pictures: pictures::Pictures,
    playback: playback::Playback,
    previews: preview::host::Previews,
    properties: properties::PropertiesOfFiles,
    edits: edit::Edits,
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

    /// Also keeps pictures and originals below another folder. For tests.
    pub fn with_worker_and_data(program: PathBuf, data: PathBuf) -> Self {
        Self::build(Some(program), Some(data))
    }

    fn build(program: Option<PathBuf>, data: Option<PathBuf>) -> Self {
        Self {
            extractions: extract::Extractions::new(program.clone()),
            pictures: pictures::Pictures::new(program.clone(), data.clone()),
            playback: playback::Playback::new(program.clone()),
            previews: preview::host::Previews::new(program.clone()),
            properties: properties::PropertiesOfFiles::new(program.clone()),
            edits: edit::Edits::new(program, data),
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

    /// A picture of a file for a model: no wider or higher than `size` and 1,024 pixels, not
    /// enlarged, and without what the camera added. Fails with `unsupported` when the file has
    /// no picture, and with `onlyInCloud` instead of downloading it.
    pub fn picture(
        &self,
        context: &Context,
        path: &Path,
        size: u32,
        cancel: &CancelToken,
    ) -> Result<Reduced> {
        self.pictures.reduced(context, path, size, cancel)
    }

    /// Number and size of the originals that are kept of edited pictures. For the settings,
    /// like the next one; the contract has no command for them yet.
    pub fn originals(&self) -> Result<OriginalsUsage> {
        self.edits.originals()
    }

    /// Removes all originals, and with them the possibility to undo edits of pictures. Those
    /// that are being saved are finished first, which can take a while. Returns what was
    /// removed.
    pub fn clear_originals(&self) -> Result<OriginalsUsage> {
        self.edits.clear_originals()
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
        preview::host::register(&self, builder);
        properties::register(&self, builder);
        edit::register(&self, builder);
        requests::Requests::register(&self.requests, builder);
    }

    fn window_closed(&self, window: WindowId) {
        self.requests.window_closed(window);
    }

    fn start(&self, context: &Context) {
        self.edits.start(context);
    }

    fn stop(&self) {
        // First, because it may be in the middle of exchanging a file.
        self.edits.stop(Duration::from_millis(200));
        self.pictures.stop();
    }
}
