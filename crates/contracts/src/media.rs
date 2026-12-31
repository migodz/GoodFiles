//! Thumbnails, previews and image editing.
//!
//! Pictures never travel as JSON. The interface requests `https://<PICTURE_HOST>/<token>?w=<px>`
//! and the host answers from its cache or decodes on demand.

use crate::{Empty, ErrorInfo, ItemRef, TaskId, TimestampMs, contract};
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
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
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

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Preview {
    None,
    Image {
        url: String,
        width: u32,
        height: u32,
        histogram: Option<Histogram>,
    },
    /// Pages are pictures: `<url>/<page>`.
    Pages {
        url: String,
        count: u32,
        outline: Vec<OutlineItem>,
    },
    Text {
        text: String,
        language: Option<String>,
        truncated: bool,
    },
    Sheet {
        sheets: Vec<Sheet>,
    },
    Media {
        url: String,
        video: bool,
        width: u32,
        height: u32,
        peaks: Vec<f32>,
        cover: Option<String>,
    },
    Archive {
        entries: Vec<ArchiveEntry>,
        truncated: bool,
    },
    Font {
        url: String,
        family: String,
        weights: Vec<u16>,
    },
    Folder {
        items: u32,
        bytes: f64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Histogram {
    pub red: Vec<u32>,
    pub green: Vec<u32>,
    pub blue: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OutlineItem {
    pub title: String,
    pub page: u32,
    pub level: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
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

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PictureParams {
    pub item: ItemRef,
    /// Width and height are at most this, in pixels, and at most 1,024. Small pictures are not
    /// enlarged.
    pub size: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Picture {
    /// `image/jpeg` or `image/png`.
    pub mime: String,
    /// Base64, without line breaks.
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SoundParams {
    pub item: ItemRef,
    /// Where the part begins: 0, or `Sound::end_ms` of the part before.
    pub start_ms: f64,
    /// The part is at most this long. More than five minutes count as five minutes, and what is
    /// not greater than 0 fails with `invalidRequest`.
    pub longest_ms: f64,
    /// As for `media.extractText`, and unique together with those.
    pub extraction: u32,
}

/// A part of the sound of a recording or video, reduced to what is needed to understand speech.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Sound {
    /// A complete WAV file in base64, without line breaks: 16,000 samples of 16 bits per second
    /// and one channel. All channels of the original are mixed.
    pub data: String,
    /// Where the part ends. Unless it is the last one, that is the quietest moment of its last
    /// fifteen seconds, so that no word is cut. A part that is shorter than 30 seconds can end
    /// anywhere.
    pub end_ms: f64,
    /// Whether nothing comes after it. The length that a file tells can be wrong or missing, so
    /// it is not told here.
    pub last: bool,
}

/// `Property::key` of the time when a picture or video was taken. The value is a `Time`.
pub const TAKEN: &str = "taken";

/// A labelled fact about a file, such as the exposure time or the number of pages.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Property {
    /// Message key suffix; the interface owns the label.
    pub key: String,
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

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Properties {
    pub items: Vec<Property>,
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct EditTask {
    pub task: TaskId,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EditProgress {
    pub task: TaskId,
    pub done: u32,
    pub total: u32,
    /// Pictures that could not be saved; their originals are unchanged.
    pub failures: Vec<ErrorInfo>,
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
        GetVisuals = "media.visuals" (ItemsParams) -> Visuals;
        /// Pictures that left the screen before they appeared. WebView2 does not tell the host
        /// that a page has given up a request, so the interface does. Decoding that has not
        /// begun is dropped and the request answered with 404; asking again starts anew.
        Release = "media.release" (ReleaseParams) -> Empty;
        GetPreview = "media.preview" (ItemParams) -> Preview;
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
        /// A reduced picture without the information that the camera added. For `ai`, which gives
        /// it to a model; pages use `media.visuals`. Fails with `unsupported` when the item has
        /// no picture, and with `onlyInCloud` instead of downloading a file.
        GetPicture = "media.picture" (PictureParams) -> Picture;
        /// The sound for `ai`, which gives it to a model part by part. Not for pages: five minutes
        /// have about 13 MB. A part that begins late can take some seconds;
        /// `media.cancelExtraction` ends it. Fails with `unsupported` when the item has no sound,
        /// also when its length is zero, or its format cannot be read, which can depend on the
        /// decoders of Windows; with `corrupt`, also when the contents made the reader crash or
        /// get stuck; with `invalidRequest` when `start_ms` is not before the end; and with
        /// `onlyInCloud` instead of downloading a file.
        GetSound = "media.sound" (SoundParams) -> Sound;
        GetProperties = "media.properties" (ItemParams) -> Properties;
        ApplyEdit = "media.applyEdit" (ApplyImageEdit) -> EditTask;
        /// Keeps the pictures that are already saved.
        CancelEdit = "media.cancelEdit" (EditTask) -> Empty;
        SuggestEdit = "media.suggestEdit" (ItemParams) -> EditSuggestion;
        RestoreOriginal = "media.restoreOriginal" (ItemsParams) -> Empty;
        GetCacheInfo = "media.cacheInfo" (Empty) -> CacheInfo;
        ClearCache = "media.clearCache" (Empty) -> CacheInfo;
    }
    events {
        EditProgress = "media.editProgress";
    }
}
