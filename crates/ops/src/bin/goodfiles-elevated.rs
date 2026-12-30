//! Works on files with administrator rights for one operation of GoodFiles, which starts it.
//! See `elevated` in the library.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    gf_ops::run_helper()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("GoodFiles runs on Windows only.");
    std::process::exit(1);
}
