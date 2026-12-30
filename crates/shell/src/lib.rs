//! Windows integration. Contract: `gf_contracts::shell`.

#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod execute;
#[cfg(windows)]
mod explorer;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod items;
#[cfg(windows)]
mod open;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod sta;
#[cfg(windows)]
mod system;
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
            apps::register(builder);
            explorer::register(builder);
            open::register(builder);
        }
    }
}
