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
            show_error(&error);
            ExitCode::FAILURE
        }
    }
}

/// Without the application there is only the message box of Windows.
#[cfg(windows)]
fn show_error(error: &std::io::Error) {
    use windows::Win32::Globalization::GetUserDefaultUILanguage;
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::{HSTRING, w};

    const LANG_CHINESE: u16 = 0x04;
    // SAFETY: Takes nothing and returns a number, whose low ten bits are the language.
    let chinese = unsafe { GetUserDefaultUILanguage() } & 0x3ff == LANG_CHINESE;
    let code = error.raw_os_error().unwrap_or_default();
    let text = match (gf_launcher::is_damaged(error), chinese) {
        (true, true) => {
            "GoodFiles 无法启动，程序文件缺失或损坏。\n请重新安装 GoodFiles，设置与数据将保留。".to_owned()
        }
        (true, false) => {
            "GoodFiles can’t start because program files are missing or damaged.\nReinstall GoodFiles. Your settings and data will be kept.".to_owned()
        }
        (false, true) => format!(
            "GoodFiles 无法启动，程序可能被 Windows 或安全软件阻止。\n请检查安全软件的设置，然后重试。\n\n错误代码：{code}"
        ),
        (false, false) => format!(
            "GoodFiles can’t start. Windows or security software may have blocked it.\nCheck the settings of your security software, then try again.\n\nError code: {code}"
        ),
    };
    // SAFETY: The texts live until the call returns.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("GoodFiles"),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
fn show_error(error: &std::io::Error) {
    eprintln!("{error}");
}
