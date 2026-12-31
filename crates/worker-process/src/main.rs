//! `goodfiles-worker.exe`. Started by the application, see `gf_worker`; not for use by hand.

#![cfg_attr(windows, windows_subsystem = "windows")]

use gf_worker::{Profile, Services};

fn main() -> std::process::ExitCode {
    gf_worker::run(|profile, services| match profile {
        // Modules register their functions here.
        Profile::Files => gf_media::register_isolated(services),
        Profile::Extensions => extensions(services),
    })
}

#[cfg(windows)]
fn extensions(services: &mut Services) {
    gf_shell::serve_menus(services);
}

/// Other systems only build this program.
#[cfg(not(windows))]
fn extensions(_: &mut Services) {}
