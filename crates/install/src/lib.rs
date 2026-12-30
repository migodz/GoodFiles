//! The installed versions of the application, and the signed packages they come from. Used by
//! the launcher, the installer and the updater. See installer/README.md.

mod installation;
mod state;

#[cfg(test)]
mod tests;

pub use installation::{Installation, confirm_start, is_first_start};
pub use state::{Attempt, Failure, State, Trial};

/// File name of the application, both of the launcher and of what it starts.
pub const PROGRAM: &str = if cfg!(windows) {
    "goodfiles.exe"
} else {
    "goodfiles"
};
