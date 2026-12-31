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
    /// Items that already are in `target` get a new name beside the original.
    Copy {
        items: Vec<ItemRef>,
        target: String,
        options: TransferOptions,
    },
    Move {
        items: Vec<ItemRef>,
        target: String,
        options: TransferOptions,
    },
    /// Creates folders and moves or renames items in any combination, as one step that is
    /// undone as a whole. For plans that sort files into folders.
    ///
    /// All moves take effect together: every item is meant as it is before the operation, so
    /// two items can exchange their names, and an item can leave a folder that is moved too.
    Arrange {
        /// Folders to create first, each after the folder that contains it.
        folders: Vec<String>,
        moves: Vec<Relocation>,
        options: TransferOptions,
    },
    Rename {
        changes: Vec<RenameChange>,
    },
    /// Items that cannot go to the recycle bin stay where they are and fail with
    /// `noRecycleBin`; only `deletePermanently` removes them.
    Recycle {
        items: Vec<ItemRef>,
    },
    DeletePermanently {
        items: Vec<ItemRef>,
    },
    CreateFolder {
        parent: String,
        name: String,
        /// Moved into the new folder.
        items: Vec<ItemRef>,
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
        /// Paths inside the archive, with `/` between folders. Empty means everything.
        entries: Vec<String>,
        /// Each archive gets a folder of its own in `target`, named after it.
        own_folder: bool,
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
    /// Reads two folders with everything inside, without changing them. The differences
    /// arrive as `ops.differences`.
    Compare {
        left: String,
        right: String,
        /// Reads files of equal size to their end. Without it, size and date decide.
        contents: bool,
    },
    /// Copies the chosen differences to the other folder. A replaced file is kept for undo;
    /// nothing is deleted. A change fails with `changed` when a side is no longer as it was
    /// compared, and with `alreadyExists` when a file would take the place of a folder or a
    /// folder that of a file.
    Synchronise {
        left: String,
        right: String,
        changes: Vec<SyncChange>,
        verify: bool,
    },
    /// Puts items of the recycle bin back where they were.
    Restore {
        /// `RecycledItem::id`.
        items: Vec<String>,
    },
    /// Deletes items of the recycle bin for good.
    Purge {
        /// `RecycledItem::id`. An empty list is invalid, so that a mistake cannot delete
        /// everything.
        items: Vec<String>,
    },
    /// Deletes everything in the recycle bin for good.
    EmptyRecycleBin,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TransferOptions {
    /// Reads every copied file again and compares it with the original, before it replaces
    /// anything. A copy that differs is removed and fails with `verificationFailed`.
    pub verify: bool,
    /// Decides conflicts in advance, within the limits of `ResolveConflicts::rest`. `null`
    /// asks.
    pub on_conflict: Option<Resolution>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Relocation {
    pub item: ItemRef,
    /// New path, including the name.
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SyncChange {
    /// As it was received. A folder stands for everything inside.
    pub difference: Difference,
    /// The side that is changed.
    pub to: Side,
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
        /// Name of the application, so that it can be shown after its access was removed.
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
pub enum OperationStep {
    Do,
    Undo,
    Redo,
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
    /// Whether this makes the change, or undoes or repeats an earlier one.
    pub step: OperationStep,
    pub state: OperationState,
    pub done_items: u32,
    pub total_items: u32,
    pub done_bytes: f64,
    pub total_bytes: f64,
    pub bytes_per_second: f64,
    pub remaining_ms: Option<f64>,
    pub current: Option<String>,
    /// Undecided ones, at most 100; more follow when these are decided.
    pub conflicts: Vec<Conflict>,
    pub failed_items: u32,
    /// The first 100 of them; `ops.failures` returns all.
    pub failures: Vec<ErrorInfo>,
    pub can_undo: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OperationKind {
    Copy,
    Move,
    Arrange,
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
    Compare,
    Synchronise,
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
    /// Decides all other conflicts of the operation, also those still to come. A folder is
    /// never replaced this way, only by a decision of its own:
    ///
    /// - two folders are united, unless this is `skip` or `keepBoth`;
    /// - a file and a folder with the same name are still asked about, unless this is `skip`
    ///   or `keepBoth`.
    pub rest: Option<Resolution>,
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
///
/// Everything in one event happened at once: `from` and `removed` are paths before it, `to`
/// and `created` are paths after it. Two items that exchange their names are two entries of
/// `moved`. What depends on an earlier change comes in a later event.
///
/// The contents of a folder are not listed when all of it was copied, moved, restored or
/// deleted. They are when it was merged into a folder that was there, and when only a part of
/// it is done, for example after a failure or `ops.cancel`: then each item that has arrived or
/// is gone is listed. Once the source folder is deleted, it is in `removed` after a merge.
/// Otherwise it is in `moved`, to the folder that the operation made for it, and what is in
/// that folder already stays as it is.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ItemsChanged {
    pub task: TaskId,
    /// When the operation last began to work, not when it was put in the queue: undoing, redoing
    /// and trying again each begin anew. When a target is neither in `removed` nor a source in
    /// the same event, nothing was there. So what the user wrote about that path since then is
    /// meant for the item that arrived there.
    pub started_ms: TimestampMs,
    /// The folder that the user chose in `Copy`, `Move` or `Extract`, or that `CreateFolder`
    /// made for the items. `null` for other operations, for those of an assistant, and when one
    /// is undone or redone.
    pub destination: Option<String>,
    /// New and copied items.
    pub created: Vec<String>,
    /// Renamed or moved, also to another drive.
    pub moved: Vec<PathChange>,
    /// Items that are back after they were deleted: restored from the recycle bin, or by undoing
    /// or redoing an operation, also folders that this creates again. From where they were
    /// deleted, and to where they are now. They are not in `created`.
    pub restored: Vec<RestoredItem>,
    /// Deleted or recycled, but not what is deleted from the recycle bin: another item can have
    /// its former path. An item that `created`, `moved` or `restored` has replaced is here as
    /// well, with the path that both have, and all that was written about it until now belongs
    /// to it. When it goes long before the other arrives, as a folder that is replaced from
    /// another drive, an event of its own says so at once.
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PathChange {
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RestoredItem {
    pub from: String,
    pub to: String,
    /// Tells apart several items that were deleted at the same path. `null` for a folder that
    /// is created again.
    pub deleted_ms: Option<TimestampMs>,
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
pub struct RecycledQuery {
    /// At most 200 are returned.
    pub limit: u32,
    /// `RecycledItems::next` of the previous answer. `null` starts with the most recently
    /// deleted item.
    pub after: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecycledItems {
    pub items: Vec<RecycledItem>,
    /// Where the next page begins, also when items are deleted or restored in the meantime.
    /// `null` at the end.
    pub next: Option<String>,
    /// Number and size of everything in the recycle bin.
    pub total_items: u32,
    pub total_bytes: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DifferenceKind {
    OnlyLeft,
    OnlyRight,
    NewerLeft,
    NewerRight,
    /// The contents differ and the dates are the same, or one side is a folder and the other
    /// a file.
    Different,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Difference {
    /// Below both folders. When a folder is on one side only, its contents are not listed.
    pub path: String,
    pub kind: DifferenceKind,
    pub left: Option<FileFacts>,
    pub right: Option<FileFacts>,
}

/// Results of a `Compare` operation, sent in groups while it runs.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Differences {
    pub task: TaskId,
    pub items: Vec<Difference>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ProtectedFolder {
    pub path: String,
}

/// Contents of a folder that needs administrator rights.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ProtectedEntries {
    pub entries: Vec<ProtectedEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProtectedEntry {
    /// UTF-16 as stored, also when it is not valid Unicode.
    pub name: Vec<u16>,
    /// `null` for folders.
    pub size: Option<f64>,
    pub modified_ms: TimestampMs,
    pub created_ms: TimestampMs,
    /// `FILE_ATTRIBUTE_*` of Windows.
    pub attributes: u32,
    /// `IO_REPARSE_TAG_*` of Windows, which tells links from files in the cloud. 0 for
    /// ordinary items.
    pub reparse_tag: u32,
}

/// Results of a `Checksum` operation, sent in groups while it runs.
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
#[serde(rename_all = "camelCase")]
pub struct JournalQuery {
    pub limit: u32,
    /// Only changes that AI and MCP clients made.
    pub automated_only: bool,
    /// Return entries older than this one.
    pub before: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct JournalEntryParams {
    /// `JournalEntry::id`.
    pub entry: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct JournalChangesQuery {
    /// `JournalEntry::id`.
    pub entry: String,
    /// Number of changes to pass over.
    pub offset: u32,
    /// At most 200 are returned.
    pub limit: u32,
}

/// What an entry of the journal did, item by item.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct JournalChanges {
    pub changes: Vec<JournalChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct JournalChange {
    /// `null` when the operation created the item.
    pub before: Option<String>,
    /// `null` when the operation removed the item.
    pub after: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FailuresQuery {
    pub task: TaskId,
    /// Number of failures to pass over.
    pub offset: u32,
    /// At most 200 are returned.
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Failures {
    pub items: Vec<ErrorInfo>,
}

contract! {
    commands {
        /// Returns at once; progress arrives as `ops.statusChanged`.
        Start = "ops.start" (StartOperation) -> TaskParams;
        Pause = "ops.pause" (TaskParams) -> Empty;
        Resume = "ops.resume" (TaskParams) -> Empty;
        Cancel = "ops.cancel" (TaskParams) -> Empty;
        GetFailures = "ops.failures" (FailuresQuery) -> Failures;
        /// Tries the failed items of a `partial` or `failed` operation again.
        RetryFailed = "ops.retryFailed" (TaskParams) -> Empty;
        /// Like `ops.retryFailed`, with administrator rights for this one attempt. Windows asks
        /// the user first; fails with `cancelled` when the user declines.
        RetryElevated = "ops.retryElevated" (TaskParams) -> Empty;
        Resolve = "ops.resolve" (ResolveConflicts) -> Empty;
        ListOperations = "ops.list" (Empty) -> OperationList;
        GetSpeedLimit = "ops.speedLimit" (Empty) -> SpeedLimit;
        SetSpeedLimit = "ops.setSpeedLimit" (SpeedLimit) -> Empty;
        /// For the `inUse` error. Empty when Windows cannot tell.
        FindBlockers = "ops.blockers" (BlockersParams) -> Blockers;
        CheckNames = "ops.checkRename" (CheckRename) -> RenameProblems;
        /// Undoes the latest change that can still be undone. When one of its files was changed
        /// since, nothing is undone and the operation fails with `changed`; that change is
        /// passed over from then on, so that earlier ones can be reached.
        Undo = "ops.undo" (Empty) -> TaskParams;
        /// Undoes one entry of the journal, such as a change made by AI or an MCP client, and
        /// leaves later ones in place. Fails with `superseded` when a later change concerns the
        /// same files.
        UndoEntry = "ops.undoEntry" (JournalEntryParams) -> TaskParams;
        Redo = "ops.redo" (Empty) -> TaskParams;
        /// Most recently deleted first.
        GetRecycled = "ops.recycled" (RecycledQuery) -> RecycledItems;
        /// Reads a folder once with administrator rights. Windows asks the user first; fails
        /// with `cancelled` when the user declines. Always fails with `accessDenied` while the
        /// setting `settings.protectedFolders` is `never`, whoever calls. For `browse`, which
        /// shows the folder like any other.
        ReadProtected = "ops.readProtected" (ProtectedFolder) -> ProtectedEntries;
        GetJournal = "ops.journal" (JournalQuery) -> Journal;
        GetJournalChanges = "ops.journalChanges" (JournalChangesQuery) -> JournalChanges;
        ClearJournal = "ops.clearJournal" (Empty) -> Empty;
    }
    events {
        OperationStatus = "ops.statusChanged";
        ItemsChanged = "ops.itemsChanged";
        Checksums = "ops.checksums";
        Differences = "ops.differences";
    }
}
