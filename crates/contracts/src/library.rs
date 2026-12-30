//! What GoodFiles knows about files beyond the file system: tags, favourites, notes, folder
//! descriptions, remembered views and recent items.

use crate::browse::PathParams;
use crate::{Empty, FileKind, TimestampMs, contract};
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
    /// Whether the sidebar shows it.
    pub sidebar: bool,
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

/// Every item with the tag `from` gets the tag `into`, and `from` is deleted.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct MergeTagsParams {
    pub from: String,
    pub into: String,
}

/// Answer of the commands that change tags or what has them.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct TagChange {
    /// For `library.revertTags`, also after a restart: for as long as `settings.historyDays`
    /// says, or until `library.clearTagChanges`. `null` when nothing changed.
    pub change: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RevertTagsParams {
    pub change: String,
    /// Makes the change again after it was undone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub redo: bool,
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
    /// Whether it is a folder, or was when it was last there. `null` when nothing is known.
    pub folder: Option<bool>,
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
pub struct TaggedItems {
    /// All of them, also those that are not there now. Sizes, dates and whether an item is
    /// there come from `browse.itemDetails`.
    pub items: Vec<ItemRecord>,
    /// Set by `library.setTagView`.
    #[ts(type = "unknown")]
    pub view: Option<serde_json::Value>,
}

/// The view of the page that lists everything with a tag.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SetTagViewParams {
    pub tag: String,
    /// `null` returns to the default.
    #[ts(type = "unknown")]
    pub view: serde_json::Value,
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
pub struct Favorite {
    pub path: String,
    /// As in `ItemRecord`.
    pub folder: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Favorites {
    /// In display order.
    pub items: Vec<Favorite>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SetFavoritesParams {
    /// In display order. What is not here is no longer a favourite.
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecentItem {
    pub path: String,
    pub folder: bool,
    /// By the extension.
    pub kind: FileKind,
    pub opened_ms: TimestampMs,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RecentItems {
    pub items: Vec<RecentItem>,
    /// How many there are without the limit.
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RecentQuery {
    pub limit: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct RecentItemsQuery {
    pub limit: u32,
    /// `true` for folders only, `false` for files only. Without it, both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folders: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ClearRecentParams {
    /// Only what was used last at this time or later. Without it, everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub since_ms: Option<TimestampMs>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct ForgottenRecent {
    /// For `library.restoreRecent`. Kept in memory only, so that nothing of it stays on the
    /// disk, and until `library.clearRecent` or until the user excludes a folder or turns the
    /// setting off. `null` when nothing was forgotten.
    pub forgotten: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RestoreRecentParams {
    pub forgotten: String,
}

/// Folders that the user copied or moved something to, the latest first.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct RecentDestinations {
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaggedItem {
    pub path: String,
    /// By the extension; `folder` for what was a folder when it got the tag.
    pub kind: FileKind,
    pub tagged_ms: TimestampMs,
}

/// What has a tag, also items that are not there now.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TagUse {
    pub tag: String,
    pub items: u32,
    /// How many different folders the items are in.
    pub folders: u32,
    /// Up to two of these folders, the one with the most items first.
    pub main_folders: Vec<String>,
    /// Up to three items that got the tag last, the latest first.
    pub latest: Vec<TaggedItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TagUses {
    /// Every tag, in display order.
    pub tags: Vec<TagUse>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct HiddenFolders {
    pub paths: Vec<String>,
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
    /// Recent items and destinations, frequent folders or the hidden ones.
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
        /// Adds and changes tags, and puts them in this order. Tags that are not in the list
        /// stay, behind the others, so that a window that does not know of a new tag yet cannot
        /// delete it. In the same way, a tag whose identifier was deleted is not made again; only
        /// `library.revertTags` brings it back.
        SetTags = "library.setTags" (TagList) -> TagChange;
        /// Its items lose the tag; the files stay.
        DeleteTag = "library.deleteTag" (TagParams) -> TagChange;
        MergeTags = "library.mergeTags" (MergeTagsParams) -> TagChange;
        AssignItemTags = "library.assignTags" (AssignTags) -> TagChange;
        /// Undoes one change of tags. A tag gets back all that it had: identifier, name, colour,
        /// place in the order and in the sidebar, view and items. What changed since then and
        /// has nothing to do with it stays. Fails with `changed` when that is not possible, and
        /// with `notFound` when the change is no longer kept.
        RevertTags = "library.revertTags" (RevertTagsParams) -> Empty;
        /// Forgets how to undo changes of tags; the tags stay. Goes with `ops.clearJournal`.
        ClearTagChanges = "library.clearTagChanges" (Empty) -> Empty;
        GetTagUses = "library.tagUses" (Empty) -> TagUses;
        /// Everything that has this tag, for the tag page and for searches by tag.
        FindTagged = "library.tagged" (TagParams) -> TaggedItems;
        SetTagView = "library.setTagView" (SetTagViewParams) -> Empty;
        GetRecords = "library.records" (PathsParams) -> ItemRecords;
        /// Records of what is directly in a folder. For `browse`, which sorts and filters by
        /// tag; the interface asks for the rows on screen with `library.records`.
        GetFolderRecords = "library.folderRecords" (PathParams) -> ItemRecords;
        SetItemNote = "library.setNote" (SetNote) -> Empty;
        SetView = "library.setFolderView" (SetFolderView) -> Empty;
        /// Returns every folder to the default view.
        ClearViews = "library.clearFolderViews" (Empty) -> Empty;
        GetFavorites = "library.favorites" (Empty) -> Favorites;
        SetFavorites = "library.setFavorites" (SetFavoritesParams) -> Empty;
        /// Empty while the setting `settings.keepRecent` is off, like `library.frequent`.
        GetRecent = "library.recent" (RecentItemsQuery) -> RecentItems;
        RecordOpened = "library.recordOpened" (PathsParams) -> Empty;
        /// Removes single items from the recent ones, the frequent ones and the recent
        /// destinations; the files stay.
        ForgetRecent = "library.forgetRecent" (PathsParams) -> ForgottenRecent;
        /// Undoes `library.forgetRecent`, with the former times and how often a folder was used.
        /// Fails with `notFound` when it is no longer kept.
        RestoreRecent = "library.restoreRecent" (RestoreRecentParams) -> Empty;
        /// Forgets recent items, frequent folders and recent destinations.
        ClearRecent = "library.clearRecent" (ClearRecentParams) -> Empty;
        /// Empty like `library.recent`.
        GetRecentDestinations = "library.recentDestinations" (RecentQuery) -> RecentDestinations;
        /// Folders that are opened often and lately, the most used first.
        GetFrequent = "library.frequent" (RecentQuery) -> RecentItems;
        /// Folders that the user does not want to see among the frequent ones.
        GetHiddenFolders = "library.hiddenFolders" (Empty) -> HiddenFolders;
        SetHiddenFolders = "library.setHiddenFolders" (HiddenFolders) -> Empty;
        GetSavedSearches = "library.savedSearches" (Empty) -> SavedSearches;
        SetSavedSearches = "library.setSavedSearches" (SavedSearches) -> Empty;
        GetSearchHistory = "library.searchHistory" (RecentQuery) -> SearchHistory;
        RecordSearch = "library.recordSearch" (SearchText) -> Empty;
        ForgetSearch = "library.forgetSearch" (SearchText) -> Empty;
        ClearSearchHistory = "library.clearSearchHistory" (Empty) -> Empty;
    }
    events {
        LibraryChanged = "library.changed";
    }
}
