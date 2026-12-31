//! Language of the few texts that Windows shows for GoodFiles, such as beside the pointer.

use gf_contracts::Empty;
use gf_contracts::settings::{GetSettings, SettingsChanged};
use gf_runtime::{Builder, Context};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Default)]
pub struct Language {
    chinese: AtomicBool,
}

pub fn register(language: &Arc<Language>, builder: &mut Builder) {
    let language = language.clone();
    builder.on::<SettingsChanged>(move |context, _| language.read(context));
}

impl Language {
    /// Reads the settings, which can wait for the disk.
    pub fn read(&self, context: &Context) {
        self.chinese.store(chinese(context), Ordering::Relaxed);
    }

    pub fn choose(&self, chinese: &'static str, english: &'static str) -> &'static str {
        if self.chinese.load(Ordering::Relaxed) {
            chinese
        } else {
            english
        }
    }
}

/// Whether the interface is in Chinese. Reads the settings, which can wait for the disk.
pub fn chinese(context: &Context) -> bool {
    let stored = context.call::<GetSettings>(Empty {});
    let chosen = stored.ok().and_then(|mut stored| {
        let value = stored.values.remove("settings.language")?;
        Some(value.as_str()?.to_owned())
    });
    is_chinese(chosen.as_deref())
}

fn is_chinese(chosen: Option<&str>) -> bool {
    match chosen {
        Some("zh-CN") => true,
        Some("en") => false,
        // The lower ten bits are the language, the others the region.
        // SAFETY: a plain call.
        _ => (unsafe { GetUserDefaultUILanguage() } & 0x3FF) == 0x04,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_goes_before_the_language_of_windows() {
        assert!(is_chinese(Some("zh-CN")));
        assert!(!is_chinese(Some("en")));
        assert_eq!(is_chinese(Some("system")), is_chinese(None));
    }
}
