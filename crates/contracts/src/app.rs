//! Application lifecycle and windows.

use crate::{Empty, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    /// Resolved interface language, a BCP 47 tag.
    pub locale: String,
    pub theme: ResolvedTheme,
    pub accessibility: Accessibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ResolvedTheme {
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Accessibility {
    pub reduce_motion: bool,
    pub high_contrast: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum WindowAction {
    Minimize,
    ToggleMaximize,
    ToggleFullscreen,
    Close,
    /// The interface has painted its first frame; the host shows the window.
    Ready,
    BeginDrag,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct WindowActionParams {
    pub action: WindowAction,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OpenWindowParams {
    /// Folder shown in the first tab; the home page when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WindowStateChanged {
    pub maximized: bool,
    pub fullscreen: bool,
    pub focused: bool,
}

/// The system theme, language or accessibility settings changed.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EnvironmentChanged {
    pub info: AppInfo,
}

/// Another process asked for a folder to be shown (default file manager, second launch).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OpenRequested {
    pub path: String,
    /// Items to select inside the folder.
    pub select: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum UpdateStatus {
    Idle,
    Checking,
    Latest,
    Downloading { version: String, percent: u8 },
    Ready { version: String },
    Failed,
}

/// Timing marks recorded by the interface; see docs/architecture/performance.md.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PerfMark {
    pub name: String,
    /// Milliseconds since the process started.
    pub at_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub duration_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PerfMarks {
    pub marks: Vec<PerfMark>,
}

contract! {
    commands {
        GetInfo = "app.getInfo" (Empty) -> AppInfo;
        PerformWindowAction = "app.windowAction" (WindowActionParams) -> Empty;
        OpenWindow = "app.openWindow" (OpenWindowParams) -> Empty;
        GetUpdateStatus = "app.updateStatus" (Empty) -> UpdateStatus;
        CheckForUpdate = "app.checkForUpdate" (Empty) -> UpdateStatus;
        InstallUpdate = "app.installUpdate" (Empty) -> Empty;
        RecordPerf = "app.recordPerf" (PerfMarks) -> Empty;
    }
    events {
        WindowStateChanged = "app.windowStateChanged";
        EnvironmentChanged = "app.environmentChanged";
        OpenRequested = "app.openRequested";
        UpdateStatus = "app.updateStatusChanged";
    }
}
