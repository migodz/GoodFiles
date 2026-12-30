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
    /// Folders that are left out with everything below them, such as a read-only location when
    /// looking for a folder to move to.
    #[serde(default)]
    pub outside: Vec<String>,
    /// Items that are left out themselves, such as the folder that the items to move are in.
    /// What is below them is found all the same.
    #[serde(default)]
    pub without: Vec<String>,
    /// Also hidden items, and those in hidden folders. What is in `within` counts as hidden
    /// only when it is so below that folder.
    #[serde(default)]
    pub show_hidden: bool,
    /// Also items that are both hidden and system, and those in such folders. Has no effect
    /// unless `show_hidden` is set.
    #[serde(default)]
    pub show_protected: bool,
    pub kinds: Vec<FileKind>,
    pub extensions: Vec<String>,
    /// Ids of tags. Items with one of them are enough; empty means any item.
    pub tags: Vec<String>,
    /// Ids of tags. Items with one of them are left out.
    #[serde(default)]
    pub without_tags: Vec<String>,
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
    /// What the user typed, conditions such as `ext:pdf` included. Without words, all items that
    /// meet the conditions and pass the filters are found, the newest first when the order is
    /// by relevance. Without conditions and filters as well, nothing is; `show_hidden` and
    /// `show_protected` do not count as filters.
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
    /// In the order of `FileKind`, as in a folder.
    Kind,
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
/// none of them. The recycle bin and what is in it are never found.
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
    /// Conditions in the text that are not understood, as they were typed, such as
    /// `date:soon`. They have no effect, so that nothing jumps while one is typed.
    pub ignored: Vec<String>,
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

/// Asks how a name on the screen was matched by its sound.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ReadingParams {
    /// The text that was searched for, as in `SearchParams`.
    pub text: String,
    /// The name that was found.
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Readings {
    /// The Chinese characters that were found by their sound, in the order of the name. Empty
    /// when the name matches in another way or not at all.
    pub characters: Vec<CharacterReading>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CharacterReading {
    pub character: String,
    /// Where it is in the name.
    pub range: TextRange,
    /// The reading that was meant, with its tone, such as `xiàng`. Of several that are spelled
    /// alike, the usual one.
    pub pinyin: String,
    /// The letters of `pinyin` that were typed, or that the letters typed stand for. Empty
    /// when another character of the same sound was typed.
    pub highlights: Vec<TextRange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum IndexState {
    NotIndexed,
    /// Read for the first time.
    Building,
    /// Read from the start after `search.rebuild`. `ready` afterwards.
    Rebuilding,
    /// By the user, before all of it was indexed. What is indexed can be searched.
    Paused,
    /// Complete, and read again to catch up with changes that were missed, for example while
    /// GoodFiles was closed. Pausing leads back to `ready`; `IndexStatus::paused` tells the
    /// difference.
    Updating,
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
    /// Estimate from 0 to 1 while the state is `building`, `rebuilding` or `updating`, if there
    /// is one.
    pub progress: Option<f64>,
    pub updated_ms: Option<TimestampMs>,
    /// Minutes between checks for changes. `null` when changes arrive at once.
    pub check_minutes: Option<u32>,
    /// The outermost location that contains this one and is switched on. This one is indexed
    /// with it and has its state, also when it is switched off itself; its items are counted
    /// there, so `items` is 0. Leave this location out when adding up items or progress.
    pub part_of: Option<String>,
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

/// Replaces all locations and excluded folders.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct IndexLocations {
    pub locations: Vec<IndexLocation>,
    pub excluded: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct IndexLocation {
    pub path: String,
    /// A location that is switched off stays in the list. Its index is deleted, unless it is
    /// part of another location that is switched on.
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EstimateParams {
    /// Locations that may be indexed.
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct IndexEstimates {
    /// For each path, about how many minutes it takes until all names in it can be searched, 1
    /// at least. The contents of documents follow in the background and are not included.
    /// `null` when the location cannot be read.
    pub minutes: Vec<Option<u32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RebuildParams {
    /// Locations to index again. Empty means all. Fails with `notFound` when one is not
    /// switched on.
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
        /// For the item whose details are shown, not for every row.
        GetReadings = "search.readings" (ReadingParams) -> Readings;
        GetIndexStatus = "search.indexStatus" (Empty) -> IndexStatus;
        /// Fails with `invalidRequest` and changes nothing when a path is not absolute. One that
        /// does not exist is accepted and is `offline`, since it may be on a drive that is not
        /// connected.
        SetIndexLocations = "search.setLocations" (IndexLocations) -> Empty;
        /// Reads a part of each location, which takes up to five seconds for all of them. Does
        /// not change the index. Ends early with `cancelled` when the window asks again, changes
        /// the locations or is closed.
        EstimateIndexing = "search.estimateIndexing" (EstimateParams) -> IndexEstimates;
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
