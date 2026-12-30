//! Thumbnails, previews and image editing.
//!
//! Pictures never travel as JSON. The interface requests `https://<PICTURE_HOST>/<token>` and the
//! host answers from its cache or decodes on demand:
//!
//! - `?w=<px>` asks for a picture that is at least this wide, in pixels of the screen. The answer
//!   may be larger, and is no larger than the original.
//! - Without `w`, the picture has its full size, and an animation moves.
//! - `&edit=<ImageEdit as JSON, percent-encoded>` shows the picture with this edit. Saving uses the
//!   same code, so that the result looks the same. `w` then counts before cropping, so that the
//!   sharpness does not change with the frame.
//!
//! A token belongs to the contents of a file: when the file changes, `media.visuals` and
//! `media.preview` give out another one.

use crate::{Empty, ErrorInfo, FileKind, ItemRef, TaskId, TimestampMs, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Host name of every address in this module. Reserved (RFC 6761), so that it never resolves.
pub const PICTURE_HOST: &str = "thumb.goodfiles.example";

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ItemsParams {
    pub items: Vec<ItemRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ItemParams {
    pub item: ItemRef,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ReleaseParams {
    /// Addresses exactly as they were requested, including the size.
    pub urls: Vec<String>,
}

/// Size and address of a picture; enough to lay out a gallery before decoding anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VisualInfo {
    /// `null` when the item has no picture; the interface draws its type icon.
    pub url: Option<String>,
    /// After applying the orientation stored in the file.
    pub width: u32,
    pub height: u32,
    pub duration_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Visuals {
    /// Same order as the request.
    pub items: Vec<VisualInfo>,
}

/// A request that may take long and can be given up with `media.cancelPreview`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PreviewParams {
    pub item: ItemRef,
    /// Chosen by the caller, unique among the requests of the window that have not been
    /// answered.
    pub request: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct PreviewRequest {
    pub request: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Preview {
    /// Nothing to show but the icon and the properties.
    None,
    Image {
        url: String,
        width: u32,
        height: u32,
        /// Moves when it is shown at full size.
        animated: bool,
        /// The edit that was saved last, when the original is kept. `media.restoreOriginal`
        /// brings it back.
        edited: Option<ImageEdit>,
    },
    /// Pages are pictures: `<url>/<page>`, from 1, with `?w=<px>`.
    Pages {
        url: String,
        /// Width and height of every page in points, as it is shown.
        sizes: Vec<(f32, f32)>,
        outline: Vec<OutlineItem>,
    },
    /// A text document or a presentation, without its exact layout.
    Document {
        contents: RichText,
        /// Picture of the first page, when the file contains one.
        cover: Option<VisualInfo>,
    },
    Text {
        /// The first 2 MB.
        text: String,
        /// Name of the programming or data language, such as `json`.
        language: Option<String>,
        /// Such as `UTF-8` or `gb18030`.
        encoding: String,
        /// Lines in the whole file; `null` when it is too long to count.
        lines: Option<u32>,
        truncated: bool,
        /// Markdown as it is meant to look.
        formatted: Option<RichText>,
    },
    Sheets {
        sheets: Vec<Sheet>,
    },
    Media {
        /// For a player, which asks for parts of the file.
        url: String,
        video: bool,
        width: u32,
        height: u32,
        duration_ms: f64,
        /// Album cover, or a picture from the video.
        cover: Option<VisualInfo>,
        subtitles: Vec<Subtitles>,
    },
    Archive {
        /// The first 10,000.
        entries: Vec<ArchiveEntry>,
        truncated: bool,
        total_items: u32,
        /// Once extracted.
        total_bytes: f64,
        /// Extracting needs a password.
        encrypted: bool,
    },
    Font {
        /// For `@font-face`.
        url: String,
        family: String,
        /// Such as "Semibold Italic".
        style: String,
        /// One for an ordinary font; the lowest and the highest of a variable one.
        weights: Vec<u16>,
    },
    /// The folder itself. `media.folderSize` counts everything inside.
    Folder {
        folders: u32,
        files: u32,
    },
}

/// Text with its structure. The interface draws it with its own fonts and colors.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct RichText {
    /// At most 3,000.
    pub blocks: Vec<Block>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Block {
    Heading {
        /// 1 to 6.
        level: u8,
        text: Vec<Span>,
    },
    Paragraph {
        text: Vec<Span>,
    },
    ListItem {
        /// Depth, from 0.
        level: u8,
        /// Number as it is shown, such as `2.`; `null` for a bullet.
        number: Option<String>,
        /// `null` when it is not a task.
        done: Option<bool>,
        text: Vec<Span>,
    },
    Quote {
        text: Vec<Span>,
    },
    Code {
        text: String,
        language: Option<String>,
    },
    Table {
        /// The first row is a heading.
        header: bool,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Picture {
        visual: VisualInfo,
        description: String,
    },
    Rule,
    /// What follows is on this page or slide, from 1.
    Page {
        number: u32,
    },
}

/// A piece of text in one style.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
    /// Address on the web. Links to anything else are left out.
    pub link: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OutlineItem {
    pub title: String,
    pub page: u32,
    /// Depth, from 0.
    pub level: u8,
}

/// A sheet with its first 200 rows; `media.sheetRows` returns more.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub name: String,
    pub total_rows: u32,
    /// At most 200 are read.
    pub total_columns: u32,
    pub rows: Vec<Vec<SheetCell>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct SheetCell {
    /// As the program shows it.
    pub text: String,
    /// For the sum of a selection.
    pub number: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SheetQuery {
    pub item: ItemRef,
    /// Position in `Preview::Sheets`, from 0.
    pub sheet: u32,
    /// Number of rows to pass over.
    pub offset: u32,
    /// At most 200 are returned.
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SheetRows {
    pub rows: Vec<Vec<SheetCell>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PageParams {
    pub item: ItemRef,
    /// From 1.
    pub page: u32,
}

/// Text that lies on the picture of a page, so that it can be selected.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PageText {
    /// In reading order.
    pub lines: Vec<TextLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct TextLine {
    pub text: String,
    pub area: Area,
    /// Clockwise, in degrees, around the top left corner of the area; 0 for ordinary text.
    pub angle: f32,
}

/// Part of a page, relative to its width and height.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FindParams {
    pub item: ItemRef,
    pub request: u32,
    /// Letter case does not matter.
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Matches {
    /// In reading order, at most 1,000.
    pub items: Vec<PageMatch>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PageMatch {
    pub page: u32,
    /// More than one when the match continues on the next line.
    pub areas: Vec<Area>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Subtitles {
    /// Of the file beside the video, or the language of a track inside.
    pub name: String,
    pub language: Option<String>,
    pub cues: u32,
    /// WebVTT, for `<track>`.
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Waveform {
    /// Loudest value in equal parts of the duration, 0 to 1. 400 of them.
    pub peaks: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct KeyFrames {
    /// Evenly distributed, at most 8.
    pub items: Vec<KeyFrame>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct KeyFrame {
    pub time_ms: f64,
    pub url: String,
}

/// Everything inside a folder, also below its folders.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
pub struct FolderSize {
    pub folders: u32,
    pub files: u32,
    pub bytes: f64,
    /// Folders that could not be read.
    pub skipped: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct FolderSizeProgress {
    pub request: u32,
    /// Counted so far.
    pub size: FolderSize,
}

/// What lies on top in the picture of a folder.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct FolderCovers {
    /// Same order as the request.
    pub items: Vec<FolderCover>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct FolderCover {
    /// The three files changed last that can be shown: pictures first, then documents, then
    /// others. Fewer when the folder has fewer.
    pub files: Vec<CoverFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CoverFile {
    pub name: String,
    pub kind: FileKind,
    pub visual: VisualInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct HistogramParams {
    pub item: ItemRef,
    pub edit: Option<ImageEdit>,
}

/// Number of pixels for each of 256 values, relative to the highest number, 0 to 1.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Histogram {
    pub red: Vec<f32>,
    pub green: Vec<f32>,
    pub blue: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntry {
    pub path: String,
    pub folder: bool,
    pub size: f64,
    pub modified_ms: Option<TimestampMs>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ExtractTextParams {
    pub item: ItemRef,
    /// Chosen by the caller, unique among the extractions that have not been answered; see
    /// `media.cancelExtraction`.
    pub extraction: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct Extraction {
    pub extraction: u32,
}

/// All text of a document, for the content index. `Preview` holds what the interface shows.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ExtractedText {
    /// In reading order, without empty ones. None at all when the document holds only
    /// pictures, such as a scan. In a sheet every row is a paragraph, in plain text every
    /// line. Those above 16 KB are divided, at white space where there is some.
    pub paragraphs: Vec<Paragraph>,
    /// The document has more than 16 MB of text or 200,000 paragraphs; the rest is left out.
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Paragraph {
    pub text: String,
    /// Page on which the paragraph begins, slide or sheet, from 1. `null` when the file does
    /// not tell: plain text has no pages, and a text document has them only when the program
    /// that saved it noted its page breaks. Never estimated.
    pub page: Option<u32>,
}

/// A labelled fact about a file, such as the exposure time or the number of pages.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Property {
    pub key: PropertyKey,
    pub value: PropertyValue,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum PropertyValue {
    Text(String),
    Number(f64),
    Bytes(f64),
    DurationMs(f64),
    Time(TimestampMs),
    Dimensions { width: u32, height: u32 },
}

/// The interface owns the labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PropertyKey {
    Title,
    Author,
    Dimensions,
    /// Dots per inch.
    Resolution,
    ColorSpace,
    DateTaken,
    CameraMaker,
    CameraModel,
    Lens,
    /// The number after `f/`.
    Aperture,
    /// In seconds.
    ExposureTime,
    Iso,
    /// In millimetres.
    FocalLength,
    /// Degrees, positive to the north.
    Latitude,
    /// Degrees, positive to the east.
    Longitude,
    Duration,
    VideoCodec,
    AudioCodec,
    FramesPerSecond,
    /// Bits per second.
    BitRate,
    /// In hertz.
    SampleRate,
    Channels,
    Album,
    Artist,
    Track,
    Year,
    Genre,
    Pages,
    Slides,
    Sheets,
    Words,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PropertiesParams {
    /// At most 200.
    pub items: Vec<ItemRef>,
    /// Only these, such as those of the visible columns. Empty means all.
    pub keys: Vec<PropertyKey>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct Properties {
    pub items: Vec<Property>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PropertiesOfItems {
    /// Same order as the request; without entries for a file that cannot be read.
    pub items: Vec<Properties>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageEdit {
    /// Clockwise quarter turns, 0 to 3.
    pub quarter_turns: u8,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    /// Degrees, -45 to 45.
    pub straighten: f32,
    /// Perspective correction, -1 to 1.
    pub perspective_x: f32,
    pub perspective_y: f32,
    /// Relative to the turned and straightened picture, 0 to 1.
    pub crop: Option<Crop>,
    pub output_width: Option<u32>,
    pub output_height: Option<u32>,
    pub adjust: Adjustments,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Every value from -1 to 1; 0 leaves the picture unchanged.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct Adjustments {
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    pub temperature: f32,
    pub tint: f32,
    pub vibrance: f32,
    pub saturation: f32,
    pub sharpen: f32,
    pub denoise: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SaveMode {
    /// Replaces the file and keeps the original for `media.restoreOriginal`.
    Replace,
    Copy,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ApplyImageEdit {
    pub items: Vec<ItemRef>,
    pub edit: ImageEdit,
    pub mode: SaveMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ImageFormat {
    Jpeg,
    Png,
    Tiff,
}

/// Saves copies beside the originals.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConvertImages {
    pub items: Vec<ItemRef>,
    pub format: ImageFormat,
    /// 1 to 100, for `jpeg`.
    pub quality: u8,
    /// Camera, date and place.
    pub keep_metadata: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct EditTask {
    pub task: TaskId,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EditProgress {
    pub task: TaskId,
    pub done: u32,
    pub total: u32,
    /// Pictures that could not be saved; their originals are unchanged. The first 100.
    pub failures: Vec<ErrorInfo>,
    pub failed: u32,
    /// Paths of the files that were written, at most 100.
    pub saved: Vec<String>,
    /// Nothing follows, also after `media.cancelEdit`.
    pub finished: bool,
}

/// Values suggested by the "automatic" button.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EditSuggestion {
    pub adjust: Adjustments,
    pub straighten: f32,
    pub crops: Vec<Crop>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CacheInfo {
    pub bytes: f64,
    pub limit_bytes: f64,
}

contract! {
    commands {
        /// Reads only the beginning of each file, for at most 200 items. Pictures whose size
        /// cannot be read have width and height 0.
        GetVisuals = "media.visuals" (ItemsParams) -> Visuals;
        GetFolderCovers = "media.folderCovers" (ItemsParams) -> FolderCovers;
        /// Pictures that left the screen before they appeared. WebView2 does not tell the host
        /// that a page has given up a request, so the interface does. Decoding that has not
        /// begun is dropped and the request answered with 404; asking again starts anew.
        Release = "media.release" (ReleaseParams) -> Empty;
        /// Fails with `onlyInCloud` for a file that would have to be downloaded, and with
        /// `corrupt` or `passwordRequired` when nothing can be shown.
        GetPreview = "media.preview" (PreviewParams) -> Preview;
        /// The request then fails with `cancelled` within 200 ms. Has no effect on one that has
        /// not arrived yet.
        CancelPreview = "media.cancelPreview" (PreviewRequest) -> Empty;
        GetSheetRows = "media.sheetRows" (SheetQuery) -> SheetRows;
        GetPageText = "media.pageText" (PageParams) -> PageText;
        FindInPages = "media.findInPages" (FindParams) -> Matches;
        GetWaveform = "media.waveform" (PreviewParams) -> Waveform;
        GetKeyFrames = "media.keyFrames" (PreviewParams) -> KeyFrames;
        GetHistogram = "media.histogram" (HistogramParams) -> Histogram;
        /// Counts everything inside a folder. Emits `media.folderSizeProgress` while it takes
        /// longer than 300 ms.
        GetFolderSize = "media.folderSize" (PreviewParams) -> FolderSize;
        /// For the content index of `search`, not for the interface: works in the background at
        /// low priority, two files at a time, while others wait.
        ///
        /// These failures stay until the file changes: `passwordRequired`, `unsupported` for
        /// formats without text, `tooLarge` for a file too large to be opened, and `corrupt`,
        /// also when the contents made the reader crash or get stuck. Others may pass, such as
        /// `offline` when the location does not answer. A file in the cloud is not downloaded
        /// and fails with `onlyInCloud`.
        ExtractText = "media.extractText" (ExtractTextParams) -> ExtractedText;
        /// The extraction then fails with `cancelled` within 200 ms, also when it still waits for
        /// others. Has no effect on a request that has not arrived yet, so a caller that cancels
        /// right after asking repeats this until the extraction is answered.
        CancelExtraction = "media.cancelExtraction" (Extraction) -> Empty;
        GetProperties = "media.properties" (PropertiesParams) -> PropertiesOfItems;
        /// Fails with `unsupported` for a format that cannot be written, such as RAW, unless a
        /// copy is saved, which then is a JPEG.
        ApplyEdit = "media.applyEdit" (ApplyImageEdit) -> EditTask;
        /// Progress arrives as `media.editProgress`, as for `media.applyEdit`.
        Convert = "media.convert" (ConvertImages) -> EditTask;
        /// Keeps the pictures that are already saved.
        CancelEdit = "media.cancelEdit" (EditTask) -> Empty;
        SuggestEdit = "media.suggestEdit" (ItemParams) -> EditSuggestion;
        RestoreOriginal = "media.restoreOriginal" (ItemsParams) -> Empty;
        GetCacheInfo = "media.cacheInfo" (Empty) -> CacheInfo;
        ClearCache = "media.clearCache" (Empty) -> CacheInfo;
    }
    events {
        EditProgress = "media.editProgress";
        FolderSizeProgress = "media.folderSizeProgress";
    }
}
