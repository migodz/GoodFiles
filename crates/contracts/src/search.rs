//! Name, pinyin, attribute and content search, and the index behind it.

use crate::{Empty, FileKind, ListingId, TimestampMs, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchFilters {
    /// Search below this folder only.
    pub within: Option<String>,
    pub kinds: Vec<FileKind>,
    pub extensions: Vec<String>,
    pub tags: Vec<String>,
    pub modified_after_ms: Option<TimestampMs>,
    pub modified_before_ms: Option<TimestampMs>,
    pub min_bytes: Option<f64>,
    pub max_bytes: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SearchScope {
    Names,
    Contents,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SearchParams {
    /// Replaces the running query of the same session, so stale results never arrive.
    pub session: u32,
    pub text: String,
    pub scope: SearchScope,
    pub filters: SearchFilters,
    pub order: SearchOrder,
    /// Opposite of the usual direction, which is best, newest, largest and A first.
    pub reversed: bool,
    pub limit: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SearchOrder {
    /// How well the name or the text matches.
    Relevance,
    Name,
    Modified,
    Size,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct SearchSession {
    pub session: u32,
}

/// How the text matched, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MatchMethod {
    Exact,
    Prefix,
    Substring,
    PinyinFull,
    PinyinInitials,
    PinyinMixed,
    Fuzzy,
    Content,
}

/// Half-open range in UTF-16 units, which is how JavaScript indexes strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TextRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub path: String,
    pub name: String,
    pub kind: FileKind,
    pub size: Option<f64>,
    pub modified_ms: Option<TimestampMs>,
    pub method: MatchMethod,
    pub highlights: Vec<TextRange>,
    /// Matching passage, for content search.
    pub excerpt: Option<Excerpt>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Excerpt {
    pub text: String,
    pub highlights: Vec<TextRange>,
    pub page: Option<u32>,
}

/// The answer to a query. For a folder outside the index the first answer comes at once, and
/// more results follow as `search.resultsChanged`, sent to the window that asked, while its
/// files are read; each of them replaces the one before.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub session: u32,
    pub hits: Vec<SearchHit>,
    pub total: u32,
    pub elapsed_ms: f64,
    /// Some locations are still being indexed.
    pub incomplete: bool,
    /// Set while a folder outside the index is being read. `null` in the last results.
    pub reading: Option<SearchProgress>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SearchProgress {
    /// Files and folders looked at so far. Their total number is unknown.
    pub items: u32,
    /// The folder that is being read.
    pub folder: String,
}

/// Matches short lists that are not files: commands, settings, folders to move to.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct MatchTexts {
    pub text: String,
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TextMatches {
    /// Best first.
    pub matches: Vec<TextMatch>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TextMatch {
    pub candidate: u32,
    pub method: MatchMethod,
    pub highlights: Vec<TextRange>,
}

/// Highlights for the rows of a filtered listing.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ListingHighlights {
    pub listing: ListingId,
    /// The filter text of the view.
    pub text: String,
    pub entries: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Highlights {
    pub ranges: Vec<Vec<TextRange>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IndexState {
    NotIndexed,
    Building,
    Ready,
    Offline,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IndexedLocation {
    pub path: String,
    pub enabled: bool,
    pub state: IndexState,
    pub items: u32,
    pub updated_ms: Option<TimestampMs>,
    /// Whether changes arrive at once or by periodic checks.
    pub live: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    pub locations: Vec<IndexedLocation>,
    /// Folders left out, with everything below them.
    pub excluded: Vec<String>,
    /// Documents whose contents are still to be read.
    pub pending_contents: u32,
    pub disk_bytes: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct IndexLocations {
    pub paths: Vec<String>,
    pub excluded: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RebuildParams {
    /// Locations to index again. Empty means all.
    pub paths: Vec<String>,
}

contract! {
    commands {
        Search = "search.query" (SearchParams) -> SearchResults;
        /// Ends the query of a session. Closing the window does so as well.
        CancelSearch = "search.cancel" (SearchSession) -> Empty;
        MatchTextList = "search.matchTexts" (MatchTexts) -> TextMatches;
        HighlightListing = "search.highlightListing" (ListingHighlights) -> Highlights;
        GetIndexStatus = "search.indexStatus" (Empty) -> IndexStatus;
        SetIndexLocations = "search.setLocations" (IndexLocations) -> Empty;
        RebuildIndex = "search.rebuild" (RebuildParams) -> Empty;
    }
    events {
        SearchResults = "search.resultsChanged";
        IndexStatus = "search.indexStatusChanged";
    }
}
