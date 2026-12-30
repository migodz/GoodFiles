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
