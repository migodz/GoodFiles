//! Optional AI features. AI only proposes: every change is a plan that the user reviews and
//! that `ops` then carries out, so it can be undone.
//!
//! Stored settings decide what may happen, see docs/architecture/modules.md. While `ai.enabled`
//! is not set, nothing here uses the network. Resetting it cancels the tasks that run and pauses
//! the download of the local model, which goes on when the user starts it again.
//!
//! Folders that the user excluded from the search are never read: requests for something inside
//! fail with `excluded`, and what is excluded inside of a folder is left out.

use crate::ops::TaskParams;
use crate::search::{SearchFilters, SearchHit, TextRange};
use crate::{Empty, ErrorInfo, FileKind, ItemRef, Secret, TaskId, TimestampMs, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Values of the setting `ai.model`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ModelPlace {
    #[default]
    Local,
    Cloud,
}

/// Values of the settings `ai.readNames`, `ai.readContents` and `ai.readImages`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ReadPermission {
    Allow,
    Ask,
    Deny,
}

/// What a model can be given to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ReadCategory {
    /// Names, dates, sizes, tags and other properties.
    Names,
    /// Text inside of documents, and what is said in recordings and videos.
    Contents,
    /// Reduced copies of pictures.
    Images,
}

/// The local model consists of its data and of the program that runs it. Both are downloaded
/// together, and all sizes include both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LocalModel {
    NotInstalled {
        download_bytes: f64,
    },
    Downloading {
        done_bytes: f64,
        total_bytes: f64,
    },
    /// By the user, by turning AI off or by the end of the application. What was downloaded is
    /// kept.
    Paused {
        done_bytes: f64,
        total_bytes: f64,
    },
    /// Compares the download with its known checksums.
    Verifying,
    Installed {
        bytes: f64,
    },
    /// This version of the application needs another version of the model, or of its program
    /// alone. Nothing is downloaded until `ai.installLocal`, and tasks fail with `modelMissing`
    /// until it has finished. Cancelling the download leads back to this state.
    Outdated {
        /// What `ai.removeLocal` frees.
        bytes: f64,
        /// Only the parts that differ.
        download_bytes: f64,
    },
    /// The download ended early. What was downloaded is kept, unless it was damaged.
    Failed {
        error: ErrorInfo,
        done_bytes: f64,
        total_bytes: f64,
    },
}

/// A service that is offered for the cloud model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudProvider {
    pub id: String,
    /// Name of the product, the same in every language. Empty for the entry that stands for any
    /// other compatible service.
    pub name: String,
    /// Suggested address; empty when the user has to enter it.
    pub base_url: String,
    /// Suggested models, the preferred one first.
    pub models: Vec<String>,
}

/// The cloud model that is set up. The key is never part of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudModel {
    /// `CloudProvider::id`.
    pub provider: String,
    /// `CloudProvider::name`, or the host name for any other compatible service.
    pub provider_name: String,
    pub base_url: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    pub enabled: bool,
    /// The model for the next task, also when it is not set up yet.
    pub place: ModelPlace,
    pub local: LocalModel,
    pub cloud: Option<CloudModel>,
    /// In the order in which they are offered.
    pub providers: Vec<CloudProvider>,
}

