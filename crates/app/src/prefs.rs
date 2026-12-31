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
}

impl Prefs {
    /// Reads the file of the settings; call on a worker thread.
    pub fn read(context: &Context) -> Self {
        let stored = context.call::<GetSettings>(Empty {});
        Self::of(&stored.map(|stored| stored.values).unwrap_or_default())
    }

    fn of(values: &BTreeMap<String, Value>) -> Self {
        let is = |key: &str, value: Value| values.get(key) == Some(&value);
        Self {
            start_home: is("settings.startWith", "home".into()),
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
        let expected = Prefs { start_home: false };
        assert_eq!(Prefs::default(), expected);
        let values = [("settings.startWith", "home".into())];
        let changed = Prefs { start_home: true };
        assert_eq!(
            Prefs::of(&values.map(|(k, v)| (k.to_owned(), v)).into()),
            changed
        );
        // A value of the wrong kind is like none.
        let broken = [("settings.startWith".to_owned(), Value::from(1))];
        assert_eq!(Prefs::of(&broken.into()), expected);
    }
}
