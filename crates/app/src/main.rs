//! GoodFiles. Starts the modules and shows the windows.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod environment;
#[cfg(windows)]
mod instance;
#[cfg(windows)]
mod outbox;
#[cfg(windows)]
mod prefs;
#[cfg(windows)]
mod reports;
#[cfg(windows)]
mod state;
#[cfg(windows)]
mod transfers;
#[cfg(windows)]
mod webview;
#[cfg(windows)]
mod window;

mod args;
mod colors;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    gf_runtime::perf::start_clock();
    match app::run(args::Args::from_env()) {
        Ok(code) => code,
        Err(error) => {
            window::show_error(None, window::Problem::Start, &error.to_string());
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() {
    let _ = (args::Args::from_env(), colors::background(true));
    eprintln!("GoodFiles runs on Windows only.");
    std::process::exit(1);
}