/// Stored as a whole in Windows Credential Manager, so that a key is only ever sent to the
/// address it was entered for.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudSetup {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    /// `null` keeps the stored key. That is possible only for the provider and server that it
    /// was entered for; otherwise the request fails with `unauthorized`. An empty text is for a
    /// service that needs none.
    pub api_key: Option<Secret>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CloudModels {
    /// Models that the service offers for this key. Empty when it does not tell.
    pub models: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AiRequest {
    /// Proposes new names, as `AiUpdate::Plan`.
    Rename {
        /// Files. Their order decides the numbers.
        items: Vec<ItemRef>,
        instruction: String,
        /// `null` lets the model choose them by the instruction.
        rules: Option<Vec<NameRule>>,
    },
    /// Proposes folders and moves, as `AiUpdate::Plan`.
    Organise {
        folder: String,
        /// Items of the folder to sort; folders among them move as a whole. Empty means all
        /// files directly in the folder.
        items: Vec<ItemRef>,
        instruction: String,
    },
    /// Turns a description into search conditions, sent as `AiUpdate::Conditions`, and judges
    /// what they find.
    Find {
        description: String,
        within: Option<String>,
        /// Conditions that the user changed. They are used as they are.
        conditions: Option<Box<FindConditions>>,
    },
    /// Finds files that resemble one file.
    FindSimilar {
        item: ItemRef,
        within: Option<String>,
    },
    Summarise {
        item: ItemRef,
    },
    Translate {
        item: ItemRef,
        /// BCP 47 tag, such as `en` or `zh-CN`. `null` means `AskParams::language`, or the other
        /// language of the interface when the document is written in that one.
        target: Option<String>,
    },
    ExtractTables {
        item: ItemRef,
    },
    /// Writes down what is said in a recording or video. A finished transcript is kept for
    /// `ai.transcript` until the file changes or its folder is excluded.
    Transcribe {
        item: ItemRef,
    },
    /// Three names for one file.
    SuggestNames {
        item: ItemRef,
    },
    /// Decides which command does what the user describes. The model is told how many items of
    /// which kinds there are, but not their names, so this needs no consent.
    Interpret {
        description: String,
        items: Vec<ItemRef>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AskParams {
    pub request: AiRequest,
    /// Categories set to `ask` that the user allowed for this request. The others are not read;
    /// when the request needs one of them, it fails with `consentRequired`, or with `notAllowed`
    /// when it is set to `deny`.
    pub allowed: Vec<ReadCategory>,
    /// The model as the user saw it: `CloudModel::base_url`, or `null` for the local model. Fails
    /// with `modelChanged` when another one was chosen since, so that nothing goes to a service that
    /// the user did not see.
    pub service: Option<String>,
    /// Language of what the model writes for the user, as a BCP 47 tag.
    pub language: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct AiTask {
    pub task: TaskId,
}

/// Sent to the window that asked. The last one of a task is `done` or `failed`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiProgress {
    pub task: TaskId,
    pub update: AiUpdate,
}

/// Unless it says otherwise, an update replaces the earlier one of its kind and grows from one
/// to the next.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AiUpdate {
    /// Files that were read, of those that have to be.
    Reading {
        done: u32,
        total: u32,
    },
    Plan {
        plan: ChangePlan,
    },
    Conditions {
        /// The description in a few words.
        title: String,
        conditions: FindConditions,
    },
    /// The best match first.
    Found {
        items: Vec<FoundItem>,
    },
    Summary {
        text: String,
        points: Vec<SummaryPoint>,
    },
    /// Follows the blocks of the earlier updates.
    Translation {
        /// The language that was chosen, as a BCP 47 tag.
        target: String,
        blocks: Vec<TextBlock>,
    },
    /// Follows the tables of the earlier updates.
    Tables {
        tables: Vec<ExtractedTable>,
    },
    /// Follows the segments of the earlier updates.
    Transcript {
        segments: Vec<SpokenText>,
    },
    /// The user picks one and passes the plan with this name to `ai.apply`.
    Names {
        plan: ChangePlan,
        names: Vec<String>,
    },
    Command {
        /// `null` when no command does this, or not for these items.
        command: Option<AiCommand>,
    },
    Done {
        /// The document is longer than what was processed.
        truncated: bool,
    },
    /// What arrived before stays valid. The files were not changed.
    Failed {
        error: ErrorInfo,
    },
}

/// The command for a description. The interface starts it with the description as instruction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AiCommand {
    Find,
    Rename,
    Organise,
    Summarise,
    Translate {
        /// `null` when the description names no language.
        target: Option<String>,
    },
    ExtractTables,
    SuggestNames,
    FindSimilar,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FindConditions {
    /// `within` is taken from the request.
    pub filters: SearchFilters,
    /// Leaves out what has one of these tags. Tag identifiers, as in `filters`.
    pub without_tags: Vec<String>,
    /// What the file is about, in a few words.
    pub about: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SummaryPoint {
    pub text: String,
    /// `null` when the document has no pages.
    pub pages: Option<PageRange>,
}

/// From 1, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PageRange {
    pub first: u32,
    pub last: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FoundItem {
    /// Its excerpt is the passage that meets `FindConditions::about`, if there is one.
    pub hit: SearchHit,
    /// Why the item fits the description.
    pub reason: String,
    /// Parts of `reason` to emphasise.
    pub highlights: Vec<TextRange>,
    /// How the item meets `FindConditions::about`; `null` without that condition.
    pub about: Option<String>,
    /// Page of the passage that meets it.
    pub page: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BlockStyle {
    /// Level from 1 to 6.
    Heading {
        level: u8,
    },
    Paragraph,
    ListItem,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TextBlock {
    pub style: BlockStyle,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ExtractedTable {
    /// Page on which it begins; `null` when the document has no pages.
    pub page: Option<u32>,
    /// Every row has the same number of cells.
    pub rows: Vec<Vec<String>>,
}

/// Something that was said without a longer pause.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SpokenText {
    pub start_ms: f64,
    pub end_ms: f64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    /// Where the model ran that wrote it.
    pub place: ModelPlace,
    pub segments: Vec<SpokenText>,
    /// Where it ends when the recording was too long to write all of it down.
    pub until_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AiItem {
    pub item: ItemRef,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct StoredTranscript {
    /// `null` when there is none for the file as it is now.
    pub transcript: Option<Transcript>,
}

/// One part of a new name. Parts follow each other in the order of the rules, joined by `_`;
/// parts without a value are left out, and the extension stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum NameRule {
    /// When the picture was taken, as the file tells.
    Taken {
        format: DateFormat,
    },
    Modified {
        format: DateFormat,
    },
    /// What the model writes about each item: `ProposedChange::label`.
    Content,
    /// Counts items whose other parts are the same.
    Number {
        digits: u8,
    },
    Original,
    Text {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DateFormat {
    /// 2026-10-18
    Dashes,
    /// 20261018
    Compact,
    /// 2026-10
    Month,
    /// 2026
    Year,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ChangePlan {
    pub id: String,
    /// The model that made it, or the application for a plan of an MCP client.
    pub model: String,
    pub changes: Vec<ProposedChange>,
    /// Rules of a plan for new names; empty for others.
    pub rules: Vec<NameRule>,
    /// Items that were looked at and stay where they are.
    pub kept: Vec<KeptItem>,
}

/// The user can still move it: `ApplyPlan` then contains a change with its `id`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct KeptItem {
    /// Not used by any change of the plan.
    pub id: u32,
    pub path: String,
    pub kind: FileKind,
    /// `null` for folders.
    pub size: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProposedChange {
    pub id: u32,
    /// The item as it is now, or the folder to create.
    pub path: String,
    pub change: ChangeKind,
    pub kind: FileKind,
    /// `null` for folders.
    pub size: Option<f64>,
    /// When the picture was taken; `null` when the file does not tell.
    pub taken_ms: Option<TimestampMs>,
    pub modified_ms: Option<TimestampMs>,
    /// Value of the rule `NameRule::Content`.
    pub label: Option<String>,
    pub reason: Option<String>,
    /// The number went on because another item in the folder has the name.
    pub renumbered: Option<Renumbered>,
    pub problem: Option<ErrorInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Renumbered {
    /// The name that is taken.
    pub existing: String,
    pub number: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChangeKind {
    Rename {
        new_name: String,
    },
    /// `target` is the folder: one that exists, or the `path` of a `createFolder` in the plan.
    Move {
        target: String,
    },
    CreateFolder,
}

/// Composes the names of a plan anew without the model. The plan keeps its `id`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ArrangeNames {
    pub plan: String,
    pub rules: Vec<NameRule>,
    /// `ProposedChange::id` of items that keep their name. They do not count for the numbers.
    pub excluded: Vec<u32>,
    /// Names that the user wrote. Rules do not change them.
    pub names: Vec<OwnName>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OwnName {
    pub change: u32,
    /// With extension.
    pub name: String,
}

/// The user's decision on a plan: which changes to make, with the names and targets that they
/// corrected.
///
/// Renaming and moving can only concern items of the plan, `ChangePlan::kept` included. Folders
/// to create are free: the user can rename them, by changing `path` and the targets that name it,
/// and add others with an `id` that the plan does not use.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ApplyPlan {
    pub plan: String,
    pub changes: Vec<ProposedChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Applied {
    /// The `ops` task that makes the changes. A plan is applied once.
    Started { task: TaskId },
    /// Nothing was changed, because these items were moved, renamed or deleted since the plan
    /// was made: `ProposedChange::id`. The user confirms the others anew.
    Missing { changes: Vec<u32> },
}

contract! {
    commands {
        GetStatus = "ai.status" (Empty) -> AiStatus;
        /// Starts the download or goes on with it.
        InstallLocalModel = "ai.installLocal" (Empty) -> Empty;
        PauseLocalInstall = "ai.pauseLocal" (Empty) -> Empty;
        /// Deletes what was downloaded, but not an older version that is installed.
        CancelLocalInstall = "ai.cancelLocal" (Empty) -> Empty;
        /// Deletes the model, its program and an unfinished download.
        RemoveLocalModel = "ai.removeLocal" (Empty) -> Empty;
        SetCloud = "ai.setCloud" (CloudSetup) -> AiStatus;
        /// Checks address and key without storing them and without using a model.
        TestCloud = "ai.testCloud" (CloudSetup) -> CloudModels;
        RemoveCloud = "ai.removeCloud" (Empty) -> AiStatus;
        /// Returns at once; results arrive as `ai.progress`. Fails with `unavailable` while AI is
        /// turned off, with `modelMissing` when the model is not set up, and with
        /// `consentRequired`, `notAllowed`, `excluded` or `modelChanged` as described at `AskParams`. Tasks that need a
        /// model that sees pictures or hears end with `modelUnsupported` when it does not.
        Ask = "ai.ask" (AskParams) -> AiTask;
        /// The task then fails with `cancelled`. Its results stay valid. Closing the window
        /// cancels its tasks.
        CancelAsk = "ai.cancel" (AiTask) -> Empty;
        /// Plans exist until the application ends or many newer ones were made. This and
        /// `ai.apply` fail with `planExpired` afterwards, and also after the plan was applied.
        Arrange = "ai.arrangeNames" (ArrangeNames) -> ChangePlan;
        Apply = "ai.apply" (ApplyPlan) -> Applied;
        /// Saves a finished translation or its tables as a new file beside the original, under a
        /// name that is free. Returns the `ops` task; its origin is the user, who asked for exactly
        /// this file. Fails with `notFound` when the task has no finished result.
        SaveResult = "ai.saveResult" (AiTask) -> TaskParams;
        /// Also works while AI is turned off.
        GetTranscript = "ai.transcript" (AiItem) -> StoredTranscript;
        /// Saves the stored transcript as a text file, like `ai.saveResult`. Also works while AI
        /// is turned off.
        SaveTranscript = "ai.saveTranscript" (AiItem) -> TaskParams;
    }
    events {
        AiStatus = "ai.statusChanged";
        AiProgress = "ai.progress";
    }
}
