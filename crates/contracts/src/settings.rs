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
    /// Keys to reset to their defaults. Empty resets everything, also how long history is kept,
    /// so that older records are deleted. The interface therefore names the keys.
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

/// Settings that are never in an exported file and are ignored in one that is imported: what the
/// user allowed AI and other applications to do, whether error reports are sent, and how long
/// history is kept. An old file must not bring back a permission that has ended since, because
/// contents or reports would then be sent without a question; nor may it delete reports or
/// records, as turning reports off and shortening the history do.
pub const NOT_IN_FILES: [&str; 8] = [
    "ai.enabled",
    "ai.model",
    "ai.readNames",
    "ai.readContents",
    "ai.readImages",
    "mcp.enabled",
    "settings.historyDays",
    "settings.sendErrorReports",
];

contract! {
    commands {
        /// Only values that differ from their defaults are present.
        GetSettings = "settings.get" (crate::Empty) -> SettingsMap;
        SetSettings = "settings.set" (SettingsMap) -> crate::Empty;
        ResetSettings = "settings.reset" (SettingsKeys) -> crate::Empty;
        /// Leaves out [`NOT_IN_FILES`].
        ExportSettings = "settings.export" (SettingsFile) -> crate::Empty;
        /// Values of the file replace those stored; settings that it does not have stay. Ignores
        /// [`NOT_IN_FILES`]: they are never stored, not even for a moment, and neither the answer
        /// nor `settings.changed` has them. Answers with what it stored from the file. That is not
        /// the state of all settings, and one that is absent need not have its default.
        ImportSettings = "settings.import" (SettingsFile) -> SettingsMap;
    }
    events {
        SettingsChanged = "settings.changed";
    }
}
