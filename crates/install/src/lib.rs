//! The installed versions of the application, and the signed packages they come from. Used by
//! the launcher, the installer and the updater. See installer/README.md.

pub mod hex;
mod installation;
mod manifest;
mod package;
mod state;

#[cfg(test)]
mod tests;

pub use installation::{Installation, confirm_start, is_first_start};
pub use manifest::{ARCHITECTURE, Manifest, PackedFile, PublicKey, Release, Sha256};
pub use package::{PackageError, Progress, Source, WINDOW};
pub use state::{Attempt, Failure, State, Trial, version_of};

/// File name of the application, both of the launcher and of what it starts.
pub const PROGRAM: &str = if cfg!(windows) {
    "goodfiles.exe"
} else {
    "goodfiles"
};

/// First argument when the application starts the launcher to install an update: waits until
/// the application has closed.
pub const AFTER_EXIT: &str = "--after-exit";
