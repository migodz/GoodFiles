//! Stored preferences. Every module declares its own settings on the interface side
//! (`settings` in its `index.ts`) and reads them by key; this contract only moves values.

use crate::contract;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

/// Keys are `<module>.<name>`; values are JSON. Unknown keys are kept, so an older version
/// does not lose what a newer one stored.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct SettingsMap {
    #[ts(type = "Record<string, unknown>")]
    pub values: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SettingsKeys {
    /// Keys to reset to their defaults. Empty resets everything.
    pub keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SettingsFile {
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SettingsChanged {
    #[ts(type = "Record<string, unknown>")]
    pub values: BTreeMap<String, serde_json::Value>,
    pub reset: Vec<String>,
}

contract! {
    commands {
        /// Only values that differ from their defaults are present.
        GetSettings = "settings.get" (crate::Empty) -> SettingsMap;
        SetSettings = "settings.set" (SettingsMap) -> crate::Empty;
        ResetSettings = "settings.reset" (SettingsKeys) -> crate::Empty;
        ExportSettings = "settings.export" (SettingsFile) -> crate::Empty;
        ImportSettings = "settings.import" (SettingsFile) -> SettingsMap;
    }
    events {
        SettingsChanged = "settings.changed";
    }
}
