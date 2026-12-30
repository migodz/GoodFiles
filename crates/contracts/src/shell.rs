//! Windows integration: opening files, clipboard, drag and drop, context menu, properties,
//! devices, notifications, defaults.
//!
//! Nothing here creates, renames, moves or deletes files; that is `ops`. Two commands change
//! what is inside a file, at once and without undo: `shell.setFileDetails` and
//! `shell.setShortcut`.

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
    /// ISO images. Other files are burned through the menu of Windows.
    BurnImage,
    /// A terminal that starts in the folder.
    OpenTerminal,
    OpenTerminalAsAdministrator,
    FormatDrive,
    CheckDrive,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SystemActions {
    pub actions: Vec<SystemAction>,
    /// `shell.eject` applies: the only item is a removable drive, a mounted image or its file.
    pub can_eject: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ActionDone {
    /// The drive that `mount` created.
    pub drive: Option<String>,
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
    /// Opens these items unless another one is chosen.
    pub default: bool,
    pub recommended: bool,
    /// PNG as a data URL.
    pub icon: Option<String>,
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
    /// Changes with every new content, whichever application it comes from.
    pub version: u32,
    /// Empty when the clipboard holds no files.
    pub paths: Vec<String>,
    /// `move` after "cut"; those items are drawn faded.
    pub effect: TransferEffect,
    /// What else there is to paste when `paths` is empty.
    pub content: Option<ClipboardContent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ClipboardContent {
    /// Saved with `createFromClipboard`.
    Image,
    /// Saved with `createFromClipboard`.
    Text,
    /// Files without a path, such as mail attachments; see `shell.receiveFiles`.
    Files,
}

/// The files were pasted completely. After a move this empties the clipboard, so that they
/// cannot be pasted twice, and tells the application that filled it. That application is not
/// asked to delete anything, because `ops` has moved the files. Not called after a transfer that
/// was cancelled or left files behind.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct PasteFinished {
    /// `ClipboardFiles::version` of what was pasted. When the clipboard has changed since then,
    /// nothing happens.
    pub version: u32,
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
    /// Content without a path, such as a mail attachment or a picture of a web page. `paths` is
    /// empty; after `drop`, `shell.receiveFiles` fetches it.
    pub without_paths: bool,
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

/// Fetches files without a path into a temporary folder, from where the interface moves them to
/// the target with `ops`. What is left there is deleted by the host when the application ends.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct ReceiveFiles {
    /// Number chosen by the interface, unique in the window.
    pub receive: u32,
    pub from: ReceiveFrom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ReceiveFrom {
    /// `ClipboardFiles::version`. When the clipboard has changed since then, the command fails
    /// with `notFound`.
    Clipboard { version: u32 },
    /// The last drop on this window.
    Drop,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct StopReceive {
    pub receive: u32,
}

/// Progress of `shell.receiveFiles`, sent several times a second to the window that asked.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Received {
    pub receive: u32,
    pub done_bytes: f64,
    /// `null` when the source does not tell.
    pub total_bytes: Option<f64>,
    pub finished: bool,
    /// Set with `finished`: the files and folders that were fetched completely.
    pub paths: Vec<String>,
    /// Set with `finished` when something is missing; `cancelled` after `shell.stopReceive`.
    pub error: Option<ErrorInfo>,
}

/// Asks for a context menu.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct MenuParams {
    /// Empty asks for the menu of `folder` itself.
    pub items: Vec<ItemRef>,
    /// The folder that is open. `null` for items that come from several folders, such as search
    /// results; Windows then offers only what applies to all of them.
    pub folder: Option<String>,
}

/// Shows the complete menu of Windows.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ShowSystemMenu {
    /// As in `MenuParams`.
    pub items: Vec<ItemRef>,
    pub folder: Option<String>,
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
    pub checked: bool,
    /// A line separates it from the entry above. Never set for the first one.
    pub separated: bool,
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

/// Sent to the window that asked for the notification, or to another one when it has closed. The
/// window has come to the front.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct NotificationActivated {
    pub id: String,
}

/// The global shortcut was pressed. Sent to one window, which has come to the front; a new one
/// is opened when there is none.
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

