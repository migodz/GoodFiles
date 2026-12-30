//! Everything the installer and the uninstaller ask of Windows, with the rights of the current
//! user. Nothing here shows text: failures are values, and the interface words them.

#![cfg(windows)]

mod data;
mod dialog;
mod download;
mod entries;
mod install;
mod location;
mod path;
mod registration;
mod registry;
mod running;
mod self_removal;
mod shortcuts;
mod start;
mod trust;
mod turn;
mod uninstall;
mod version;
mod webview;
mod win;

pub use data::{DataError, UserData};
pub use dialog::choose_folder;
pub use download::{DownloadError, download};
pub use entries::Entries;
pub use install::{Install, InstallError, installed_size, installed_version};
pub use location::{Problem, check, default_folder, folder_for, is_installation, is_usable};
pub use registration::Registration;
pub use running::{CloseError, Program, close_application, end_helpers, running};
pub use self_removal::{Original, clear_copies, installation_of, run_copy};
pub use shortcuts::{Place, ShortcutError, Shortcuts};
pub use start::start;
pub use trust::is_signed_by;
pub use uninstall::{Integration, Removal, Uninstall, UninstallError};
pub use version::{MINIMUM_BUILD, MINIMUM_NAME, build, is_supported};
pub use webview::{BOOTSTRAPPER, RuntimeError, Step, install_runtime, runtime_version};
pub use win::only_system_libraries;

/// Also the name of the folders, the shortcuts and the entry in the list of installed programs.
pub const NAME: &str = "GoodFiles";

/// Windows groups the windows, the pinned icon and the notifications of the application by this
/// name. The application sets the same one for its process.
pub const APP_ID: &str = "GoodFiles.GoodFiles";

/// The uninstaller, in the folder of the installation.
pub const UNINSTALLER: &str = "uninstall.exe";

/// The uninstaller asks nothing and shows nothing.
pub const SILENT: &str = "--silent";

/// The application takes back what it has registered with Windows, and ends without a window.
pub const REMOVE_INTEGRATION: &str = "--remove-integration";
