//! Windows integration. Contract: `gf_contracts::shell`.

#[cfg(windows)]
mod actions;
#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod asked;
#[cfg(windows)]
mod blockers;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod data;
mod desktop;
#[cfg(windows)]
mod details;
#[cfg(windows)]
mod device;
#[cfg(windows)]
mod drag;
#[cfg(windows)]
mod drives;
#[cfg(windows)]
mod eject;
#[cfg(windows)]
mod encrypted;
#[cfg(windows)]
mod execute;
#[cfg(windows)]
mod explorer;
#[cfg(windows)]
mod facts;
#[cfg(windows)]
mod folder;
#[cfg(windows)]
mod hotkey;
#[cfg(windows)]
mod icon;
#[cfg(windows)]
mod images;
#[cfg(windows)]
mod incoming;
#[cfg(windows)]
mod integration;
#[cfg(windows)]
mod items;
#[cfg(windows)]
mod jump_list;
#[cfg(windows)]
mod language;
#[cfg(windows)]
mod menu;
#[cfg(windows)]
mod native;
#[cfg(windows)]
mod network;
#[cfg(windows)]
mod new_types;
#[cfg(windows)]
mod notify;
#[cfg(windows)]
mod open;
#[cfg(windows)]
mod permissions;
#[cfg(windows)]
mod pick;
#[cfg(windows)]
mod print;
#[cfg(windows)]
mod program;
#[cfg(windows)]
mod properties;
#[cfg(windows)]
mod quick_access;
#[cfg(windows)]
mod receive;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod removal;
#[cfg(windows)]
mod replace;
#[cfg(windows)]
mod share;
#[cfg(windows)]
mod shortcut;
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
#[cfg(windows)]
mod unfinished;
#[cfg(windows)]
mod versions;
#[cfg(windows)]
mod volume_name;
#[cfg(windows)]
mod watch;

pub use desktop::Desktop;
#[cfg(windows)]
pub use drag::Drops;
#[cfg(windows)]
pub use menu::{Menus, serve as serve_menus, serve_through as serve_menus_through};
#[cfg(windows)]
pub use unfinished::watch_unfinished;

use desktop::NoDesktop;
use gf_runtime::{Builder, Context, Module, WindowId};
use std::sync::Arc;

/// Identity of the application in Windows, for its notifications and its button in the taskbar.
/// The process sets it with `SetCurrentProcessExplicitAppUserModelID` before its first window,
/// and shortcuts of an installer carry the same one.
pub const APP_ID: &str = "GoodFiles.GoodFiles";

pub struct Shell {
    #[cfg(windows)]
    asked: asked::Asked,
    #[cfg(windows)]
    clipboard: Arc<clipboard::Clipboard>,
    #[cfg(windows)]
    drops: Drops,
    #[cfg(windows)]
    hotkey: Arc<hotkey::Hotkey>,
    #[cfg(windows)]
    integration: Arc<integration::Integrated>,
    #[cfg(windows)]
    jump_list: Arc<jump_list::JumpList>,
    #[cfg(windows)]
    language: Arc<language::Language>,
    #[cfg(windows)]
    menus: Arc<Menus>,
    #[cfg(windows)]
    notifier: Arc<notify::Notifier>,
    #[cfg(windows)]
    receiver: Arc<receive::Receiver>,
    #[cfg(windows)]
    removals: Arc<removal::Removals>,
    #[cfg(windows)]
    replacer: replace::Replacer,
    #[cfg(windows)]
    watch: watch::Watch,
    /// False in tests, which start nothing that reaches the desktop.
    #[cfg(windows)]
    real: bool,
}

/// Without windows: the global shortcut and notifications do nothing when they are used.
impl Default for Shell {
    fn default() -> Self {
        Self::with(Arc::new(NoDesktop))
    }
}

impl Shell {
    #[cfg(windows)]
    pub fn with(desktop: Arc<dyn Desktop>) -> Self {
        Self::at(desktop, desktop::Places::real())
    }

