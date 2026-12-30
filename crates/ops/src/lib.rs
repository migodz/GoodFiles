//! File operations. Contract: `gf_contracts::ops`.

use gf_runtime::{Builder, Module};
use std::sync::Arc;

#[derive(Default)]
pub struct Ops {}

impl Module for Ops {
    fn name(&self) -> &'static str {
        "ops"
    }

    fn register(self: Arc<Self>, _builder: &mut Builder) {}
}
