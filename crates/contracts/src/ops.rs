//! Changes to files: copy, move, rename, delete, undo.
//!
//! Every change goes through this module, whoever asked for it, so that conflicts, progress,
//! elevation and undo work the same way everywhere. Changes requested by AI or MCP carry
//! their origin and only run from a plan the user approved.

use crate::browse::ChineseCollation;
use crate::{Empty, ErrorInfo, FileKind, ItemRef, Secret, TaskId, TimestampMs, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Contents are deleted for good only in these cases, each of which the user has to have agreed to:
///
/// - `DeletePermanently`, `Purge` and `EmptyRecycleBin`;
/// - `ConflictDecision` with `replace` or `keepNewer`, for a file whose `replaced_is_kept` is
///   `false`;
/// - `ResolveConflicts::replace_for_good` and `SyncChange::replace_for_good`, for files that the
///   recycle bin does not take.
///
/// Nothing else does, in particular not `on_conflict`, undoing, redoing, or an attempt at failed
/// items that goes beyond what was agreed to. What the recycle bin does not take stays where it is
/// and fails with `noRecycleBin`.
///
/// The recycle bin itself has a limit. When something new goes there, Windows removes the oldest
/// items for good to make room, and nobody is asked. That is why "kept" and "can be undone" hold
/// only as long as the item is in the bin. An operation never causes it for what it is about:
///
/// - Items that one operation recycles, or replaces, count together. Those with which the limit
///   would be exceeded count as too big, so that an operation never pushes out what it has put
///   there itself.
/// - Restoring and undoing take all the items they need out of a bin before they put anything into
///   the same bin. What is not restored in the end, as after `ops.cancel`, a failure or a decision
///   to skip, goes back and stays in the bin.
///
/// A file that is replaced stays until the new one is complete. A folder that is replaced goes to
/// the recycle bin before the new one arrives from another drive. A move to another drive
/// deletes a file only after its copy is complete and has the name at the target, and only while
/// the file is as it was when it was copied.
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
    /// Never replaces anything and never asks: fails with `alreadyExists` when a name is taken.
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
    /// Fails with `alreadyExists` when the name is taken, and then leaves the items alone.
    CreateFolder {
        parent: String,
        name: String,
        /// Put into the new folder. Creating it is undone together with this.
        items: Vec<ItemRef>,
        /// Copies the items instead of moving them.
        copy: bool,
    },
    /// Fails with `alreadyExists` when the name is taken.
    CreateFile {
        parent: String,
        name: String,
        template: Option<String>,
    },
    /// Saves the picture or text of the clipboard as a file, which gets a number when its name is
    /// taken.
    CreateFromClipboard {
        parent: String,
        /// Without extension, which follows from the content. `null` chooses a name.
        name: Option<String>,
    },
    /// A shortcut gets a number when its name is taken.
    CreateShortcut {
        items: Vec<ItemRef>,
        target: String,
    },
    /// Never replaces a file and never asks: when the name is taken, the archive gets the next
    /// free one, such as `name (2).zip`. `ops.itemsChanged` tells which.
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
        /// Each archive gets a new folder in `target`, named after it. When that name is taken,
        /// it is the next free one, such as `name (2)`, whatever `on_conflict` says.
        own_folder: bool,
        /// As in `TransferOptions`, for what is placed in `target`.
        on_conflict: Option<Resolution>,
        /// When it is missing or wrong, nothing of that archive is written, also if some of it is
        /// not encrypted, and there is one `passwordRequired` for the archive, with its path.
        /// That is found out before names are compared with the target. The other archives are
        /// extracted.
        password: Option<Secret>,
    },
    SetAttributes {
        items: Vec<ItemRef>,
        /// Also renames the item, so that both changes are undone together. `null` keeps the
        /// name. With more than one item, it is an `invalidRequest`. When the name is taken, the
        /// operation fails with `alreadyExists` and changes nothing.
        new_name: Option<String>,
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
    /// Reads two folders without changing them. The differences arrive as `ops.differences`.
    Compare {
        left: String,
        right: String,
        /// Reads files of equal size to their end. Without it, size and date decide.
        contents: bool,
        /// Also what is inside of folders that both sides have. Without it, those folders are
        /// not looked into and never among the differences, whatever they contain.
        recursive: bool,
    },
    /// Copies the chosen differences to the other folder; nothing is only deleted. A replaced file
    /// goes to the recycle bin and is kept for undo. Where the bin does not take it,
    /// `SyncChange::replace_for_good` decides. A change fails with `changed` when a side is no
    /// longer as it was compared, with `alreadyExists` when a file would take the place of a folder
    /// or a folder that of a file, and with `invalidRequest` when `to` is the only side that has
    /// the item.
    Synchronise {
        left: String,
        right: String,
        changes: Vec<SyncChange>,
        verify: bool,
    },
    /// Takes items out of the recycle bin. Folders that are missing are created, and names that
    /// are taken are conflicts as with `Move`. When several of the items had the same path, the
    /// one that was deleted last gets it. The others are conflicts, which arise when that one is
    /// in its place; should it stay in the bin, the next one gets the path.
    Restore {
        /// `RecycledItem::id`.
        items: Vec<String>,
        /// Folder for all of them. `null` puts each one back where it was.
        target: Option<String>,
    },
    /// Like `Restore` to the original places, for everything that the bins contain when the
    /// request arrives.
    RestoreAll {
        scope: RecycleScope,
    },
    /// Puts an earlier state, which `shell.versions` lists, in the place of the present one. A
    /// replaced file goes to the recycle bin and is kept for undo. One that cannot, because there
    /// is no bin, it is switched off or too small, is not replaced and fails with `noRecycleBin`;
    /// that is always so for files on network locations. Fails with `alreadyExists` when one of the
    /// two states is a folder and the other a file, and with `notFound` when the earlier state is
    /// not there any more. Its `OperationKind` is `restore`.
    ///
    /// Whether `version` is a state of `target` is not checked, because its path does not tell.
    /// Only what `shell.versions` lists for `target` may be sent.
    RestoreVersion {
        /// `Version::path`. A folder is united with the present one: files of the same name are
        /// replaced, and those that came later stay.
        version: String,
        /// New path of the item, including the name, which can be missing by now.
        target: String,
    },
    /// Deletes items of the recycle bin for good.
    Purge {
        /// `RecycledItem::id`. An empty list is invalid, so that a mistake cannot delete
        /// everything.
        items: Vec<String>,
    },
    /// Deletes everything for good that the bins contain when the request arrives: neither what
    /// is recycled later, even if the operation has to wait, nor anything in another bin.
    EmptyRecycleBin {
        scope: RecycleScope,
    },
}

