//! What `goodfiles-mcp.exe` and the application say to each other: one JSON object per line.
//!
//! The process only translates. The application decides who may do what, and trusts nothing
//! that arrives here.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Both sides end the connection when the other one has a different number.
pub const VERSION: u32 = 1;

/// Longest line in bytes, in both directions.
pub const LONGEST: usize = 4 << 20;

/// How the application on the other side of the MCP connection calls itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caller {
    pub name: String,
    pub title: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToApp {
    /// The first message, once per connection.
    Hello { version: u32, caller: Caller },
    /// Calls run side by side. `id` is unique within the connection.
    Call {
        id: u64,
        tool: String,
        arguments: Value,
    },
    /// The caller no longer waits; no answer follows.
    Cancel { id: u64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FromApp {
    /// Answers `Hello`.
    Ready { version: u32 },
    /// Waits for the user; repeated every ten seconds.
    Waiting { id: u64, message: String },
    /// Ends a call. `result` is an object.
    Done { id: u64, result: Value },
    /// Ends a call. The message is written for the model that made it, in English.
    Failed { id: u64, message: String },
}
