//! Tags, notes, favorites and recent items. Contract: `gf_contracts::library`.

use gf_runtime::{Builder, Module};
use std::sync::Arc;

#[derive(Default)]
pub struct Library {}

impl Module for Library {
    fn name(&self) -> &'static str {
        "library"
    }

    fn register(self: Arc<Self>, _builder: &mut Builder) {}
}

#[cfg(test)]
mod tests;
