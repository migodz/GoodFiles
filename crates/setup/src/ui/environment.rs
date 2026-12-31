//! Language, colours and motion as the person has set them in Windows.

use super::messages::Language;
use super::theme::{self, Color, SystemColors, Theme, rgb};
use std::time::Duration;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
    COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor, SYS_COLOR_INDEX,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SPI_GETKEYBOARDCUES,
    SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, w};

pub fn language() -> Language {
    const CHINESE: u16 = 0x04;
    // SAFETY: takes nothing and returns a number, whose low ten bits are the language.
    match unsafe { GetUserDefaultUILanguage() } & 0x3ff {
        CHINESE => Language::Chinese,
        _ => Language::English,
    }
}

pub fn theme() -> Theme {
    let contrast = parameter(
        SPI_GETHIGHCONTRAST,
        HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        },
    );
    if contrast.dwFlags.contains(HCF_HIGHCONTRASTON) {
        high_contrast()
    } else {
        theme::theme(prefers_dark())
    }
}

pub fn high_contrast() -> Theme {
    theme::high_contrast(SystemColors {
        window: system_color(COLOR_WINDOW),
        text: system_color(COLOR_WINDOWTEXT),
        button: system_color(COLOR_BTNFACE),
        button_text: system_color(COLOR_BTNTEXT),
        highlight: system_color(COLOR_HIGHLIGHT),
        highlight_text: system_color(COLOR_HIGHLIGHTTEXT),
        disabled: system_color(COLOR_GRAYTEXT),
    })
}

fn system_color(index: SYS_COLOR_INDEX) -> Color {
    // SAFETY: takes a number and returns one, with red in the lowest byte.
    let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
    rgb(u32::from_be_bytes([0, r, g, b]))
}

pub fn reduces_motion() -> bool {
    !parameter(SPI_GETCLIENTAREAANIMATION, BOOL(1)).as_bool()
}

/// The person wants to see always which letters press the controls.
pub fn always_shows_keys() -> bool {
    parameter(SPI_GETKEYBOARDCUES, BOOL(0)).as_bool()
}

/// Since the start of this process.
pub fn running_for() -> Duration {
    let number =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let (mut start, mut a, mut b, mut c) = Default::default();
    // SAFETY: the values live until the calls return.
    let now = unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), &mut start, &mut a, &mut b, &mut c);
        GetSystemTimePreciseAsFileTime()
    };
    // In units of 100 nanoseconds.
    Duration::from_nanos(
        number(now)
            .saturating_sub(number(start))
            .saturating_mul(100),
    )
}

fn prefers_dark() -> bool {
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