/// Drive, or image file that is mounted.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EjectDrive {
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EjectResult {
    pub ejected: bool,
    /// What keeps the device in use. Can be empty although it was not ejected: Windows does
    /// not always know.
    pub blockers: Vec<BlockingApp>,
}

/// A drive is about to go, because of `shell.eject` or in Windows itself. Modules stop using it
/// before their listener returns: they close files, watches and running reads. The event is
/// never sent from the window thread, so listeners may wait up to a second for that. Transfers
/// go on; they keep the drive in use, and it is not ejected.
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
    /// PNG as a data URL.
    pub icon: Option<String>,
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
    /// Applies to the item itself, not only to what is inside.
    pub here: bool,
    /// Applies to the contents of the folder, or to some of them.
    pub contents: bool,
}

/// The levels of the Windows dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Rights {
    FullControl,
    Modify,
    ReadAndExecute,
    ListFolderContents,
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
    /// Name of the item. File history adds a time to the name in `path`, so a restored copy
    /// must be given this one.
    pub name: String,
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
    /// 0 to 5, anything else is an `invalidRequest`; 0 is no rating.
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
    /// At most 100. The interface sends more in several requests, which gives the progress and
    /// lets the person stop in between.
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
    /// Empty when it points at something that is not a file, such as a setting. Setting it to
    /// empty keeps the target as it is.
    pub target: String,
    pub arguments: String,
    pub start_in: String,
    pub comment: String,
    pub window: ShortcutWindow,
}

/// Changes the fields of `Shortcut`; the icon and everything else stay.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SetShortcut {
    pub item: ItemRef,
    pub shortcut: Shortcut,
}

/// What the properties show at once. A value is `null` when the items differ.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ItemFacts {
    /// Name of the type, in the language of Windows.
    pub type_name: Option<String>,
    pub created_ms: Option<TimestampMs>,
    pub modified_ms: Option<TimestampMs>,
    pub accessed_ms: Option<TimestampMs>,
    pub read_only: Option<bool>,
    pub hidden: Option<bool>,
}

/// Counts items with everything inside. Answered at once; `shell.measured` follows.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct StartMeasure {
    /// Number chosen by the interface, unique in the window.
    pub measure: u32,
    pub items: Vec<ItemRef>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct StopMeasure {
    pub measure: u32,
}

/// Items with everything inside, for the properties. Sent several times a second to the window
/// that asked. The size of folders in a list comes from `browse`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub measure: u32,
    pub files: f64,
    /// Without the items themselves.
    pub folders: f64,
    pub bytes: f64,
    /// Space on the disk. Less than `bytes` for compressed files and those only online.
    pub allocated_bytes: f64,
    /// Folders that could not be read; the sums are then too small.
    pub unreadable: u32,
    /// Nothing follows, also after `shell.stopMeasure`.
    pub finished: bool,
}

/// Area for the preview program of another application, in CSS pixels. Its window lies over the
/// page, so the interface moves it with the page and hides it below menus and dialogs, and while
/// the person drags the edge of the window or of a pane.
///
/// The program runs in a separate process. A request for another item is answered when the
/// contents are visible, so that the interface can replace its own view without a gap; one for
/// the item that is already shown only moves it. `cancelled` means that a later request has
/// taken its place.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PlacePreview {
    /// `null` closes the preview.
    pub item: Option<ItemRef>,
    pub x: f64,
    pub y: f64,
    /// 0 hides it for a moment and keeps it open; so does a `height` of 0.
    pub width: f64,
    pub height: f64,
    /// `true` moves the keyboard into the preview. `false` leaves it where it is, also when the
    /// program tries to take it at the start. A click on the contents moves it there as well.
    /// Esc and F6 bring it back to the page.
    pub focus: bool,
}

/// The preview program crashed or stopped responding after its contents were visible. Its area
/// is empty now.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PreviewEnded {
    pub item: ItemRef,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct GlobalShortcutState {
    pub shortcut: Option<String>,
    /// `false` when another application uses it.
    pub active: bool,
}

