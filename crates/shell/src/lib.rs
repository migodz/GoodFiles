//! Windows integration. Contract: `gf_contracts::shell`.

#[cfg(windows)]
mod actions;
#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod drives;
#[cfg(windows)]
mod execute;
#[cfg(windows)]
mod explorer;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod images;
#[cfg(windows)]
mod items;
#[cfg(windows)]
mod open;
#[cfg(windows)]
mod pick;
#[cfg(windows)]
mod print;
#[cfg(windows)]
mod program;
#[cfg(windows)]
mod properties;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod share;
#[cfg(windows)]
mod sta;
#[cfg(windows)]
mod stand;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod terminal;
#[cfg(test)]
#[cfg(windows)]
mod tests;

use gf_runtime::{Builder, Module};
use std::sync::Arc;

#[derive(Default)]
pub struct Shell {}

impl Module for Shell {
    fn name(&self) -> &'static str {
        "shell"
    }

    #[cfg_attr(not(windows), allow(unused_variables))]
    fn register(self: Arc<Self>, builder: &mut Builder) {
        #[cfg(windows)]
        {
            actions::register(builder);
            apps::register(builder);
            explorer::register(builder);
            open::register(builder);
            pick::register(builder);
            properties::register(builder);
            share::register(builder);
        }
    }

    fn stop(&self) {
        #[cfg(windows)]
        images::wait_for_formats();
    }
}
