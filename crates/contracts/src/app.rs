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
    /// Folder shown in the only tab; the home page when absent.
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

/// Another process asked for a folder to be shown (default file manager, second launch). Sent
/// to a window that is already open; a new one gets it from `app.start`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OpenRequested {
    pub path: String,
    /// Items to select inside the folder.
    pub select: Vec<String>,
    /// `true` opens a further tab and shows it. `false` shows the folder in the current tab,
    /// because the window has appeared for this folder and has nothing else to show; when the
    /// person has opened something there in the meantime, a further tab is right as well.
    pub new_tab: bool,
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

/// What a page shows when it loads: in a new window, and again after WebView2 had to restart.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct WindowStart {
    /// What to restore: the last `app.saveSession` of this window when its page loads again,
    /// that of the previous run in the first windows of a new one, or a tab that was moved here.
    /// Whether the previous run is restored is a setting that the host has applied already.
    /// `null` when there is nothing.
    #[ts(type = "unknown")]
    pub session: Option<serde_json::Value>,
    /// A folder to show: in a further tab after the session, or in the only tab without one.
    /// The start page appears only when both are `null`. Not repeated when the page loads again.
    pub open: Option<OpenRequested>,
    /// Later changes arrive as `app.windowStateChanged`.
    pub state: WindowStateChanged,
}

/// Tabs and places as the interface describes them. The host stores this together with the
/// position of the window and does not look inside.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct WindowSession {
    #[ts(type = "unknown")]
    pub session: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OpenWindows {
    /// The one used last comes first.
    pub windows: Vec<OpenWindowInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OpenWindowInfo {
    pub id: u32,
    /// Title of its page.
    pub title: String,
    /// The window that asks.
    pub current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct MoveTab {
    /// As in a session; the host does not look inside.
    #[ts(type = "unknown")]
    pub tab: serde_json::Value,
    pub to: TabTarget,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TabTarget {
    /// The tab arrives in `app.start` as the session `{ "tabs": [tab] }`. A session must
    /// therefore be an object with the list `tabs`, the tabs in their order.
    NewWindow,
    Window {
        id: u32,
    },
    /// Where a dragged tab was dropped: the GoodFiles window under the pointer, or else a new
    /// window at that place. Over the window that asks, nothing moves and the answer is
    /// `cancelled`.
    Pointer,
}

/// A tab from another window. It arrives after the window has come to the front.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TabReceived {
    #[ts(type = "unknown")]
    pub tab: serde_json::Value,
    /// CSS pixels, when it was dropped with the pointer.
    pub at: Option<Point>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// Where the interface draws the button that maximises the window, in CSS pixels. Windows shows
/// its layouts only over a real window, so the host lays an invisible one over the button. The
/// button gets no pointer events after that: it is drawn from `app.maximizeButtonChanged`, and
/// the host carries out the click. It stays reachable by keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct MaximizeButton {
    pub x: f64,
    pub y: f64,
    /// 0 while the button is not shown or something covers it, such as a dialog.
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MaximizeButtonState {
    pub hovered: bool,
    pub pressed: bool,
}

/// The person closes the last window while file operations have not finished, including paused
/// ones and those that wait for a decision. The window stays until `app.closeAnyway`;
/// when the person keeps it open, nothing needs to be called. Closing it again sends this again.
///
/// Not sent when Windows shuts down, when there are other windows, or when the page has not
/// loaded or does not respond. The operations then go on without a window.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct CloseRequested {
    /// Operations that have not finished.
    pub operations: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum UnfinishedOperations {
    /// They go on without a window, whatever `settings.runInBackground` says. The application
    /// ends after them when it is not to wait in the background.
    Continue,
    /// All of them are cancelled first. What has been copied completely stays.
    Stop,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct CloseWithOperations {
    pub operations: UnfinishedOperations,
}

/// Reports about crashes. They are written whenever the application ends unexpectedly, stay on
/// this computer and are never sent. A report has the time, the versions of GoodFiles and
/// Windows, the kind of failure and where in the program it happened; never the name, path or
/// contents of a file. At most 10 are kept, each for 30 days; the host deletes the others.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ErrorReports {
    pub count: u32,
    /// Where they are, to be opened like any other folder. It may not exist while `count` is 0.
    pub folder: String,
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
        /// Asked once by every page that loads, after it has subscribed to events. Requests to
        /// one window, such as a moved tab, a folder to open, the global shortcut or a
        /// notification, wait until this is answered.
        GetStart = "app.start" (Empty) -> WindowStart;
        /// Call when tabs, places or views change. What arrives in quick succession is stored
        /// once.
        SaveSession = "app.saveSession" (WindowSession) -> Empty;
        GetWindows = "app.windows" (Empty) -> OpenWindows;
        /// Once this is answered, the tab belongs to the other window and is closed here. After
        /// an error it stays: `notFound` when that window has been closed, `unavailable` when it
        /// cannot take a tab or no window could be opened, and `cancelled` as described at
        /// `TabTarget::Pointer`.
        MoveTabTo = "app.moveTab" (MoveTab) -> Empty;
        SetMaximizeButton = "app.setMaximizeButton" (MaximizeButton) -> Empty;
        GetUpdateStatus = "app.updateStatus" (Empty) -> UpdateStatus;
        CheckForUpdate = "app.checkForUpdate" (Empty) -> UpdateStatus;
        InstallUpdate = "app.installUpdate" (Empty) -> Empty;
        CloseAnyway = "app.closeAnyway" (CloseWithOperations) -> Empty;
        GetErrorReports = "app.errorReports" (Empty) -> ErrorReports;
        /// Deletes all of them. Part of clearing the whole history.
        ClearErrorReports = "app.clearErrorReports" (Empty) -> Empty;
        RecordPerf = "app.recordPerf" (PerfMarks) -> Empty;
    }
    events {
        WindowStateChanged = "app.windowStateChanged";
        EnvironmentChanged = "app.environmentChanged";
        OpenRequested = "app.openRequested";
        TabReceived = "app.tabReceived";
        MaximizeButtonState = "app.maximizeButtonChanged";
        CloseRequested = "app.closeRequested";
        UpdateStatus = "app.updateStatusChanged";
    }
}
