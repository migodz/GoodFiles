//! File index and search. Contract: `gf_contracts::search`.

use gf_runtime::{Builder, Module};
use std::sync::Arc;

#[derive(Default)]
pub struct Search {}

impl Module for Search {
    fn name(&self) -> &'static str {
        "search"
    }

    fn register(self: Arc<Self>, _builder: &mut Builder) {}
}
