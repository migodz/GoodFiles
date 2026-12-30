//! Windows integration: opening files, clipboard, drag and drop, context menu, properties,
//! devices, notifications, defaults.
//!
//! Nothing here renames, moves or deletes files; that is `ops`.

use crate::ops::BlockingApp;
use crate::{Empty, ErrorInfo, ItemRef, TimestampMs, contract};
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
pub struct ShellItem {
    pub item: ItemRef,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ShellPath {
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ShellPaths {
    pub paths: Vec<String>,
}

/// What Windows or an installed application does with items, in its own window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SystemAction {
    /// Lets the person choose an application, also as the default for this type.
    ChooseApp,
    RunAsAdministrator,
    RunAsOtherUser,
    Print,
    SetAsWallpaper,
    InstallFont,
    PinToStart,
    PinToTaskbar,
    /// ISO and VHD images. `shell.eject` takes them out again.
    Mount,
    BurnImage,
    /// A terminal that starts in the folder.
    OpenTerminal,
    OpenTerminalAsAdministrator,
    FormatDrive,
    CheckDrive,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SystemActions {
    pub actions: Vec<SystemAction>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PerformAction {
    pub action: SystemAction,
    pub items: Vec<ItemRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SystemPage {
    General,
    /// The only place where permissions can be changed.
    Security,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SystemProperties {
    pub items: Vec<ItemRef>,
    pub page: SystemPage,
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
    /// `move` after "cut"; those items are drawn faded.
    pub effect: TransferEffect,
    /// Something that `createFromClipboard` can save as a file.
    pub content: Option<ClipboardContent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ClipboardContent {
    Image,
    Text,
}

/// Tells the application that filled the clipboard what became of its files, and empties the
/// clipboard after a move, so that the files cannot be pasted twice.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct PasteFinished {
    pub effect: TransferEffect,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ClipboardText {
    pub text: String,
}

/// Starts a system drag with the pointer button that is pressed now. Answered when it ends.
/// GoodFiles windows get `shell.dragOver` for it like for any other drag.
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
#[serde(rename_all = "camelCase")]
pub struct DragOver {
    pub phase: DragPhase,
    pub x: f64,
    pub y: f64,
    /// Sent with `enter` and `drop`, empty in between: there can be many.
    pub paths: Vec<String>,
    /// What the source permits.
    pub allowed: Vec<TransferEffect>,
    /// Content without a file, such as a mail attachment or a picture of a web page. With
    /// `drop`, `paths` are copies in a temporary folder, to be moved to the target.
    pub temporary: bool,
    /// Dragged with the right button: the interface asks what to do after the drop.
    pub right_button: bool,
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
    /// Name of the target. Windows writes it beside the pointer, as in "Copy to Documents".
    pub name: Option<String>,
}

/// Asks for a context menu.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct MenuParams {
    /// The folder that is open.
    pub folder: String,
    /// Items in it. Empty asks for the menu of the folder itself.
    pub items: Vec<ItemRef>,
}

/// Shows the complete menu of Windows.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ShowSystemMenu {
    pub folder: String,
    pub items: Vec<ItemRef>,
    /// CSS pixels.
    pub x: f64,
    pub y: f64,
}

/// A command that the person chose in the menu of Windows and that GoodFiles carries out
/// itself, with its own progress and undo. Everything else has been done already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MenuCommand {
    Open,
    Cut,
    Copy,
    Paste,
    PasteShortcut,
    CreateShortcut,
    Delete,
    Rename,
    Properties,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct SystemMenuClosed {
    pub command: Option<MenuCommand>,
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

/// Text of a notification, written by the interface in its language.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Notification {
    /// Comes back in `shell.notificationActivated`. A later one with the same id replaces it.
    pub id: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct NotificationActivated {
    pub id: String,
}

/// The global shortcut was pressed. The window has come to the front.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct GlobalShortcutPressed {}

/// The dialog of Windows. It also asks for the user name and the password.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct MapDrive {
    /// Shared folder to suggest, such as `\\server\share`.
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DisconnectDrive {
    pub path: String,
    /// Also while files are open. Without it, the answer is then `inUse`.
    pub force: bool,
}

/// Ejecting a device, or taking out a mounted image.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EjectResult {
    pub ejected: bool,
    /// What keeps the device in use. Can be empty although it was not ejected: Windows does
    /// not always know.
    pub blockers: Vec<BlockingApp>,
}

/// A drive is about to go, because of `shell.eject` or in Windows itself. Modules stop using it
/// before their listener returns: they close files, watches and running reads.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DriveRemoval {
    /// Root of the drive, such as `E:\`.
    pub path: String,
    pub phase: RemovalPhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RemovalPhase {
    Requested,
    /// The drive stays and may be used again.
    Failed,
    Removed,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RenameDrive {
    pub path: String,
    pub label: String,
}

/// A document type that an application has registered for "New".
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct NewFileType {
    /// With the dot.
    pub extension: String,
    /// Name of the type, in the language of Windows.
    pub label: String,
    /// For `createFile`; `null` creates an empty file.
    pub template: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct NewFileTypes {
    pub types: Vec<NewFileType>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Permissions {
    pub owner: Option<String>,
    pub entries: Vec<PermissionEntry>,
    /// The current user may change them, on `SystemPage::Security`.
    pub can_change: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PermissionEntry {
    /// User or group. The identifier when Windows knows no name for it.
    pub name: String,
    pub allow: bool,
    pub rights: Rights,
    pub inherited: bool,
}

/// The levels of the Windows dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Rights {
    FullControl,
    Modify,
    ReadAndExecute,
    Read,
    Write,
    /// Any other combination.
    Special,
}

/// An earlier state of a file or folder, kept by Windows.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    /// Can be opened, and copied with `ops`, like any other path. It cannot be changed.
    pub path: String,
    pub taken_ms: TimestampMs,
    pub modified_ms: TimestampMs,
    /// `null` for folders.
    pub size: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Versions {
    /// Newest first. States that are equal to a newer one are left out.
    pub versions: Vec<Version>,
}

/// Information inside a file that can be edited. Texts are empty when there is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "field", content = "value", rename_all = "camelCase")]
pub enum FileDetail {
    Title(String),
    Subject(String),
    Authors(Vec<String>),
    Keywords(Vec<String>),
    Comments(String),
    Copyright(String),
    /// 0 to 5; 0 is no rating.
    Rating(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DetailField {
    Title,
    Subject,
    Authors,
    Keywords,
    Comments,
    Copyright,
    Rating,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FileDetails {
    /// Only what can be edited in every item. Empty when nothing can.
    pub details: Vec<FileDetail>,
    /// Fields in which the items differ; `details` has the value of the first one.
    pub mixed: Vec<DetailField>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SetFileDetails {
    pub items: Vec<ItemRef>,
    /// Fields that are left out stay as they are.
    pub details: Vec<FileDetail>,
}

/// Each item is changed completely or not at all.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DetailFailures {
    pub failures: Vec<ErrorInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ShortcutWindow {
    Normal,
    Minimized,
    Maximized,
}

/// Contents of a `.lnk` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Shortcut {
    /// Empty when it points at something that is not a file, such as a setting.
    pub target: String,
    pub arguments: String,
    pub start_in: String,
    pub comment: String,
    pub window: ShortcutWindow,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SetShortcut {
    pub item: ItemRef,
    pub shortcut: Shortcut,
}

contract! {
    commands {
        Open = "shell.open" (OpenItems) -> Empty;
        GetOpenWithApps = "shell.openWithApps" (ShellItems) -> OpenWithApps;
        ShowInExplorer = "shell.showInExplorer" (ShellItems) -> Empty;
        ShowSystemProperties = "shell.systemProperties" (SystemProperties) -> Empty;
        /// The actions that apply to these items on this computer.
        GetSystemActions = "shell.systemActions" (ShellItems) -> SystemActions;
        PerformSystemAction = "shell.performAction" (PerformAction) -> Empty;
        SetClipboardFiles = "shell.setClipboard" (SetClipboard) -> Empty;
        SetClipboardText = "shell.setClipboardText" (ClipboardText) -> Empty;
        GetClipboardFiles = "shell.clipboard" (Empty) -> ClipboardFiles;
        FinishPaste = "shell.finishPaste" (PasteFinished) -> Empty;
        BeginItemDrag = "shell.beginDrag" (BeginDrag) -> DragEnded;
        SetDropTarget = "shell.setDropTarget" (DropTarget) -> Empty;
        GetMenu = "shell.menu" (MenuParams) -> ShellMenu;
        InvokeMenu = "shell.invokeVerb" (InvokeVerb) -> Empty;
        /// Answered when the menu closes.
        ShowMenu = "shell.showSystemMenu" (ShowSystemMenu) -> SystemMenuClosed;
        Share = "shell.share" (ShellItems) -> Empty;
        GetIntegration = "shell.integration" (Empty) -> Integration;
        SetIntegration = "shell.setIntegration" (Integration) -> Integration;
        /// `alreadyExists` when another application uses this shortcut; the previous one stays.
        SetGlobalShortcut = "shell.setGlobalShortcut" (GlobalShortcut) -> Empty;
        Pick = "shell.pick" (PickParams) -> Picked;
        /// Does nothing while a GoodFiles window is in the foreground.
        Notify = "shell.notify" (Notification) -> Empty;
        /// Answers with the new drive, or `null` when the person cancelled.
        MapNetworkDrive = "shell.mapDrive" (MapDrive) -> Picked;
        DisconnectNetworkDrive = "shell.disconnectDrive" (DisconnectDrive) -> Empty;
        Eject = "shell.eject" (ShellPath) -> EjectResult;
        /// Windows asks for administrator rights when the drive needs them.
        RenameDriveLabel = "shell.renameDrive" (RenameDrive) -> Empty;
        /// Folders pinned in File Explorer, to be taken over at the first start.
        GetQuickAccess = "shell.quickAccess" (Empty) -> ShellPaths;
        GetNewFileTypes = "shell.newFileTypes" (Empty) -> NewFileTypes;
        GetPermissions = "shell.permissions" (ShellItem) -> Permissions;
        GetVersions = "shell.versions" (ShellItem) -> Versions;
        GetFileDetails = "shell.fileDetails" (ShellItems) -> FileDetails;
        SetDetails = "shell.setFileDetails" (SetFileDetails) -> DetailFailures;
        GetShortcut = "shell.shortcut" (ShellItem) -> Shortcut;
        ChangeShortcut = "shell.setShortcut" (SetShortcut) -> Empty;
    }
    events {
        DragOver = "shell.dragOver";
        ClipboardFiles = "shell.clipboardChanged";
        NotificationActivated = "shell.notificationActivated";
        GlobalShortcutPressed = "shell.globalShortcutPressed";
        DriveRemoval = "shell.driveRemoval";
    }
}
