//! Installs GoodFiles, updates or repairs it, and removes it. See installer/README.md.

#![cfg_attr(windows, windows_subsystem = "windows")]
// The window exists only on Windows; elsewhere its rules are only tested. And until `work` has
// the installation itself, a release build has nothing to begin with.
#![cfg_attr(not(all(windows, debug_assertions)), allow(dead_code))]

mod ui;

use std::process::ExitCode;
use std::sync::Arc;
use ui::arguments::Arguments;
use ui::work::Work;

const FAILURE: u8 = 1;
const WRONG_ARGUMENTS: u8 = 2;

fn main() -> ExitCode {
    let Some(arguments) = Arguments::parse(std::env::args_os().skip(1)) else {
        return ExitCode::from(WRONG_ARGUMENTS);
    };
    #[cfg(all(windows, debug_assertions))]
    if arguments.test.render.is_some() {
        return match ui::render::run(&arguments) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::from(FAILURE)
            }
        };
    }
    let Some(work) = work(&arguments) else {
        return ExitCode::from(FAILURE);
    };
    if arguments.silent {
        return ExitCode::from(ui::silent::run(&*work, &arguments));
    }
    show(work, &arguments)
}

#[cfg(windows)]
fn show(work: Arc<dyn Work>, arguments: &Arguments) -> ExitCode {
    ExitCode::from(ui::run(work, arguments).unwrap_or(FAILURE))
}

#[cfg(not(windows))]
fn show(_: Arc<dyn Work>, _: &Arguments) -> ExitCode {
    ExitCode::from(FAILURE)
}

/// The simulation of the tests. The installation itself takes this place.
#[cfg(debug_assertions)]
fn work(arguments: &Arguments) -> Option<Arc<dyn Work>> {
    let name = arguments.test.simulate.as_deref().unwrap_or("install");
    Some(Arc::new(ui::simulate::Simulation::named(name)?))
}

#[cfg(not(debug_assertions))]
fn work(_: &Arguments) -> Option<Arc<dyn Work>> {
    None
}
