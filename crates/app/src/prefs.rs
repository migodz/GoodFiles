//! Settings that the host itself follows. The interface declares them; names and defaults are
//! registered in docs/architecture/modules.md.

use gf_contracts::Empty;
use gf_contracts::settings::GetSettings;
use gf_runtime::Context;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefs {
    /// Start with the home page instead of the tabs of the last run.
    pub start_home: bool,
    /// Stay ready when the last window closes.
    pub background: bool,
    /// Folders that other applications open get a window instead of a tab.
    pub folders_in_windows: bool,
    /// Theme of the windows; `None` follows Windows.
    pub dark: Option<bool>,
    /// Language of what the host says itself; `None` follows Windows.
    pub chinese: Option<bool>,
}

impl Prefs {
    /// Reads the file of the settings; call on a worker thread.
    pub fn read(context: &Context) -> Self {
        let stored = context.call::<GetSettings>(Empty {});
        Self::of(&stored.map(|stored| stored.values).unwrap_or_default())
    }

    fn of(values: &BTreeMap<String, Value>) -> Self {
        let is = |key: &str, value: Value| values.get(key) == Some(&value);
        let choice = |key: &str, yes: &str, no: &str| match values.get(key)?.as_str()? {
            value if value == yes => Some(true),
            value if value == no => Some(false),
            _ => None,
        };
        Self {
            start_home: is("settings.startWith", "home".into()),
            background: !is("settings.runInBackground", false.into()),
            folders_in_windows: is("settings.openFoldersIn", "window".into()),
            dark: choice("settings.theme", "dark", "light"),
            chinese: choice("settings.language", "zh-CN", "en"),
        }
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self::of(&BTreeMap::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_that_differ_from_the_defaults_count() {
        let expected = Prefs {
            start_home: false,
            background: true,
            folders_in_windows: false,
            dark: None,
            chinese: None,
        };
        assert_eq!(Prefs::default(), expected);
        let values = [
            ("settings.startWith", "home".into()),
            ("settings.runInBackground", false.into()),
            ("settings.openFoldersIn", "window".into()),
            ("settings.theme", "light".into()),
            ("settings.language", "zh-CN".into()),
        ];
        let changed = Prefs {
            start_home: true,
            background: false,
            folders_in_windows: true,
            dark: Some(false),
            chinese: Some(true),
        };
        assert_eq!(
            Prefs::of(&values.map(|(k, v)| (k.to_owned(), v)).into()),
            changed
        );
        // A value of the wrong kind is like none.
        let broken = [
            ("settings.runInBackground", "no".into()),
            ("settings.theme", "system".into()),
            ("settings.language", 1.into()),
        ];
        assert_eq!(
            Prefs::of(&broken.map(|(k, v)| (k.to_owned(), v)).into()),
            expected
        );
    }
}
