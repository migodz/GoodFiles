//! `goodfiles.exe` in the folder of the installation. See installer/README.md.

#![cfg_attr(windows, windows_subsystem = "windows")]

use gf_install::Installation;
use std::process::ExitCode;

fn main() -> ExitCode {
    let started = Installation::current()
        .ok_or_else(|| std::io::ErrorKind::NotFound.into())
        .and_then(|installation| {
            gf_launcher::start(
                &installation,
                std::env::args_os().skip(1),
                gf_launcher::Patience::default(),
            )
        });
    match started {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            show_error(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

/// Without the application there is only the message box of Windows.
#[cfg(windows)]
fn show_error(error: &str) {
    use windows::Win32::Globalization::GetUserDefaultUILanguage;
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::{HSTRING, w};

    const LANG_CHINESE: u16 = 0x04;
    // SAFETY: Takes nothing and returns a number, whose low ten bits are the language.
    let chinese = unsafe { GetUserDefaultUILanguage() } & 0x3ff == LANG_CHINESE;
    let text = if chinese {
        "GoodFiles 无法启动，部分程序文件缺失或损坏。\n请重新安装，设置与数据将保留。"
    } else {
        "GoodFiles can’t start because program files are missing or damaged.\nInstall it again. Your settings and data are kept."
    };
    // SAFETY: The texts live until the call returns.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(format!("{text}\n\n{error}")),
            w!("GoodFiles"),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
fn show_error(error: &str) {
    eprintln!("{error}");
}
