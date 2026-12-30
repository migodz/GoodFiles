//! Windows integration. Contract: `gf_contracts::shell`.

#[cfg(windows)]
mod actions;
#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod asked;
#[cfg(windows)]
mod drives;
#[cfg(windows)]
mod execute;
#[cfg(windows)]
mod explorer;
#[cfg(windows)]
mod facts;
#[cfg(windows)]
mod folder;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod images;
#[cfg(windows)]
mod items;
#[cfg(windows)]
mod measure;
#[cfg(windows)]
mod native;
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
mod testing;
#[cfg(test)]
#[cfg(windows)]
mod tests;

use gf_runtime::{Builder, Module, WindowId};
use std::sync::Arc;

#[derive(Default)]
pub struct Shell {
    #[cfg(windows)]
    asked: asked::Asked,
    #[cfg(windows)]
    measures: Arc<measure::Measures>,
}

impl Module for Shell {
    fn name(&self) -> &'static str {
        "shell"
    }

    #[cfg_attr(not(windows), expect(unused_variables))]
    fn register(self: Arc<Self>, builder: &mut Builder) {
        #[cfg(windows)]
        {
            actions::register(builder);
            apps::register(builder);
            explorer::register(builder);
            facts::register(builder, &self.asked);
            self.measures.register(builder);
            open::register(builder);
            pick::register(builder);
            properties::register(builder);
            share::register(builder);
        }
    }

    #[cfg_attr(not(windows), expect(unused_variables))]
    fn window_closed(&self, window: WindowId) {
        #[cfg(windows)]
        {
            self.asked.stop(window);
            self.measures.window_closed(window);
        }
    }

    fn stop(&self) {
        #[cfg(windows)]
        {
            self.measures.stop();
            images::wait_for_formats();
        }
    }
}
