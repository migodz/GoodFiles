use std::process::ExitCode;

mod contracts;
mod dataset;

const USAGE: &str = "\
usage:
  cargo run -p gf-devtools -- contracts [--check]
  cargo run -p gf-devtools --release -- dataset <folder> [--files-1k] [--files-100k] [--names-1m]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["contracts"] => contracts::run(false),
        ["contracts", "--check"] => contracts::run(true),
        ["dataset", folder, sets @ ..] => dataset::run(folder.as_ref(), sets),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
