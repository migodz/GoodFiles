//! Changes to files: copy, move, rename, delete, undo.
//!
//! Every change goes through this module, whoever asked for it, so that conflicts, progress,
//! elevation and undo work the same way everywhere. Changes requested by AI or MCP carry
//! their origin and only run from a plan the user approved.

use crate::{Empty, ErrorInfo, FileKind, ItemRef, Secret, TaskId, TimestampMs, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Operation {
    Copy {
        items: Vec<ItemRef>,
        target: String,
    },
    Move {
        items: Vec<ItemRef>,
        target: String,
    },
    Rename {
        changes: Vec<RenameChange>,
    },
    Recycle {
        items: Vec<ItemRef>,
    },
    DeletePermanently {
        items: Vec<ItemRef>,
    },
    CreateFolder {
        parent: String,
        name: String,
    },
    CreateFile {
        parent: String,
        name: String,
        template: Option<String>,
    },
    /// Saves the picture or text of the clipboard as a file.
    CreateFromClipboard {
        parent: String,
        /// Without extension, which follows from the content. `null` chooses a name.
        name: Option<String>,
    },
    CreateShortcut {
        items: Vec<ItemRef>,
        target: String,
    },
    Compress {
        items: Vec<ItemRef>,
        /// Its extension chooses the format.
        archive: String,
        level: CompressionLevel,
        /// For formats that can be encrypted.
        password: Option<Secret>,
    },
    Extract {
        archives: Vec<ItemRef>,
        target: String,
        /// Fails with `passwordRequired` when it is missing or wrong.
        password: Option<Secret>,
    },
    SetAttributes {
        items: Vec<ItemRef>,
        /// `null` leaves an attribute as it is.
        read_only: Option<bool>,
        hidden: Option<bool>,
        /// Also everything inside the folders among the items.
        recursive: bool,
    },
    /// Reads files without changing them. The result arrives as `ops.checksums`.
    Checksum {
        items: Vec<ItemRef>,
        algorithm: ChecksumAlgorithm,
    },
    /// Puts items of the recycle bin back where they were.
    Restore {
        /// `RecycledItem::id`.
        items: Vec<String>,
    },
    /// Deletes items of the recycle bin for good.
    Purge {
        /// `RecycledItem::id`. Empty means everything.
        items: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CompressionLevel {
    Store,
    Fast,
    Normal,
    Best,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ChecksumAlgorithm {
    Md5,
    Sha1,
    Sha256,
    Sha512,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RenameChange {
    pub item: ItemRef,
    pub new_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Origin {
    User,
    /// Applying a plan the user approved.
    Ai {
        plan: String,
    },
    Mcp {
        client: String,
        plan: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct StartOperation {
    pub operation: Operation,
    pub origin: Origin,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct TaskParams {
    pub task: TaskId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OperationState {
    Queued,
    Preparing,
    Running,
    Paused,
    /// Waiting for `ops.resolve`.
    NeedsDecision,
    Verifying,
    Done,
    /// Finished, but some items failed; see `failures`.
    Partial,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OperationStatus {
    pub task: TaskId,
    pub operation: OperationSummary,
    pub state: OperationState,
    pub done_items: u32,
    pub total_items: u32,
    pub done_bytes: f64,
    pub total_bytes: f64,
    pub bytes_per_second: f64,
    pub remaining_ms: Option<f64>,
    pub current: Option<String>,
    pub conflicts: Vec<Conflict>,
    pub failures: Vec<ErrorInfo>,
    pub can_undo: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OperationKind {
    Copy,
    Move,
    Rename,
    Recycle,
    DeletePermanently,
    Create,
    Compress,
    Extract,
    Restore,
    Purge,
    SetAttributes,
    Checksum,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OperationSummary {
    pub kind: OperationKind,
    pub origin: Origin,
    pub source: Option<String>,
    pub target: Option<String>,
    /// Name of the first item, for labels such as "3 items including …".
    pub sample: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileFacts {
    pub path: String,
    pub kind: FileKind,
    /// `null` for folders.
    pub size: Option<f64>,
    pub modified_ms: TimestampMs,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub id: u32,
    pub incoming: FileFacts,
    pub existing: FileFacts,
    /// Both files have the same content.
    pub identical: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Resolution {
    /// Two folders: unites their contents, and conflicts inside are asked about in turn.
    Merge,
    Replace,
    KeepBoth,
    /// Replaces only when the incoming file is newer, otherwise skips it.
    KeepNewer,
    Skip,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ResolveConflicts {
    pub task: TaskId,
    pub decisions: Vec<ConflictDecision>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct ConflictDecision {
    pub conflict: u32,
    pub resolution: Resolution,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OperationList {
    pub items: Vec<OperationStatus>,
}

/// Items that a running operation has finished with. Sent in groups while it runs, so that
/// open folders, tags, notes and favourites can follow without reading the disk again.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ItemsChanged {
    pub task: TaskId,
    pub created: Vec<String>,
    /// Renamed or moved, also to another drive. Contents of a moved folder are not listed.
    pub moved: Vec<PathChange>,
    /// Deleted or recycled.
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PathChange {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecycledItem {
    /// Identifies the item in the recycle bin.
    pub id: String,
    pub name: String,
    pub original_path: String,
    pub kind: FileKind,
    pub size: Option<f64>,
    pub deleted_ms: TimestampMs,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RecycledItems {
    pub items: Vec<RecycledItem>,
}

/// Results of a finished `Checksum` operation.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Checksums {
    pub task: TaskId,
    pub algorithm: ChecksumAlgorithm,
    pub items: Vec<FileChecksum>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FileChecksum {
    pub path: String,
    /// Lower case hexadecimal digits.
    pub value: String,
}

/// One limit for all transfers together, kept until it is changed.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SpeedLimit {
    /// `null` means no limit.
    pub bytes_per_second: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct BlockersParams {
    pub paths: Vec<String>,
}

/// Applications that have at least one of the paths open.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Blockers {
    pub apps: Vec<BlockingApp>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BlockingApp {
    pub name: String,
    pub process_id: u32,
}

/// Checks new names without changing anything.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CheckRename {
    pub changes: Vec<RenameChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RenameProblems {
    /// Same order as the request; `null` where the name is valid.
    pub problems: Vec<Option<ErrorInfo>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    pub id: String,
    pub at_ms: TimestampMs,
    pub operation: OperationSummary,
    pub items: u32,
    pub undone: bool,
    pub can_undo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Journal {
    pub entries: Vec<JournalEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct JournalQuery {
    pub limit: u32,
    /// Return entries older than this one.
    pub before: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct JournalEntryParams {
    /// `JournalEntry::id`.
    pub entry: String,
}

contract! {
    commands {
        /// Returns at once; progress arrives as `ops.statusChanged`.
        Start = "ops.start" (StartOperation) -> TaskParams;
        Pause = "ops.pause" (TaskParams) -> Empty;
        Resume = "ops.resume" (TaskParams) -> Empty;
        Cancel = "ops.cancel" (TaskParams) -> Empty;
        /// Tries the failed items of a `partial` or `failed` operation again.
        RetryFailed = "ops.retryFailed" (TaskParams) -> Empty;
        Resolve = "ops.resolve" (ResolveConflicts) -> Empty;
        ListOperations = "ops.list" (Empty) -> OperationList;
        GetSpeedLimit = "ops.speedLimit" (Empty) -> SpeedLimit;
        SetSpeedLimit = "ops.setSpeedLimit" (SpeedLimit) -> Empty;
        /// For the `inUse` error. Empty when Windows cannot tell.
        FindBlockers = "ops.blockers" (BlockersParams) -> Blockers;
        CheckNames = "ops.checkRename" (CheckRename) -> RenameProblems;
        Undo = "ops.undo" (Empty) -> TaskParams;
        /// Undoes one entry of the journal, such as a change made by AI or an MCP client, and
        /// leaves later ones in place.
        UndoEntry = "ops.undoEntry" (JournalEntryParams) -> TaskParams;
        Redo = "ops.redo" (Empty) -> TaskParams;
        GetRecycled = "ops.recycled" (Empty) -> RecycledItems;
        GetJournal = "ops.journal" (JournalQuery) -> Journal;
        ClearJournal = "ops.clearJournal" (Empty) -> Empty;
    }
    events {
        OperationStatus = "ops.statusChanged";
        ItemsChanged = "ops.itemsChanged";
        Checksums = "ops.checksums";
    }
}
