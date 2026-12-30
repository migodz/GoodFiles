//! Windows integration: opening files, clipboard, drag and drop, context menu, defaults.

use crate::{Empty, ItemRef, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OpenItems {
    pub items: Vec<ItemRef>,
    /// Identifier from `shell.openWithApps`; the default application when absent.
    pub app: Option<String>,
    pub elevated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ShellItems {
    pub items: Vec<ItemRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OpenWithApp {
    pub id: String,
    pub name: String,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OpenWithApps {
    pub apps: Vec<OpenWithApp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TransferEffect {
    Copy,
    Move,
    Link,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SetClipboard {
    pub items: Vec<ItemRef>,
    pub effect: TransferEffect,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ClipboardFiles {
    /// Empty when the clipboard holds no files.
    pub paths: Vec<String>,
    pub effect: TransferEffect,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ClipboardText {
    pub text: String,
}

/// Starts a system drag with the pointer that is pressed now. Answered when it ends.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct BeginDrag {
    pub items: Vec<ItemRef>,
    pub allowed: Vec<TransferEffect>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DragEnded {
    /// `null` when the drag was cancelled.
    pub effect: Option<TransferEffect>,
}

/// Files dragged over the window. Coordinates are CSS pixels; the interface answers with
/// `shell.setDropTarget`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DragOver {
    pub phase: DragPhase,
    pub x: f64,
    pub y: f64,
    pub paths: Vec<String>,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DragPhase {
    Enter,
    Over,
    Leave,
    Drop,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DropTarget {
    /// `null` refuses the drop.
    pub effect: Option<TransferEffect>,
}

/// An entry added by other applications to the Windows context menu.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ShellVerb {
    pub id: u32,
    pub label: String,
    /// PNG as a data URL.
    pub icon: Option<String>,
    pub enabled: bool,
    pub children: Vec<ShellVerb>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ShellMenu {
    /// Valid until the next `shell.menu`.
    pub menu: u32,
    pub verbs: Vec<ShellVerb>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct InvokeVerb {
    pub menu: u32,
    pub verb: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Integration {
    pub default_file_manager: bool,
    pub start_with_windows: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PickKind {
    File,
    Folder,
    SaveFile,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PickParams {
    pub kind: PickKind,
    pub suggested_name: Option<String>,
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Picked {
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct GlobalShortcut {
    /// For example `Alt+Space`; `null` turns the shortcut off.
    pub shortcut: Option<String>,
}

contract! {
    commands {
        Open = "shell.open" (OpenItems) -> Empty;
        GetOpenWithApps = "shell.openWithApps" (ShellItems) -> OpenWithApps;
        ShowInExplorer = "shell.showInExplorer" (ShellItems) -> Empty;
        ShowSystemProperties = "shell.systemProperties" (ShellItems) -> Empty;
        SetClipboardFiles = "shell.setClipboard" (SetClipboard) -> Empty;
        SetClipboardText = "shell.setClipboardText" (ClipboardText) -> Empty;
        GetClipboardFiles = "shell.clipboard" (Empty) -> ClipboardFiles;
        BeginItemDrag = "shell.beginDrag" (BeginDrag) -> DragEnded;
        SetDropTarget = "shell.setDropTarget" (DropTarget) -> Empty;
        GetMenu = "shell.menu" (ShellItems) -> ShellMenu;
        InvokeMenu = "shell.invokeVerb" (InvokeVerb) -> Empty;
        Share = "shell.share" (ShellItems) -> Empty;
        GetIntegration = "shell.integration" (Empty) -> Integration;
        SetIntegration = "shell.setIntegration" (Integration) -> Integration;
        SetGlobalShortcut = "shell.setGlobalShortcut" (GlobalShortcut) -> Empty;
        Pick = "shell.pick" (PickParams) -> Picked;
    }
    events {
        DragOver = "shell.dragOver";
        ClipboardFiles = "shell.clipboardChanged";
    }
}
