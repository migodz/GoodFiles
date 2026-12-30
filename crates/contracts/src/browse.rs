//! Folder contents, drives and locations.

use crate::{Empty, ErrorInfo, ListingId, TimestampMs, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    Name,
    Modified,
    Created,
    Size,
    Kind,
    /// By tag, in the order of the tag list.
    Tag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ChineseCollation {
    Pinyin,
    Stroke,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ViewSpec {
    pub sort: SortKey,
    pub descending: bool,
    pub folders_first: bool,
    pub show_hidden: bool,
    pub collation: ChineseCollation,
    /// Text typed to filter the folder; matched like a search, pinyin included.
    pub filter: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OpenListingParams {
    pub path: String,
    pub view: ViewSpec,
}

/// Rows follow as binary frames (`listing` module), the first of them as soon as the first
/// screen can be drawn.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ListingOpened {
    pub listing: ListingId,
    /// The path with its real letter case and links resolved for display.
    pub path: String,
    pub breadcrumbs: Vec<Breadcrumb>,
    pub capabilities: FolderCapabilities,
    /// Set when the location is offline and stored contents are shown instead.
    pub cached_at_ms: Option<TimestampMs>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Breadcrumb {
    pub label: String,
    pub path: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderCapabilities {
    pub can_write: bool,
    pub has_recycle_bin: bool,
    pub is_network: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SetViewParams {
    pub listing: ListingId,
    pub view: ViewSpec,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct ListingParams {
    pub listing: ListingId,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ListingProgress {
    pub listing: ListingId,
    pub loaded: u32,
    /// Known for locations that report it, such as archives.
    pub total: Option<u32>,
    pub complete: bool,
    /// Reading stopped early; rows already sent stay valid.
    pub error: Option<ErrorInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum LocationKind {
    Fixed,
    Removable,
    Network,
    Optical,
    /// A cloud provider registered with Windows.
    Cloud,
    KnownFolder,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub kind: LocationKind,
    pub path: String,
    pub label: String,
    pub online: bool,
    pub total_bytes: Option<f64>,
    pub free_bytes: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Locations {
    pub items: Vec<Location>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PathParams {
    pub path: String,
}

/// What a folder tile shows: how many items it has and which of them to draw.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderSummary {
    pub path: String,
    pub items: u32,
    /// Up to three paths whose thumbnails represent the folder.
    pub samples: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PathSuggestions {
    pub paths: Vec<String>,
}

contract! {
    commands {
        OpenListing = "browse.open" (OpenListingParams) -> ListingOpened;
        SetView = "browse.setView" (SetViewParams) -> Empty;
        RefreshListing = "browse.refresh" (ListingParams) -> Empty;
        /// Stops reading but keeps the rows already sent.
        StopListing = "browse.stop" (ListingParams) -> Empty;
        CloseListing = "browse.close" (ListingParams) -> Empty;
        GetLocations = "browse.locations" (Empty) -> Locations;
        GetFolderSummary = "browse.folderSummary" (PathParams) -> FolderSummary;
        /// Completes a partly typed path in the address field.
        SuggestPaths = "browse.suggestPaths" (PathParams) -> PathSuggestions;
    }
    events {
        ListingProgress = "browse.progress";
        Locations = "browse.locationsChanged";
    }
}
