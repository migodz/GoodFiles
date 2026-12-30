//! Windows integration. Contract: `gf_contracts::shell`.

use gf_runtime::{Builder, Module};
use std::sync::Arc;

#[derive(Default)]
pub struct Shell {}

impl Module for Shell {
    fn name(&self) -> &'static str {
        "shell"
    }

    fn register(self: Arc<Self>, _builder: &mut Builder) {}
}
