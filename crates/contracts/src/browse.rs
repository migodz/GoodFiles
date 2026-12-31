//! Folder contents, drives and locations.

use crate::library::PathsParams;
use crate::media::ItemsParams;
use crate::{Empty, ErrorInfo, FileKind, ItemRef, ListingId, TimestampMs, contract};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SizeRange {
    /// Below 1 MB, also empty files.
    Small,
    /// Below 100 MB.
    Medium,
    /// Below 1 GB.
    Large,
    Huge,
    /// Folders, for example.
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OpenListingParams {
    /// As the user may type it: also with quotation marks, `~`, `%VARIABLES%`, or a location of
    /// Windows such as `shell:Downloads`.
    pub path: String,
    pub view: ViewSpec,
    /// Reads the folder with administrator rights through `ops.readProtected`, after
    /// `accessDenied` and only when the user asks for it. Windows asks for permission at every
    /// reading, so changes appear only with `browse.refresh`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub elevated: bool,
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
    /// The path of the folder and the name of an item do not lead to the item; ask
    /// `browse.itemPaths` instead. So it is in a library, in the list of network computers and
    /// on a phone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub is_virtual: bool,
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

/// The connection to a location was lost or is back, while its listing is open. Rows follow
/// when they differ from those on screen.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ListingSource {
    pub listing: ListingId,
    /// As in `ListingOpened`; `null` when the rows are current again.
    pub cached_at_ms: Option<TimestampMs>,
}

/// Adds up files and folders with everything inside. Links are counted, not followed. A file
/// with several names counts once for each of them, as in File Explorer.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct MeasureItems {
    /// Number chosen by the interface, unique in the window.
    pub measure: u32,
    pub items: Vec<ItemRef>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct MeasureParams {
    pub measure: u32,
}

/// The answer to `browse.measure`, and the sums so far in the event, which is sent several
/// times a second to the window that asked.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub measure: u32,
    pub files: u32,
    /// Folders inside the items, not the items themselves.
    pub folders: u32,
    pub bytes: f64,
    /// Space that is taken on the disk: less for compressed files and files in the cloud.
    pub disk_bytes: f64,
    /// Folders whose contents are missing from the sum, for example for lack of rights.
    pub unreadable: u32,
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
    /// Shows the contents of several folders together. Its path is that of the library file.
    Library,
    /// The files of a Linux distribution on this computer.
    Linux,
    /// A phone or camera; virtual.
    Portable,
}

/// Folders of the user that Windows keeps track of, wherever they are. The interface owns the
/// names, because its language can differ from that of Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum KnownFolder {
    Home,
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub kind: LocationKind,
    /// Which one, for `knownFolder`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub known: Option<KnownFolder>,
    pub path: String,
    pub label: String,
    /// `false` also while `checking`.
    pub online: bool,
    /// Whether it can be reached is not known yet. `browse.locationsChanged` follows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub checking: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ItemState {
    Present,
    /// Moved or deleted: its location is there, and the item is not.
    Missing,
    /// Its location is not connected, or does not answer in time.
    Offline,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ItemDetails {
    pub path: String,
    pub state: ItemState,
    /// By the extension while the item cannot be read, so never `folder` then; `library` knows
    /// what was a folder.
    pub kind: FileKind,
    /// `null` for folders and for items that cannot be read.
    pub size: Option<f64>,
    pub modified_ms: Option<TimestampMs>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ItemDetailsList {
    /// Same order as the request.
    pub items: Vec<ItemDetails>,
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
        /// Answers at once with what is known; `browse.locationsChanged` completes it.
        GetLocations = "browse.locations" (Empty) -> Locations;
        /// For items of a folder with `isVirtual`. Same order as the request; fails with
        /// `notFound` when one of them is gone.
        GetItemPaths = "browse.itemPaths" (ItemsParams) -> PathsParams;
        /// What rows from different folders show: recent items, favourites and items with a tag.
        /// The lists themselves come from `library` without a wait for the disk. Answers within
        /// about two seconds, also when a location does not.
        GetItemDetails = "browse.itemDetails" (PathsParams) -> ItemDetailsList;
        /// Answers when everything is added up; `browse.measureProgress` tells the sums so far.
        Measure = "browse.measure" (MeasureItems) -> Measured;
        /// The measurement ends with `cancelled`, also when it begins only after this. Closing
        /// the window stops its measurements too.
        StopMeasure = "browse.stopMeasure" (MeasureParams) -> Empty;
        /// Deletes the stored contents of network and removable locations.
        ClearCached = "browse.clearCached" (Empty) -> Empty;
        GetFolderSummary = "browse.folderSummary" (PathParams) -> FolderSummary;
        /// Completes a partly typed path in the address field.
        SuggestPaths = "browse.suggestPaths" (PathParams) -> PathSuggestions;
    }
    events {
        ListingProgress = "browse.progress";
        ListingGroups = "browse.groups";
        ListingSource = "browse.sourceChanged";
        Measured = "browse.measureProgress";
        Locations = "browse.locationsChanged";
    }
}
