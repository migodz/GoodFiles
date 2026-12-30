//! The MCP server that lets other applications search and organise files.

use crate::{Empty, TimestampMs, ai::ChangePlan, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum McpAccess {
    ReadOnly,
    /// May also propose changes; each one still needs the user's approval.
    ReadAndOrganise,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpClient {
    pub id: String,
    pub name: String,
    pub access: McpAccess,
    pub folders: Vec<String>,
    pub last_used_ms: Option<TimestampMs>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpStatus {
    pub enabled: bool,
    /// Command line that other applications use to connect.
    pub connect_command: String,
    pub clients: Vec<McpClient>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct SetMcpEnabled {
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct McpClientParams {
    pub id: String,
}

/// An application asks to connect or to make changes; answered with `mcp.answer`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct McpApproval {
    pub id: String,
    pub client: McpClient,
    /// `null` when the application asks to connect.
    pub plan: Option<ChangePlan>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct McpAnswer {
    pub id: String,
    pub approved: bool,
    /// Changes the user accepted.
    pub accepted_changes: Vec<u32>,
}

contract! {
    commands {
        GetMcpStatus = "mcp.status" (Empty) -> McpStatus;
        EnableMcp = "mcp.setEnabled" (SetMcpEnabled) -> McpStatus;
        UpdateMcpClient = "mcp.updateClient" (McpClient) -> McpStatus;
        RemoveMcpClient = "mcp.removeClient" (McpClientParams) -> McpStatus;
        AnswerMcp = "mcp.answer" (McpAnswer) -> Empty;
    }
    events {
        McpStatus = "mcp.statusChanged";
        McpApproval = "mcp.approvalRequested";
    }
}
