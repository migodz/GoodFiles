//! Folder contents, drives and locations.

use crate::{Empty, ErrorInfo, FileKind, ListingId, TimestampMs, contract};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum GroupKey {
    Modified,
    Kind,
    Size,
    Tag,
    /// First letter; the pinyin initial for Chinese names.
    Initial,
}

/// Rows must meet every condition that is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ViewSpec {
    pub sort: SortKey,
    pub descending: bool,
    pub folders_first: bool,
    /// Groups come first in the row order, `folders_first` and `sort` apply inside them.
    pub group: Option<GroupKey>,
    pub show_hidden: bool,
    /// Also items that are both hidden and system.
    pub show_protected: bool,
    pub collation: ChineseCollation,
    /// Text typed to filter the folder; matched like a search, pinyin included.
    pub filter: String,
    /// Only these kinds. Empty means all.
    pub kinds: Vec<FileKind>,
    /// Only items with at least one of these tag identifiers. Empty means all.
    pub tags: Vec<String>,
    pub modified_after_ms: Option<TimestampMs>,
    pub modified_before_ms: Option<TimestampMs>,
}

/// Where the groups of a listing start. Sent just before the `Order` frame with the same
/// revision, and drawn once both are there; groups of another revision no longer apply. Without
/// grouping nothing is sent. Folding a group is up to the interface, which has all rows.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ListingGroups {
    pub listing: ListingId,
    pub revision: u32,
    /// Top to bottom; the first one starts at row 0.
    pub groups: Vec<ListingGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ListingGroup {
    pub first_row: u32,
    pub label: GroupLabel,
}

/// The interface owns the wording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "by", content = "value", rename_all = "camelCase")]
pub enum GroupLabel {
    Modified(DateRange),
    Kind(FileKind),
    Size(SizeRange),
    /// Tag identifier; `null` for items without a tag.
    Tag(Option<String>),
    /// Upper case letter, or `#` for anything else.
    Initial(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DateRange {
    Future,
    Today,
    Yesterday,
    ThisWeek,
    LastWeek,
    ThisMonth,
    LastMonth,
    ThisYear,
    Earlier,
    Unknown,
}

/// The ranges of File Explorer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SizeRange {
    Empty,
    /// Up to 16 KB.
    Tiny,
    /// Up to 1 MB.
    Small,
    /// Up to 128 MB.
    Medium,
    /// Up to 1 GB.
    Large,
    /// Up to 4 GB.
    Huge,
    Gigantic,
    /// Folders, for example.
    Unknown,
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
        ListingGroups = "browse.groups";
        Locations = "browse.locationsChanged";
    }
}
