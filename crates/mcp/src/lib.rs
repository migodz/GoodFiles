//! Access for other AI applications. Contract: `gf_contracts::mcp`.

use gf_runtime::{Builder, Module};
use std::sync::Arc;

#[derive(Default)]
pub struct Mcp {}

impl Module for Mcp {
    fn name(&self) -> &'static str {
        "mcp"
    }

    fn register(self: Arc<Self>, _builder: &mut Builder) {}
}
