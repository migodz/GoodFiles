//! File operations. Contract: `gf_contracts::ops`.

// Until the tasks and commands that use the parts below are here.
#![allow(dead_code, unused_imports)]

mod archive;
mod blockers;
mod clipboard;
#[cfg(windows)]
mod com;
mod control;
mod disk;
mod effects;
mod journal;
mod names;
mod paths;
mod recycle;
mod shortcut;
mod stamp;
mod transfer;
mod work;
mod works;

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