contract! {
    commands {
        /// Fails with `tooManyItems` when more than 15 programs would start; none does then.
        Open = "shell.open" (OpenItems) -> Empty;
        GetOpenWithApps = "shell.openWithApps" (ShellItems) -> OpenWithApps;
        /// Fails with `tooManyItems` when more than 15 windows would open.
        ShowInExplorer = "shell.showInExplorer" (ShellItems) -> Empty;
        ShowSystemProperties = "shell.systemProperties" (SystemProperties) -> Empty;
        /// The actions that apply to these items on this computer.
        GetSystemActions = "shell.systemActions" (ShellItems) -> SystemActions;
        /// Fails with `unsafePath` when an action with administrator rights cannot take the path of
        /// a batch file, and with `cancelled` when the person refuses the rights.
        PerformSystemAction = "shell.performAction" (PerformAction) -> ActionDone;
        SetClipboardFiles = "shell.setClipboard" (SetClipboard) -> Empty;
        SetClipboardText = "shell.setClipboardText" (ClipboardText) -> Empty;
        GetClipboardFiles = "shell.clipboard" (Empty) -> ClipboardFiles;
        /// Answered at once; `shell.received` follows.
        Receive = "shell.receiveFiles" (ReceiveFiles) -> Empty;
        StopReceiving = "shell.stopReceive" (StopReceive) -> Empty;
        FinishPaste = "shell.finishPaste" (PasteFinished) -> Empty;
        BeginItemDrag = "shell.beginDrag" (BeginDrag) -> DragEnded;
        SetDropTarget = "shell.setDropTarget" (DropTarget) -> Empty;
        /// This and the two below fail with `notResponding` when an extension crashes or hangs.
        GetMenu = "shell.menu" (MenuParams) -> ShellMenu;
        /// Answered when the command has closed its windows.
        InvokeMenu = "shell.invokeVerb" (InvokeVerb) -> Empty;
        /// Answered when the menu closes.
        ShowMenu = "shell.showSystemMenu" (ShowSystemMenu) -> SystemMenuClosed;
        Share = "shell.share" (ShellItems) -> Empty;
        GetIntegration = "shell.integration" (Empty) -> Integration;
        SetIntegration = "shell.setIntegration" (Integration) -> Integration;
        GetGlobalShortcut = "shell.globalShortcut" (Empty) -> GlobalShortcutState;
        /// Stored by the host. `alreadyExists` when another application uses this shortcut; the
        /// previous one stays.
        SetGlobalShortcut = "shell.setGlobalShortcut" (GlobalShortcut) -> Empty;
        Pick = "shell.pick" (PickParams) -> Picked;
        /// Does nothing while a GoodFiles window is in the foreground.
        Notify = "shell.notify" (Notification) -> Empty;
        /// Answers with the new drive, or `null` when the person cancelled.
        MapNetworkDrive = "shell.mapDrive" (MapDrive) -> Picked;
        DisconnectNetworkDrive = "shell.disconnectDrive" (DisconnectDrive) -> Empty;
        Eject = "shell.eject" (EjectDrive) -> EjectResult;
        /// Windows asks for administrator rights when the drive needs them.
        RenameDriveLabel = "shell.renameDrive" (RenameDrive) -> Empty;
        /// Folders pinned in File Explorer, to be taken over at the first start.
        GetQuickAccess = "shell.quickAccess" (Empty) -> ShellPaths;
        GetFacts = "shell.facts" (ShellItems) -> ItemFacts;
        /// Ends `shell.facts`, `shell.fileDetails`, `shell.permissions` and `shell.versions` of
        /// this window within 200 ms; they fail with `cancelled`. Call when the properties close
        /// before all of them are answered.
        StopReading = "shell.stopReading" (Empty) -> Empty;
        Measure = "shell.measure" (StartMeasure) -> Empty;
        StopMeasuring = "shell.stopMeasure" (StopMeasure) -> Empty;
        /// Fails with `unsupported` when no preview program is installed for the item or the file
        /// comes from the internet (zone 3 or 4 in `Zone.Identifier`), because a program could
        /// give away the person's credentials. Fails with `notResponding` when nothing is
        /// visible after 5 seconds or the program crashes. The interface then shows what it can
        /// read itself. What goes wrong later arrives as `shell.previewEnded`.
        PlacePreviewProgram = "shell.placePreview" (PlacePreview) -> Empty;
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
        Measured = "shell.measured";
        PreviewEnded = "shell.previewEnded";
        Received = "shell.received";
    }
}