    #[cfg(not(windows))]
    pub fn with(_: Arc<dyn Desktop>) -> Self {
        Self {}
    }

    #[cfg(windows)]
    fn at(desktop: Arc<dyn Desktop>, places: desktop::Places) -> Self {
        let file = places.data.join("global-shortcut.txt");
        let language = Arc::<language::Language>::default();
        let received = places.data.join("received");
        let receiver = Arc::new(receive::Receiver::new(received, language.clone()));
        let replacer = replace::Replacer::new(&places.data);
        Self {
            asked: asked::Asked::default(),
            clipboard: Arc::default(),
            drops: Drops::new(receiver.clone(), language.clone()),
            hotkey: Arc::new(hotkey::Hotkey::new(file, desktop.clone())),
            integration: Arc::new(integration::Integrated::new(places.clone())),
            jump_list: Arc::new(jump_list::JumpList::new(&places.data)),
            language,
            menus: Arc::default(),
            real: places.real,
            notifier: Arc::new(notify::Notifier::new(places, desktop)),
            receiver,
            removals: Arc::default(),
            replacer,
            watch: watch::Watch::default(),
        }
    }

    /// For the application, which says when a window can accept drops.
    #[cfg(windows)]
    pub fn drops(&self) -> Drops {
        self.drops.clone()
    }
}

/// Puts Windows back to the state before GoodFiles: the default file manager, the start with
/// Windows, notifications and the jump list. For the uninstaller, while no copy runs. What
/// other applications have changed since then stays.
#[cfg(windows)]
pub fn undo_integration() -> gf_runtime::Result<()> {
    let places = desktop::Places::real();
    let integration = integration::Integrated::new(places.clone()).undo();
    let notifications = notify::remove(&places);
    jump_list::remove(&places.data);
    integration.and(notifications)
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
            clipboard::register(&self.clipboard, builder);
            details::register(builder, &self.asked, &self.replacer);
            drag::register(&self.drops, builder);
            eject::register(builder, &self.removals);
            explorer::register(builder);
            facts::register(builder, &self.asked);
            self.hotkey.register(builder);
            self.integration.register(builder);
            self.jump_list.register(builder);
            language::register(&self.language, builder);
            self.menus.commands(builder);
            network::register(builder, &self.removals);
            new_types::register(builder);
            self.notifier.register(builder);
            open::register(builder);
            permissions::register(builder, &self.asked);
            pick::register(builder);
            properties::register(builder);
            quick_access::register(builder);
            receive::register(&self.receiver, builder);
            share::register(builder);
            shortcut::register(builder, &self.replacer);
            versions::register(builder, &self.asked);
            volume_name::register(builder);
        }
    }

    #[cfg_attr(not(windows), expect(unused_variables))]
    fn start(&self, context: &Context) {
        #[cfg(windows)]
        {
            self.clipboard.start(context);
            let (language, receiver) = (self.language.clone(), self.receiver.clone());
            let replacer = self.replacer.clone();
            let kept = context.clone();
            // All of them read the disk.
            std::thread::spawn(move || {
                language.read(&kept);
                receiver.clean_up();
                replacer.recover();
            });
            self.watch.start(context.downgrade(), self.removals.clone());
            self.notifier.start(context);
            if self.real {
                self.hotkey.start(context);
                self.jump_list.start(context);
            }
        }
    }

    #[cfg_attr(not(windows), expect(unused_variables))]
    fn window_closed(&self, window: WindowId) {
        #[cfg(windows)]
        {
            self.asked.stop(window);
            self.drops.window_closed(window);
            self.menus.forget(window);
            self.receiver.window_closed(window);
        }
    }

    fn stop(&self) {
        #[cfg(windows)]
        {
            self.clipboard.stop();
            self.hotkey.stop();
            self.jump_list.stop();
            self.notifier.stop();
            self.menus.end();
            self.watch.stop();
            self.receiver.stop();
            self.removals.stop();
        }
    }
}