/// Which recycle bins an operation or a query concerns. It has to be stated: a request without
/// it is invalid and never means all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum RecycleScope {
    /// Those of all drives, as `ops.recycleBins` lists them. Also the ones that are switched
    /// off and still contain something: whoever asks the user has to name them.
    All {},
    /// Exactly a `RecycleBin::drive`. Fails with `notFound` for anything else, such as an empty
    /// text, `D:` or a folder.
    Drive { drive: String },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TransferOptions {
    /// Reads every copied file again and compares it with the original, before it replaces
    /// anything. A copy that differs is removed and fails with `verificationFailed`.
    pub verify: bool,
    /// Decides conflicts in advance, within the limits of `ResolveConflicts::rest`. `null`
    /// asks. A file that `replace` or `keepNewer` would delete for good is always asked about,
    /// see `Conflict::replaced_is_kept`. Concerns the names in the first target only, see
    /// `ops.changeTarget`.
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
#[serde(rename_all = "camelCase")]
pub struct SyncChange {
    /// As it was received. A folder stands for everything inside.
    pub difference: Difference,
    /// The side that is changed.
    pub to: Side,
    /// The user has agreed to lose the file that this change replaces if the recycle bin does not
    /// take it, see `Conflict::replaced_is_kept`. With `false`, such a file is not replaced, and
    /// the change fails with `noRecycleBin`. A file that the bin takes goes there in any case.
    pub replace_for_good: bool,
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
pub enum OperationStep {
    Do,
    Undo,
    Redo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OperationState {
    Queued,
    /// Counts the items, and looks for names that are taken and for enough free space. Nothing
    /// is changed before this is over.
    Preparing,
    /// Also while conflicts are open, as long as there are other items to work on.
    Running,
    /// See `OperationStatus::paused`.
    Paused,
    /// Waits for `ops.resolve`, because nothing else is left to do or nothing has begun; see
    /// `Conflict`.
    NeedsDecision,
    Verifying,
    Done,
    /// Finished, but some items failed; see `failures`.
    Partial,
    Failed,
    Cancelled,
}

/// Whatever writes contents pauses for the reasons that are not up to the user, and loses nothing
/// of what is done: copies, moves and restored items that go to another drive, compressing and
/// extracting, synchronisation, and `RestoreVersion`. Other steps are short and fail.
///
/// When the user pauses an operation that waits already, the reason becomes `user`, and it does not
/// go on by itself any more.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PauseReason {
    User,
    /// The network location `path` does not answer. The operation goes on by itself when it
    /// does; `ops.resume` tries at once.
    ConnectionLost {
        path: String,
    },
    /// The drive `path` was removed. Goes on with `ops.resume`, once it is back. Another drive
    /// with the same letter is not taken for it: the operation stays paused.
    DriveRemoved {
        path: String,
    },
    /// The drive `path` does not have enough space for the rest. Goes on with `ops.resume`, or
    /// elsewhere with `ops.changeTarget` where that is possible. Looked for before anything is
    /// written, once the user has decided about the names that are taken where the operation waits
    /// for that, but it can also happen
    /// later, when others use the space.
    DiskFull {
        path: String,
        /// How much more has to be free.
        missing_bytes: f64,
    },
}

/// An item that an operation could not deal with.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ItemFailure {
    /// Unique in the task. A failure of a later attempt has another one.
    pub id: u32,
    pub error: ErrorInfo,
}

/// Sent as `ops.statusChanged` whenever the state or the conflicts change, and otherwise at most
/// every 100 ms for each operation.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OperationStatus {
    pub task: TaskId,
    pub operation: OperationSummary,
    /// Whether this makes the change, or undoes or repeats an earlier one.
    pub step: OperationStep,
    pub state: OperationState,
    /// Why, while the state is `paused`.
    pub paused: Option<PauseReason>,
    /// Something was written, moved or deleted, also if it was only a new folder or an
    /// unfinished file. Until then, `ops.cancel` leaves everything as it was.
    pub has_changes: bool,
    pub done_items: u32,
    pub total_items: u32,
    pub done_bytes: f64,
    pub total_bytes: f64,
    pub bytes_per_second: f64,
    pub remaining_ms: Option<f64>,
    pub current: Option<String>,
    /// Undecided ones, at most 100; more follow when these are decided.
    pub conflicts: Vec<Conflict>,
    /// All undecided ones that were found so far.
    pub open_conflicts: u32,
    /// Items that were left alone, because of a decision or `ops.skipFailed`. With any of them,
    /// `done` does not mean that every chosen item arrived.
    pub skipped_items: u32,
    pub failed_items: u32,
    /// The first 100 of them; `ops.failures` returns all.
    pub failures: Vec<ItemFailure>,
    /// Something of it can be undone. Files that were deleted for good do not come back. `false`
    /// when undoing would have to recycle new items that the bin does not take, as after a copy to
    /// a network location or of more than the limit of the bin.
    pub can_undo: bool,
    /// `JournalEntry::id` for `ops.undoEntry`. `null` while the operation runs, also while failed
    /// items are tried again, and when it is not in the journal.
    pub entry: Option<String>,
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
    /// Items that were chosen: 5 for five folders, whatever they contain. 0 when the operation
    /// has none, as for `EmptyRecycleBin`.
    pub chosen_items: u32,
    /// Name of the first item, for labels such as "3 items including …".
    pub sample: Option<String>,
    /// Kind of that item. `null` when it is not known, such as before `preparing` is over.
    pub sample_kind: Option<FileKind>,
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

/// The name of an item is taken at the target.
///
/// Before anything is written, all chosen items are compared with the target; for `Extract`, what
/// lies outermost in the archives. When that finds conflicts, the operation waits in
/// `needsDecision`, with `OperationStatus::has_changes` still `false`, until all of them are
/// decided. Only operations of MCP clients, which no window began, do not wait: they do the other
/// items first.
///
/// Conflicts that come up later, inside of folders that are united or because a file has
/// appeared meanwhile, do not stop the other items either.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    /// No decision outlives a change of the files. When one of the two is changed before the
    /// decision is carried out, however late that is, nothing is replaced and the conflict comes
    /// back with another `id` and the new facts. Only a decision for that `id` settles it:
    /// neither the former one nor `ResolveConflicts::rest` nor `on_conflict` does. A folder has
    /// changed when another item has its name, whatever happened to its contents.
    ///
    /// When the existing item is gone, so is the conflict, and the name is free, except that an
    /// item for which `skip` was chosen stays where it is. Should something else take the name
    /// after all, that is a changed file as above. An incoming item that is gone fails with
    /// `notFound`.
    pub id: u32,
    pub incoming: FileFacts,
    pub existing: FileFacts,
    /// Whether both files have the same content; `null` as long as that is not known, and for
    /// folders.
    pub identical: Option<bool>,
    /// Whether the recycle bin takes the existing item when `replace` or `keepNewer` replaces it,
    /// so that undo can bring it back. `false` where there is no bin, as on network locations,
    /// where it is switched off, where its limit is not known, and when the item is too big for
    /// it. The user has to be told before one of the two can be chosen. For a folder, neither can
    /// be offered then.
    ///
    /// When it is `true` and the bin refuses the item nevertheless, also because of what the
    /// operation has put there before, nothing is replaced, and the incoming item fails with
    /// `noRecycleBin`.
    pub replaced_is_kept: bool,
    /// Name that the incoming item gets with `keepBoth`, a different one for each open conflict.
    /// It gets another one only if this one is taken before the decision is carried out.
    pub keep_both_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Resolution {
    /// Two folders: unites their contents. Files inside with the same name are asked about in
    /// turn. For anything but two folders it decides nothing, so with it as `rest` they are still
    /// asked about, too.
    Merge,
    /// The existing item goes to the recycle bin and is kept for undo. A file that the bin does
    /// not take is gone for good, as `Conflict::replaced_is_kept` says beforehand. A folder is
    /// never deleted that way: it stays, and the incoming item fails with `noRecycleBin`.
    Replace,
    KeepBoth,
    /// Replaces only when the incoming file is newer, otherwise skips it. For two files only: a
    /// decision about a folder with it is an `invalidRequest`.
    KeepNewer,
    Skip,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ResolveConflicts {
    pub task: TaskId,
    /// Those about conflicts that are no longer there are passed over.
    pub decisions: Vec<ConflictDecision>,
    /// Decides all other conflicts of the operation, also those still to come. A folder is
    /// never replaced this way, only by a decision of its own:
    ///
    /// - two folders are united, unless this is `skip` or `keepBoth`, also when the operation
    ///   itself has brought one of them;
    /// - a file and a folder with the same name are still asked about, unless this is `skip`
    ///   or `keepBoth`.
    ///
    /// Nor does it replace what the operation itself has brought: when two of its files get the
    /// same name, `replace` and `keepNewer` keep both. The others mean what they always do: the
    /// second is skipped, gets another name, or is united with the first. It does not settle a
    /// conflict that came back because a file was changed.
    pub rest: Option<Resolution>,
    /// The user was told that files which the recycle bin does not take are gone for good, and
    /// `rest` may replace them. With `false`, conflicts whose `replaced_is_kept` is `false` are
    /// still asked about, unless `rest` leaves the existing item alone. Does not concern
    /// `decisions`: whoever chooses there has seen the conflict.
    pub replace_for_good: bool,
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
/// `moved`. What depends on an earlier change comes in a later event. Items that change at once
/// but do not fit into one event, such as thousands that get each other's names, come in several,
/// see `ItemsChanged::continues`.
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
    /// An event has at most 200 entries in all of its lists together. `true` only when a change
    /// that happened at once does not fit: then the next event of this task has more of it, with
    /// the same `started_ms` and `destination`. Whoever follows items has to wait for all parts, up
    /// to the one with `false`, and to apply them as if they were one event. The last part always
    /// comes, also after `ops.cancel` or a failure.
    pub continues: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PathChange {
    pub from: String,
    pub to: String,
}

/// The recycle bin of this user on one drive.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecycleBin {
    /// Root folder of the drive, such as `C:\`.
    pub drive: String,
    /// `false` when Windows is set to delete at once on this drive. What was recycled before is
    /// still there and counted.
    pub enabled: bool,
    pub items: u32,
    pub bytes: f64,
    /// Limit in the settings of Windows. `Recycle` fails with `noRecycleBin` for larger items.
    /// The usual one of Windows when nobody has chosen one, and `null` when the size of the drive
    /// cannot be read, in which case nothing counts as kept.
    pub capacity: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RecycleBins {
    /// In the order of the drive letters. Drives that cannot have a bin are left out.
    pub bins: Vec<RecycleBin>,
}

/// Items were recycled, restored or deleted, by whichever application. Sent at most once a
/// second, from the first `ops.recycleBins` or `ops.recycled` on.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RecycleBinChanged {
    /// `RecycleBin::drive`.
    pub drives: Vec<String>,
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
    /// Identifies the item in the recycle bin. It is also the path of the item there: an
    /// `ItemRef::Path` with it serves for thumbnails, previews, properties and sizes. Operations
    /// other than `Restore` and `Purge` refuse it with `invalidRequest`.
    pub id: String,
    pub name: String,
    pub original_path: String,
    pub kind: FileKind,
    /// Of everything inside, for a folder. `null` when it is not known.
    pub size: Option<f64>,
    pub deleted_ms: TimestampMs,
    /// Whether the folder that contained it is still there. This and `name_taken` tell the
    /// state at the time of the answer.
    pub original_folder_exists: bool,
    /// Whether something else has its name in that folder now.
    pub name_taken: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RecycledSortKey {
    Name,
    OriginalPath,
    Deleted,
    Kind,
    Size,
}

/// Items must meet every condition that is set.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecycledQuery {
    pub scope: RecycleScope,
    pub sort: RecycledSortKey,
    pub descending: bool,
    pub collation: ChineseCollation,
    /// Text in the name; matched like a search, pinyin included. Empty means all.
    pub filter: String,
    /// Only these kinds. Empty means all.
    pub kinds: Vec<FileKind>,
    pub deleted_after_ms: Option<TimestampMs>,
    pub deleted_before_ms: Option<TimestampMs>,
    /// At most 200 are returned.
    pub limit: u32,
    /// `RecycledItems::next` of the previous answer to the same query. `null` starts with the
    /// first item.
    pub after: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecycledItems {
    pub items: Vec<RecycledItem>,
    /// Where the next page begins, also when items are deleted or restored in the meantime.
    /// `null` at the end.
    pub next: Option<String>,
    /// Number and size of everything that meets the conditions, on all pages.
    pub total_items: u32,
    pub total_bytes: f64,
    /// How many items of each kind meet the conditions other than `kinds`. Kinds without any
    /// are left out.
    pub kinds: Vec<RecycledKind>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct RecycledKind {
    pub kind: FileKind,
    pub items: u32,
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

/// Checks new names without changing anything, as they are when all of the changes are made:
/// items can exchange their names, and a name is taken when another item of the folder keeps it
/// or gets it as well. Each item is judged in its own folder, along with the items there that are
/// not in the request.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CheckRename {
    pub changes: Vec<RenameChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RenameProblems {
    /// Same order as the request; `null` where the name is valid.
    pub problems: Vec<Option<ErrorInfo>>,
}

/// Looks for conflicts of a copy or move without starting it.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CheckTarget {
    pub items: Vec<ItemRef>,
    /// A folder. Nothing is taken in one that does not exist yet.
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TargetNames {
    /// Same order as the request: whether something else has the name of the item in the
    /// target. `false` for an item that is there itself. Among several of the chosen items with
    /// the same name, `true` for all but the first.
    pub taken: Vec<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    pub id: String,
    /// When it ended.
    pub at_ms: TimestampMs,
    pub operation: OperationSummary,
    /// How it ended: `done`, `partial`, `failed` or `cancelled`. Retrying the failed items, or
    /// skipping them, changes this entry and adds none.
    pub state: OperationState,
    /// The copies were compared with the originals.
    pub verified: bool,
    /// Number and size of what was finished, without `skipped_items`.
    pub items: u32,
    pub bytes: f64,
    /// As in `OperationStatus`.
    pub skipped_items: u32,
    pub undone: bool,
    pub can_undo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Journal {
    pub entries: Vec<JournalEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum JournalPart {
    All,
    /// Changes that AI and MCP clients made.
    Automated,
    /// Everything except `create`, `rename`, `setAttributes`, and what only reads: `checksum` and
    /// `compare`. Also operations that ended before they changed anything. Without the ones that
    /// `ops.clearTransfers` removed.
    Transfers,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct JournalQuery {
    pub limit: u32,
    pub part: JournalPart,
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
    pub items: Vec<ItemFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RetryFailures {
    pub task: TaskId,
    /// `ItemFailure::id`; those that are no longer there are passed over. `null` means all and has
    /// to be stated. An empty list is an `invalidRequest`.
    #[serde(deserialize_with = "Option::deserialize")]
    pub failures: Option<Vec<u32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SkipFailures {
    pub task: TaskId,
    /// `ItemFailure::id`; those that are no longer there are passed over. An empty list is an
    /// `invalidRequest`.
    pub failures: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ChangeTarget {
    pub task: TaskId,
    /// The new folder, or the new path of an archive that is written.
    pub target: String,
}

/// The speed of an operation since it began.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SpeedHistory {
    /// In the order of `done_bytes`, at most 200, spread evenly.
    pub points: Vec<SpeedPoint>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SpeedPoint {
    pub done_bytes: f64,
    pub bytes_per_second: f64,
}

contract! {
    commands {
        /// Returns at once; progress arrives as `ops.statusChanged`.
        Start = "ops.start" (StartOperation) -> TaskParams;
        Pause = "ops.pause" (TaskParams) -> Empty;
        Resume = "ops.resume" (TaskParams) -> Empty;
        Cancel = "ops.cancel" (TaskParams) -> Empty;
        GetFailures = "ops.failures" (FailuresQuery) -> Failures;
        /// Tries failed items of a `partial` or `failed` operation again, also while others are
        /// being tried again. Those that are not chosen stay in `failures`. Fails with
        /// `invalidRequest` for an operation that has no failures. One that was undone has none
        /// any more.
        RetryFailed = "ops.retryFailed" (RetryFailures) -> Empty;
        /// Gives failed items up: they are no longer in `failures` and cannot be tried again.
        /// Nothing happens to the files. Without any left, the operation is `done`, or
        /// `cancelled` when it has changed nothing; `skipped_items` counts them. Items that are
        /// being tried again at the moment are passed over.
        SkipFailed = "ops.skipFailed" (SkipFailures) -> Empty;
        /// Like `ops.retryFailed`, with administrator rights for this one attempt. Windows asks
        /// the user first; fails with `cancelled` when the user declines, and the state of the
        /// operation stays as it is. After an answer without an error, the operation has already
        /// left `partial` or `failed`.
        RetryElevated = "ops.retryElevated" (RetryFailures) -> Empty;
        /// Sends a copy, move, `Compress` or `Extract` that is paused by `diskFull` to another
        /// place. Only while `OperationStatus::has_changes` is `false`, so that the items never
        /// end up in two places; fails with `invalidRequest` otherwise.
        ///
        /// It begins anew with `preparing`: names and space are checked at the new place, and all
        /// decisions about the former one are void, including `ResolveConflicts::rest` and
        /// `on_conflict`. The user is asked about every name that is taken there; an archive that
        /// is written gets the next free one, as always.
        Redirect = "ops.changeTarget" (ChangeTarget) -> Empty;
        Resolve = "ops.resolve" (ResolveConflicts) -> Empty;
        ListOperations = "ops.list" (Empty) -> OperationList;
        /// Of an operation in `ops.list`, for a curve that began before the page was opened.
        GetSpeedHistory = "ops.speedHistory" (TaskParams) -> SpeedHistory;
        GetSpeedLimit = "ops.speedLimit" (Empty) -> SpeedLimit;
        SetSpeedLimit = "ops.setSpeedLimit" (SpeedLimit) -> Empty;
        /// For the `inUse` error. Empty when Windows cannot tell.
        FindBlockers = "ops.blockers" (BlockersParams) -> Blockers;
        CheckNames = "ops.checkRename" (CheckRename) -> RenameProblems;
        CheckTargetNames = "ops.checkTarget" (CheckTarget) -> TargetNames;
        /// Undoes the latest change that can still be undone. When one of its files was changed
        /// since, nothing is undone and the operation fails with `changed`; that change is
        /// passed over from then on, so that earlier ones can be reached. Fails with `notFound`
        /// when there is nothing to undo.
        ///
        /// New items go to the recycle bin. Where it does not take them, nothing is undone, the
        /// operation fails with `noRecycleBin`, and that change is passed over as well. When an
        /// item that was replaced is gone, because it was deleted for good or removed from the bin
        /// since, the one that took its place stays there and is among the `skipped_items`, so that
        /// one of the two is always left.
        Undo = "ops.undo" (Empty) -> TaskParams;
        /// Undoes one entry of the journal, such as a change made by AI or an MCP client, and
        /// leaves later ones in place. Fails with `superseded` when a later change concerns the
        /// same files.
        UndoEntry = "ops.undoEntry" (JournalEntryParams) -> TaskParams;
        /// Fails with `notFound` when there is nothing to redo. Consent to lose files is not
        /// repeated: where a file would have to be replaced for good, that item fails with
        /// `noRecycleBin` and nothing is replaced. An item whose name something else has taken,
        /// since the operation was undone, fails with `alreadyExists`.
        Redo = "ops.redo" (Empty) -> TaskParams;
        GetRecycleBins = "ops.recycleBins" (Empty) -> RecycleBins;
        GetRecycled = "ops.recycled" (RecycledQuery) -> RecycledItems;
        /// Reads a folder once with administrator rights. Windows asks the user first; fails
        /// with `cancelled` when the user declines. Always fails with `accessDenied` while the
        /// setting `settings.protectedFolders` is `never`, whoever calls. For `browse`, which
        /// shows the folder like any other.
        ReadProtected = "ops.readProtected" (ProtectedFolder) -> ProtectedEntries;
        GetJournal = "ops.journal" (JournalQuery) -> Journal;
        GetJournalChanges = "ops.journalChanges" (JournalChangesQuery) -> JournalChanges;
        ClearJournal = "ops.clearJournal" (Empty) -> Empty;
        /// Removes the operations that ended from `JournalPart::Transfers` and from `ops.list`,
        /// except for those with failed items that can still be tried again. They stay in the
        /// rest of the journal and can still be undone.
        ClearTransfers = "ops.clearTransfers" (Empty) -> Empty;
    }
    events {
        OperationStatus = "ops.statusChanged";
        ItemsChanged = "ops.itemsChanged";
        Checksums = "ops.checksums";
        Differences = "ops.differences";
        RecycleBinChanged = "ops.recycleBinChanged";
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json};

    #[test]
    fn bins_are_emptied_only_with_a_stated_scope() {
        let empty = |scope: serde_json::Value| {
            from_value::<Operation>(json!({ "kind": "emptyRecycleBin", "scope": scope })).ok()
        };
        let one = empty(json!({ "kind": "drive", "drive": "D:\\" }));
        assert!(matches!(
            one,
            Some(Operation::EmptyRecycleBin { scope: RecycleScope::Drive { drive } }) if drive == "D:\\"
        ));
        assert!(empty(json!({ "kind": "all" })).is_some());
        for unclear in [
            json!(null),
            json!({}),
            json!({ "kind": "drive" }),
            json!({ "kind": "all", "drive": "D:\\" }),
            json!({ "kind": "drive", "drive": "D:\\", "all": true }),
        ] {
            assert!(empty(unclear).is_none());
        }
        for kind in ["emptyRecycleBin", "restoreAll"] {
            assert!(from_value::<Operation>(json!({ "kind": kind })).is_err());
        }
    }

    #[test]
    fn all_failures_are_tried_again_only_when_that_is_stated() {
        let retry = |request| from_value::<RetryFailures>(request);
        let all = retry(json!({ "task": 1, "failures": null })).unwrap();
        assert!(all.failures.is_none());
        let some = retry(json!({ "task": 1, "failures": [3] })).unwrap();
        assert_eq!(some.failures, Some(vec![3]));
        for unclear in [json!({ "task": 1 }), json!({ "task": 1, "failure": [3] })] {
            assert!(retry(unclear).is_err());
        }
    }
}
