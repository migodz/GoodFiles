//! Language, theme and accessibility settings of Windows.

use gf_contracts::app::{Accessibility, AppInfo, ResolvedTheme};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_ACTION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, PWSTR, w};

pub fn info() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        locale: language().unwrap_or_else(|| "en".to_owned()),
        theme: if prefers_dark() {
            ResolvedTheme::Dark
        } else {
            ResolvedTheme::Light
        },
        accessibility: Accessibility {
            reduce_motion: !parameter::<BOOL>(SPI_GETCLIENTAREAANIMATION, BOOL(1)).as_bool(),
            high_contrast: parameter(
                SPI_GETHIGHCONTRAST,
                HIGHCONTRASTW {
                    cbSize: size_of::<HIGHCONTRASTW>() as u32,
                    ..Default::default()
                },
            )
            .dwFlags
            .contains(HCF_HIGHCONTRASTON),
        },
    }
}

pub fn prefers_dark() -> bool {
    let mut light = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the buffer and its size describe `light`, and only a DWORD is accepted.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && light == 0
}

/// First language of the Windows display languages.
fn language() -> Option<String> {
    let mut count = 0;
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    // SAFETY: `length` is the size of the buffer; the result is a list of terminated strings.
    unsafe {
        GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut count,
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut length,
        )
    }
    .ok()?;
    let first = buffer.split(|&c| c == 0).next()?;
    (!first.is_empty()).then(|| String::from_utf16_lossy(first))
}

/// Reads a system parameter, or returns `value` unchanged.
fn parameter<T>(action: SYSTEM_PARAMETERS_INFO_ACTION, mut value: T) -> T {
    // SAFETY: callers pass the type that the action writes, with its size field set.
    let _ = unsafe {
        SystemParametersInfoW(
            action,
            size_of::<T>() as u32,
            Some((&raw mut value).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    value
}
