//! The MCP server that lets other applications search and organise files.
//!
//! It runs while the setting `mcp.enabled` is on, see docs/architecture/modules.md.

use crate::{Empty, ErrorInfo, TimestampMs, ai::ChangePlan, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum McpAccess {
    /// Stays in the list and cannot do anything.
    Disabled,
    ReadOnly,
    /// May also propose changes; each one still needs the user's approval.
    ReadAndOrganise,
}

/// Decides the icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum McpClientKind {
    CodeEditor,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpClient {
    pub id: String,
    /// As the application calls itself, which nobody checks.
    pub name: String,
    pub kind: McpClientKind,
    /// The program that started the connection, if Windows tells.
    pub program: Option<String>,
    pub access: McpAccess,
    /// Folders it may use, with everything inside. Never those that the user excluded from the
    /// search: choosing one of those fails with `excluded`, and one that is excluded later is
    /// removed here for good.
    pub folders: Vec<String>,
    /// `null` until it is used for the first time.
    pub last_used_ms: Option<TimestampMs>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpStatus {
    pub enabled: bool,
    /// Why the server does not run although it is enabled. `mcp.restart` tries again.
    pub error: Option<ErrorInfo>,
    /// Command line that other applications use to connect.
    pub connect_command: String,
    /// The one used last comes first; those that were never used follow.
    pub clients: Vec<McpClient>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct UpdateMcpClient {
    pub id: String,
    pub access: McpAccess,
    /// At least one, unless `access` is `disabled`.
    pub folders: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct McpClientParams {
    pub id: String,
}

/// An application asks to connect or to make changes; answered with `mcp.answer`. Sent to every
/// window.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpApproval {
    pub id: String,
    /// While it asks to connect, `folders` is empty and `access` is what it gets when the user
    /// changes nothing.
    pub client: McpClient,
    /// `null` when the application asks to connect.
    pub plan: Option<ChangePlan>,
    pub expires_ms: TimestampMs,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct McpApprovals {
    /// The oldest first.
    pub approvals: Vec<McpApproval>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum McpDecision {
    Decline,
    /// Answers a request to connect.
    Connect {
        access: McpAccess,
        /// At least one, unless `access` is `disabled`.
        folders: Vec<String>,
    },
    /// Answers a request for changes.
    Apply {
        /// `ProposedChange::id` of the changes that the user accepted; at least one.
        changes: Vec<u32>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct McpAnswer {
    pub id: String,
    pub decision: McpDecision,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum McpClosing {
    /// Also in another window.
    Answered,
    Expired,
    /// By the application, or because its access ended.
    Withdrawn,
}

/// Nothing is left to decide; the dialog closes.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct McpApprovalClosed {
    pub id: String,
    pub reason: McpClosing,
}

contract! {
    commands {
        GetMcpStatus = "mcp.status" (Empty) -> McpStatus;
        RestartMcp = "mcp.restart" (Empty) -> McpStatus;
        /// Withdraws requests of the application that wait for an answer.
        ChangeMcpClient = "mcp.updateClient" (UpdateMcpClient) -> McpStatus;
        /// Ends its connections. The application has to ask again.
        RemoveMcpClient = "mcp.removeClient" (McpClientParams) -> McpStatus;
        /// Requests that wait for an answer, for a window that was just opened.
        GetMcpApprovals = "mcp.approvals" (Empty) -> McpApprovals;
        /// Fails with `notFound` when the request is no longer waiting. Fails with `changed`,
        /// and withdraws it, when one of its files was moved, renamed or deleted since.
        AnswerMcp = "mcp.answer" (McpAnswer) -> Empty;
    }
    events {
        McpStatus = "mcp.statusChanged";
        McpApproval = "mcp.approvalRequested";
        McpApprovalClosed = "mcp.approvalClosed";
    }
}
