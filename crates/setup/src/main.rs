//! Installs GoodFiles, updates or repairs it, and removes it. See installer/README.md.

#![cfg_attr(windows, windows_subsystem = "windows")]
// The window exists only on Windows; elsewhere its rules are only tested.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod installer;
mod ui;

use std::ffi::OsString;
use std::process::ExitCode;

const FAILURE: u8 = 1;
const WRONG_ARGUMENTS: u8 = 2;

fn main() -> ExitCode {
    ExitCode::from(run(std::env::args_os().skip(1).collect()))
}

#[cfg(windows)]
fn run(mut args: Vec<OsString>) -> u8 {
    use gf_setup::system::{Original, installation_of, only_system_libraries, run_copy};
    use installer::Installer;
    use std::sync::Arc;
    use ui::arguments::Arguments;
    use ui::work::Work;

    ui::reached("main");
    if only_system_libraries().is_err() {
        return FAILURE;
    }

    // The same program without a package is the uninstaller. It lies in the installation, but
    // only a copy of it can remove everything there.
    let original = Original::take(&mut args);
    let Some(arguments) = Arguments::parse(args.iter().cloned()) else {
        return WRONG_ARGUMENTS;
    };
    #[cfg(any(debug_assertions, feature = "simulate"))]
    if arguments.test.render.is_some() {
        return match ui::render::run(&arguments) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                FAILURE
            }
        };
    }
    #[cfg(any(debug_assertions, feature = "simulate"))]
    if let Some(name) = &arguments.test.simulate {
        return match ui::simulate::Simulation::named(name) {
            Some(simulation) => show(Arc::new(simulation), &arguments),
            None => WRONG_ARGUMENTS,
        };
    }

    let program = std::env::current_exe().unwrap_or_default();
    let installer = match (original, installation_of(&program)) {
        (Some(original), _) => Installer::uninstaller(original),
        (None, Some(installation)) => match run_copy(&installation, args) {
            Ok(code) => return u8::try_from(code).unwrap_or(FAILURE),
            Err(error) => Installer::stuck(installation, &error),
        },
        _ => Installer::setup(),
    };
    fn show(work: Arc<dyn Work>, arguments: &Arguments) -> u8 {
        if arguments.silent {
            ui::silent::run(&*work, arguments)
        } else {
            ui::run(work, arguments).unwrap_or(FAILURE)
        }
    }
    show(Arc::new(installer), &arguments)
}

#[cfg(not(windows))]
fn run(_: Vec<OsString>) -> u8 {
    FAILURE
}
