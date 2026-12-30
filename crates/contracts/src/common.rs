use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Milliseconds since 1970-01-01T00:00:00Z.
pub type TimestampMs = i64;

/// The empty parameter or result object.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Empty {}

/// Why a command failed. The interface turns the code into a localised message that states
/// the reason and the next step; `detail` is never shown as the message itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ErrorInfo {
    pub code: ErrorCode,
    /// The path the failure is about, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub path: Option<String>,
    /// Windows error code (HRESULT), shown behind "copy details".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub os_code: Option<u32>,
}

impl ErrorInfo {
    pub fn new(code: ErrorCode) -> Self {
        Self {
            code,
            path: None,
            os_code: None,
        }
    }

    pub fn at(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }
}

impl From<ErrorCode> for ErrorInfo {
    fn from(code: ErrorCode) -> Self {
        Self::new(code)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// The parameters do not match the contract.
    InvalidRequest,
    UnknownCommand,
    /// The feature is turned off or absent in this build.
    Unavailable,
    Cancelled,
    Internal,
    NotFound,
    AccessDenied,
    AlreadyExists,
    /// Another application has the file open.
    InUse,
    InvalidName,
    PathTooLong,
    DiskFull,
    ReadOnly,
    /// A network or removable location cannot be reached.
    Offline,
    Unsupported,
    Corrupt,
    TooLarge,
    /// A network service rejected the credentials.
    Unauthorized,
    RateLimited,
    Network,
}

/// Points at a file or folder.
///
/// Prefer `entry` for items that come from an open listing: it also works for names that
/// cannot be represented as Unicode text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ItemRef {
    Path { path: String },
    Entry { listing: ListingId, entry: u32 },
}

/// An open, sorted and filtered folder view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
pub struct ListingId(pub u32);

/// A long-running piece of work that reports progress and can be cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
pub struct TaskId(pub u32);

/// Broad file type. Decides the icon, the preview and the default layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum FileKind {
    Folder = 0,
    Other = 1,
    Image = 2,
    Video = 3,
    Audio = 4,
    Document = 5,
    Spreadsheet = 6,
    Presentation = 7,
    Pdf = 8,
    Text = 9,
    Code = 10,
    Archive = 11,
    Font = 12,
    Design = 13,
    Application = 14,
    Shortcut = 15,
}
