//! Name, pinyin, attribute and content search, and the index behind it.

use crate::browse::ChineseCollation;
use crate::{Empty, ErrorInfo, FileKind, ListingId, TimestampMs, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchFilters {
    /// Search below this folder only. Folders that the user excluded are never searched, also
    /// when one of them is named here: it has no results then.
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

/// Which query is meant. Whoever asks picks the numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
pub struct QueryId {
    /// A place that shows results, such as a search page or the command bar; unique within its
    /// window. The interface uses numbers below 1,000. Modules of the host use the others, a
    /// different one for each piece of work.
    pub session: u32,
    /// Grows with every query of the session. A query replaces those with smaller numbers, and
    /// one that arrives after its successor is dropped, whatever the order of arrival. Starts
    /// at the current time in seconds, so that it also grows when the page is loaded again.
    pub number: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SearchParams {
    pub id: QueryId,
    pub text: String,
    pub scope: SearchScope,
    pub filters: SearchFilters,
    pub sort: SearchSort,
    /// Has no effect on `SearchSort::Relevance`, which is always best first.
    pub descending: bool,
    pub collation: ChineseCollation,
    /// Leaves out this many from the start of the order. 0 unless the user scrolls further
    /// down. That is a new query of the session; one with the same `within` goes on with what
    /// was read of a folder outside the index, and reads it again when that was more than ten
    /// seconds ago. While `more` is set, items can still move from one part of the order to
    /// another, so ask for the parts on screen again when it is not.
    pub offset: u32,
    /// How many are returned from there on, 200 at most.
    pub limit: u32,
}

/// Items without the property come last in both directions. Equal ones are sorted by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SearchSort {
    /// How well the name or the text matches.
    Relevance,
    Name,
    Modified,
    Size,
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
    /// First letters of Latin words, such as `gfs` for `GoodFilesSetup`.
    WordInitials,
    /// Sounds that people do not tell apart, or other characters of the same sound.
    SimilarSound,
    /// With typing errors, with something left out, or with other symbols between the words.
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

/// The answer to a query. It does not wait for what takes longer: reading a folder outside the
/// index, or looking for similar names when few match as typed. More results follow then as
/// `search.resultsChanged`, sent to the window that asked, at most five times a second, each
/// replacing the one before. Similar names come after all others, whatever the order, and so move
/// none of them.
/// Results of the event can overtake the answer, which is out of date then.
///
/// A query that is replaced or cancelled before its answer fails with `cancelled`. After that,
/// or after the answer, a replaced or cancelled query sends nothing any more.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub id: QueryId,
    pub hits: Vec<SearchHit>,
    /// All matches, not only the ones returned.
    pub total: u32,
    pub elapsed_ms: f64,
    /// More results of this query follow. Nothing found is final only when this is false.
    pub more: bool,
    /// Some of the names or contents searched are not completely indexed yet. The same query
    /// finds more once `search.indexStatusChanged` says that they are.
    pub incomplete: bool,
    /// Set while a folder outside the index is being read. `null` in the last results.
    pub reading: Option<SearchProgress>,
    /// Folders that could not be read while this query looked through a folder outside the
    /// index, for example without permission. Their items are missing.
    pub skipped: u32,
    /// Reading a folder outside the index stopped early; the results so far stay valid.
    pub error: Option<ErrorInfo>,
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
    /// By the user, before all of it was indexed. What is indexed can be searched.
    Paused,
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
    /// Estimate from 0 to 1 while the state is `building`, if there is one.
    pub progress: Option<f64>,
    pub updated_ms: Option<TimestampMs>,
    /// Minutes between checks for changes. `null` when changes arrive at once.
    pub check_minutes: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    pub locations: Vec<IndexedLocation>,
    /// Folders left out, with everything below them.
    pub excluded: Vec<String>,
    /// Documents whose contents are still to be read.
    pub pending_contents: u32,
    /// By the user, see `search.pauseIndexing`. Stays so after a restart.
    pub paused: bool,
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct IndexPause {
    pub paused: bool,
}

contract! {
    commands {
        Search = "search.query" (SearchParams) -> SearchResults;
        /// Ends a query and all before it in its session. Succeeds as well when it has ended or
        /// is not known yet. Closing the window ends all of them.
        CancelSearch = "search.cancel" (QueryId) -> Empty;
        MatchTextList = "search.matchTexts" (MatchTexts) -> TextMatches;
        HighlightListing = "search.highlightListing" (ListingHighlights) -> Highlights;
        GetIndexStatus = "search.indexStatus" (Empty) -> IndexStatus;
        SetIndexLocations = "search.setLocations" (IndexLocations) -> Empty;
        RebuildIndex = "search.rebuild" (RebuildParams) -> Empty;
        /// While paused, no files are read and changes are not followed; afterwards they are
        /// caught up with. A rebuild ends the pause.
        PauseIndexing = "search.pauseIndexing" (IndexPause) -> Empty;
    }
    events {
        SearchResults = "search.resultsChanged";
        IndexStatus = "search.indexStatusChanged";
    }
}
