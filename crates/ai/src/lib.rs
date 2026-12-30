//! Optional AI features. Contract: `gf_contracts::ai`.

pub mod http;
pub mod model;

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
