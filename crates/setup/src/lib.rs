//! Installs and removes the application. See installer/README.md.

pub mod system;

/// The application is gone, but not all of its data. See `Problem::exit_code` for the others.
pub const EXIT_DATA: u8 = 18;
