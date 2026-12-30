//! What GoodFiles knows about files beyond the file system: tags, favourites, notes, folder
//! descriptions, remembered views and recent items.

use crate::browse::PathParams;
use crate::{Empty, TimestampMs, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TagColor {
    Amber,
    Green,
    Rose,
    Blue,
    Violet,
    Gray,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Tag {
    pub id: String,
    pub name: String,
    pub color: TagColor,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TagList {
    /// In display order.
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AssignTags {
    pub paths: Vec<String>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TagParams {
    pub tag: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PathsParams {
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct ItemRecord {
    pub path: String,
    /// Tag identifiers.
    pub tags: Vec<String>,
    /// Note on a file, or description of a folder.
    pub note: Option<String>,
    /// View remembered for a folder, owned by the interface.
    #[ts(type = "unknown")]
    pub view: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ItemRecords {
    /// Only items that have something stored.
    pub items: Vec<ItemRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SetNote {
    pub path: String,
    /// Empty removes the note.
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SetFolderView {
    pub path: String,
    /// `null` returns to the default.
    #[ts(type = "unknown")]
    pub view: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Favorites {
    /// In display order.
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecentItem {
    pub path: String,
    pub folder: bool,
    pub opened_ms: TimestampMs,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RecentItems {
    pub items: Vec<RecentItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RecentQuery {
    pub limit: u32,
}

/// A search that the user keeps, for example in the sidebar.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SavedSearch {
    pub id: String,
    pub name: String,
    /// Owned by the interface.
    #[ts(type = "unknown")]
    pub query: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SavedSearches {
    /// In display order.
    pub searches: Vec<SavedSearch>,
}

/// What was searched for, the latest first and nothing twice.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SearchHistory {
    pub texts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SearchText {
    pub text: String,
}

/// Stored information changed; reload what is on screen.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct LibraryChanged {
    pub tags: bool,
    pub favorites: bool,
    /// Recent items or frequent folders.
    pub recent: bool,
    /// Saved searches or the search history.
    pub searches: bool,
    /// Items whose record changed, at most 200.
    pub paths: Vec<String>,
    /// More records changed than `paths` holds.
    pub more: bool,
}

contract! {
    commands {
        GetTags = "library.tags" (Empty) -> TagList;
        SetTags = "library.setTags" (TagList) -> Empty;
        AssignItemTags = "library.assignTags" (AssignTags) -> Empty;
        /// Everything that has this tag, for the tag page and for searches by tag.
        FindTagged = "library.tagged" (TagParams) -> ItemRecords;
        GetRecords = "library.records" (PathsParams) -> ItemRecords;
        /// Records of what is directly in a folder. For `browse`, which sorts and filters by
        /// tag; the interface asks for the rows on screen with `library.records`.
        GetFolderRecords = "library.folderRecords" (PathParams) -> ItemRecords;
        SetItemNote = "library.setNote" (SetNote) -> Empty;
        SetView = "library.setFolderView" (SetFolderView) -> Empty;
        GetFavorites = "library.favorites" (Empty) -> Favorites;
        SetFavorites = "library.setFavorites" (Favorites) -> Empty;
        GetRecent = "library.recent" (RecentQuery) -> RecentItems;
        RecordOpened = "library.recordOpened" (PathsParams) -> Empty;
        /// Removes single items from the recent and the frequent ones; the files stay.
        ForgetRecent = "library.forgetRecent" (PathsParams) -> Empty;
        /// Forgets the recent and the frequent ones.
        ClearRecent = "library.clearRecent" (Empty) -> Empty;
        /// Folders that are opened often and lately, the most used first.
        GetFrequent = "library.frequent" (RecentQuery) -> RecentItems;
        GetSavedSearches = "library.savedSearches" (Empty) -> SavedSearches;
        SetSavedSearches = "library.setSavedSearches" (SavedSearches) -> Empty;
        GetSearchHistory = "library.searchHistory" (RecentQuery) -> SearchHistory;
        RecordSearch = "library.recordSearch" (SearchText) -> Empty;
        ClearSearchHistory = "library.clearSearchHistory" (Empty) -> Empty;
    }
    events {
        LibraryChanged = "library.changed";
    }
}
