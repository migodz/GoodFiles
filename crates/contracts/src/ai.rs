//! Optional AI features. AI only proposes: every change is a plan that the user reviews and
//! that `ops` then carries out, so it can be undone.

use crate::{Empty, ErrorInfo, ItemRef, TaskId, contract, search::SearchHit};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LocalModel {
    NotInstalled { download_bytes: f64 },
    Downloading { done_bytes: f64, total_bytes: f64 },
    Installed { bytes: f64 },
    Failed { error: ErrorInfo },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    pub enabled: bool,
    /// Name of the model that answers now; `null` when none is set up.
    pub active_model: Option<String>,
    pub local: LocalModel,
    pub cloud_configured: bool,
}

/// The key goes straight to Windows Credential Manager and is never sent back.
#[derive(Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CloudCredentials {
    pub provider: String,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key: String,
}

impl std::fmt::Debug for CloudCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudCredentials")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AiRequest {
    /// Proposes new names.
    Rename {
        items: Vec<ItemRef>,
        instruction: String,
    },
    /// Proposes folders and moves.
    Organise {
        folder: String,
        instruction: String,
    },
    /// Turns a description into search conditions and ranks what they find.
    Find {
        description: String,
        within: Option<String>,
    },
    Summarise {
        item: ItemRef,
    },
    SuggestTags {
        items: Vec<ItemRef>,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct AiTask {
    pub task: TaskId,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AiProgress {
    pub task: TaskId,
    pub update: AiUpdate,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AiUpdate {
    Reading {
        done: u32,
        total: u32,
    },
    /// May grow while the task runs.
    Plan {
        plan: ChangePlan,
    },
    Found {
        groups: Vec<FoundGroup>,
    },
    Summary {
        text: String,
        points: Vec<SummaryPoint>,
    },
    Done,
    Failed {
        error: ErrorInfo,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SummaryPoint {
    pub text: String,
    pub pages: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FoundGroup {
    pub title: String,
    pub hits: Vec<FoundItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FoundItem {
    pub hit: SearchHit,
    /// Why the item fits the description.
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ChangePlan {
    pub id: String,
    pub model: String,
    pub changes: Vec<ProposedChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProposedChange {
    pub id: u32,
    pub path: String,
    pub change: ChangeKind,
    pub reason: Option<String>,
    pub problem: Option<ErrorInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChangeKind {
    Rename { new_name: String },
    Move { target: String },
    CreateFolder,
    AddTags { tags: Vec<String> },
}

/// The user's decision on a plan: which changes to make, with any names they corrected.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ApplyPlan {
    pub plan: String,
    pub changes: Vec<ProposedChange>,
}

contract! {
    commands {
        GetStatus = "ai.status" (Empty) -> AiStatus;
        InstallLocalModel = "ai.installLocal" (Empty) -> Empty;
        RemoveLocalModel = "ai.removeLocal" (Empty) -> Empty;
        SetCloudCredentials = "ai.setCloud" (CloudCredentials) -> AiStatus;
        RemoveCloudCredentials = "ai.removeCloud" (Empty) -> AiStatus;
        Ask = "ai.ask" (AiRequest) -> AiTask;
        CancelAsk = "ai.cancel" (AiTask) -> Empty;
        /// Returns the `ops` task that makes the changes.
        Apply = "ai.apply" (ApplyPlan) -> AiTask;
    }
    events {
        AiStatus = "ai.statusChanged";
        AiProgress = "ai.progress";
    }
}
