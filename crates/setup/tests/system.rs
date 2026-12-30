//! Installs this program as the application, its helpers and the uninstaller, in folders and
//! registry keys that only these tests use.

// Clippy recognises tests by `#[test]`, which a program with its own `main` does not have.
#![allow(clippy::unwrap_used, clippy::panic)]

#[cfg(windows)]
mod windows_only;

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    return windows_only::main();
    #[cfg(not(windows))]
    std::process::ExitCode::SUCCESS
}
