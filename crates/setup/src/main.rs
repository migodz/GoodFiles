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
    use gf_install::Installation;
    use gf_setup::system::{Original, UNINSTALLER, run_copy};
    use installer::Installer;
    use std::sync::Arc;
    use ui::arguments::Arguments;
    use ui::work::Work;

    // The same program without a package is the uninstaller. It lies in the installation, but
    // only a copy of it can remove everything there.
    let original = Original::take(&mut args);
    let Some(arguments) = Arguments::parse(args.iter().cloned()) else {
        return WRONG_ARGUMENTS;
    };
    #[cfg(debug_assertions)]
    if arguments.test.render.is_some() {
        return match ui::render::run(&arguments) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{error}");
                FAILURE
            }
        };
    }
    #[cfg(debug_assertions)]
    if let Some(name) = &arguments.test.simulate {
        return match ui::simulate::Simulation::named(name) {
            Some(simulation) => show(Arc::new(simulation), &arguments),
            None => WRONG_ARGUMENTS,
        };
    }

    let installer = match (original, std::env::current_exe()) {
        (Some(original), _) => Installer::uninstaller(original),
        (None, Ok(program)) if program.ends_with(UNINSTALLER) => {
            let folder = program.parent().unwrap_or(&program);
            let installation = Installation::at(folder);
            match run_copy(&installation, args) {
                Ok(code) => return u8::try_from(code).unwrap_or(FAILURE),
                Err(error) => Installer::stuck(installation, &error),
            }
        }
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
