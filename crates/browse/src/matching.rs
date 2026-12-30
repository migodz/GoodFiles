//! How names match the text typed to filter a folder. The settings decide it for the search
//! module as well, which marks the parts of the names that match.

use crate::lock;
use gf_contracts::Empty;
use gf_contracts::settings::{GetSettings, SettingsChanged, SettingsMap};
use gf_matcher::{Options, Query};
use gf_runtime::Context;
use std::sync::Mutex;

const PINYIN: &str = "settings.matchPinyin";
const ALL_READINGS: &str = "settings.matchAllReadings";
const SOUNDS: &str = "settings.fuzzySounds";

/// The settings, read when they are needed for the first time. Locked while they are read, so
/// that what was read before a change does not replace what follows it.
#[derive(Default)]
pub struct Matching(Mutex<Option<Options>>);

impl Matching {
    pub fn options(&self, context: &Context) -> Options {
        // Without the settings module, as in most tests, the defaults count.
        let read = || context.call::<GetSettings>(Empty {}).unwrap_or_default();
        let mut options = lock(&self.0);
        options
            .get_or_insert_with(|| self::options(&read()))
            .clone()
    }

    /// Nothing when the text lets every name through.
    pub fn query(&self, context: &Context, text: &str) -> Option<Query> {
        if text.is_empty() {
            return None;
        }
        let query = Query::with(text, &self.options(context));
        (!query.is_empty()).then_some(query)
    }

    /// Whether other names can match from now on.
    pub fn changed(&self, changed: &SettingsChanged) -> bool {
        let mut keys = changed.values.keys().chain(&changed.reset);
        let concerned = keys.any(|key| [PINYIN, ALL_READINGS, SOUNDS].contains(&key.as_str()));
        concerned && lock(&self.0).take().is_some()
    }
}

/// Values that make no sense count as missing.
fn options(settings: &SettingsMap) -> Options {
    let usual = Options::default();
    let value = |key: &str| settings.values.get(key);
    let switch = |key, usual| value(key).and_then(|v| v.as_bool()).unwrap_or(usual);
    let sounds = value(SOUNDS).and_then(|value| value.as_array());
    Options {
        pinyin: switch(PINYIN, usual.pinyin),
        all_readings: switch(ALL_READINGS, usual.all_readings),
        sounds: sounds.map_or(usual.sounds, |sounds| {
            let sounds = sounds.iter().filter_map(|sound| sound.as_str());
            sounds.map(str::to_owned).collect()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_that_make_no_sense_count_as_missing() {
        let with = |values: &[(&str, serde_json::Value)]| {
            let values = values
                .iter()
                .map(|(key, value)| ((*key).into(), value.clone()));
            options(&SettingsMap {
                values: values.collect(),
            })
        };
        let usual = Options::default();
        assert_eq!(with(&[]), usual);
        let odd = [
            (PINYIN, 1.into()),
            (ALL_READINGS, "no".into()),
            (SOUNDS, true.into()),
        ];
        assert_eq!(with(&odd), usual);
        let sounds = serde_json::json!(["n/l", 7]);
        let found = with(&[
            (PINYIN, false.into()),
            (ALL_READINGS, false.into()),
            (SOUNDS, sounds),
        ]);
        let expected = Options {
            pinyin: false,
            all_readings: false,
            sounds: vec!["n/l".into()],
        };
        assert_eq!(found, expected);
    }
}
