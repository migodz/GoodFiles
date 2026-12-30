//! File operations. Contract: `gf_contracts::ops`.

// Until the tasks and commands that use the parts below are here.
#![allow(dead_code, unused_imports)]

mod archive;
mod arrange;
mod blockers;
mod clipboard;
#[cfg(windows)]
mod com;
mod control;
mod disk;
mod effects;
mod elevated;
mod journal;
mod look;
mod names;
mod paths;
mod recycle;
mod rename;
mod reverse;
mod shortcut;
mod stamp;
#[cfg(test)]
mod testing;
mod transfer;
mod work;
mod works;

/// Main function of the helper `goodfiles-elevated.exe`, see `elevated`.
#[cfg(windows)]
pub use elevated::run_helper;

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
