//! What this crate needs from the application, and where it keeps things in Windows.

use gf_runtime::WindowId;
#[cfg(windows)]
use {
    crate::{native, registry::UserKeys},
    std::path::PathBuf,
};

/// The windows of the application.
pub trait Desktop: Send + Sync + 'static {
    /// Brings a window to the front and answers with its number: `window` while it is open,
    /// otherwise the one that was used last, or a new one when there is none. Events may
    /// follow at once, so they have to wait for the page of a window that is still opening.
    ///
    /// Called on threads without a window, right after the person has asked for it, so that
    /// Windows lets this process take the foreground. `None` when no window can be shown.
    fn show(&self, window: Option<WindowId>) -> Option<WindowId>;
}

/// An application without windows.
pub struct NoDesktop;

impl Desktop for NoDesktop {
    fn show(&self, _: Option<WindowId>) -> Option<WindowId> {
        None
    }
}

/// The program that Windows starts for GoodFiles: with Windows, for a folder, after a click on a
/// notification and from the taskbar. Everything that is written into Windows takes the path
/// from here. Once there is an installer, this has to be `goodfiles.exe` in the root of the
/// installation, which stays the same while updates replace the folder of the version.
#[cfg(windows)]
pub fn launcher() -> PathBuf {
    native::plain(&std::env::current_exe().unwrap_or_default())
}

/// Everything that outlives the process. The tests have places of their own.
#[cfg(windows)]
#[derive(Clone)]
pub struct Places {
    /// Folder for what this crate stores.
    pub data: PathBuf,
    pub keys: UserKeys,
    pub program: PathBuf,
    /// False in tests, which then change nothing that Windows shows.
    pub real: bool,
}

#[cfg(windows)]
impl Places {
    pub fn real() -> Self {
        Self {
            data: gf_runtime::data_folder(),
            keys: UserKeys::real(),
            program: launcher(),
            real: true,
        }
    }

    /// Command line that starts the application. A path cannot contain quotation marks.
    pub fn command(&self, arguments: &str) -> String {
        format!("\"{}\" {arguments}", self.program.display())
    }
}
