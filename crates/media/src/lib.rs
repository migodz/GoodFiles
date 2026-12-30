//! Thumbnails, previews and picture edits. Contract: `gf_contracts::media`.

use gf_runtime::{Builder, Module};
use std::sync::Arc;

#[derive(Default)]
pub struct Media {}

impl Module for Media {
    fn name(&self) -> &'static str {
        "media"
    }

    fn register(self: Arc<Self>, _builder: &mut Builder) {}
}
