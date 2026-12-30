//! Connects modules to each other and to the interface.
//!
//! A module implements [`Module`] and registers its commands. Everything else reaches it
//! through [`Context::call`] or through events, so modules compile, test and fail on their own.

mod cancel;
pub mod perf;
mod pool;
mod registry;
mod resource;

pub use cancel::CancelToken;
pub use pool::Pool;
pub use registry::{
    Builder, Context, Listings, Module, NativeWindow, Runtime, Sink, WeakContext, WindowId,
    WindowTask,
};
pub use resource::{Resource, ResourceRequest};

/// Contents of an event on its way to the interface.
pub use serde_json::Value as EventData;

pub type Result<T> = std::result::Result<T, gf_contracts::ErrorInfo>;

/// Folder for settings, indexes and caches. `GOODFILES_DATA` replaces it, so tests and
/// measurements never touch the data of an installed copy.
pub fn data_folder() -> std::path::PathBuf {
    if let Some(folder) = std::env::var_os("GOODFILES_DATA") {
        return folder.into();
    }
    std::env::var_os("LOCALAPPDATA")
        .map_or_else(std::env::temp_dir, Into::into)
        .join("GoodFiles")
}
