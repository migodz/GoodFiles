//! Menus of the shell with an extension that misbehaves on request. Runs this program again as
//! the separate process.
//!
//! The extension has a file type of its own. It is registered for the current user, so the
//! tests run only on computers that are thrown away, and on Wine.

// Clippy recognises tests by `#[test]`, which a program with its own `main` does not have.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
#[path = "menus/extension.rs"]
mod extension;

#[cfg(windows)]
#[path = "menus/check.rs"]
mod check;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    // The separate process gets the name of its profile.
    if std::env::args().nth(1).as_deref() == Some("extensions") {
        return gf_worker::run(|_, services| {
            extension::offer();
            if check::on_wine() {
                gf_shell::serve_menus_through(services, extension::alone);
            } else {
                gf_shell::serve_menus(services);
            }
        });
    }
    check::all();
    std::process::ExitCode::SUCCESS
}
