//! `goodfiles-worker.exe`. Started by the application, see `gf_worker`; not for use by hand.

#![cfg_attr(windows, windows_subsystem = "windows")]

use gf_worker::Profile;

fn main() -> std::process::ExitCode {
    gf_worker::run(|profile, services| match profile {
        // Modules register their functions here.
        Profile::Files => gf_media::register_isolated(services),
        Profile::Extensions => {}
    })
}
