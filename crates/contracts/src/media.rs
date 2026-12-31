//! Thumbnails, previews and image editing.
//!
//! Pictures never travel as JSON. The interface requests `https://<PICTURE_HOST>/<token>` and the
//! host answers from its cache or decodes on demand:
//!
//! - `?w=<px>` asks for a picture that is at least this wide, in pixels of the screen. The answer
//!   may be larger, and is never enlarged beyond the pixels of the file.
//! - Without `w`, the picture has its full size, and an animation moves.
//! - `&edit=<ImageEdit as JSON, percent-encoded>` shows the picture with this edit, made from
//!   the original if one is kept, see [`ImageEdit`]. Saving uses the same code, so that the
//!   result looks the same. `w` then counts for the whole frame before cropping, so that the
//!   sharpness does not change with the crop. The size after cropping (`outputWidth`) only
//!   counts for saving. Only for `Preview::Image`; of an animation, the first picture.
//!
//! A token belongs to the contents of a file: when the file changes, `media.visuals` and
//! `media.preview` give out another one. Clearing the cache does not end a token. An answer
//! without a picture has one of these statuses:
//!
//! - 400: `w` or `edit` is not valid.
//! - 404: the address is unknown or was released, or the file was changed or removed since. Ask
//!   for another address.
//! - 415: the file cannot be shown, also when that would need its contents from the cloud.
//! - 503: the file cannot be read at the moment: its location does not answer, another
//!   application has it open, or access is denied. The same address may work later.
//!
//! Every answer may be used by the page across origins (`Access-Control-Allow-Origin`). Fonts
//! need nothing else; a `<video>` with subtitles needs `crossorigin="anonymous"`.
//!
//! No command and no address downloads a file whose contents are only in the cloud. The listing
//! tells which files these are (`CLOUD_ONLY`). Thumbnails that are at hand without a download,
//! in the cache or from the program of the cloud service, are shown all the same, and so are
//! cached ones of a location that is not connected.

use crate::{Empty, ErrorInfo, ItemRef, Secret, TaskId, TimestampMs, contract};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Host name of every address in this module. Reserved (RFC 6761), so that it never resolves.
pub const PICTURE_HOST: &str = "thumb.goodfiles.example";

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ItemsParams {
    pub items: Vec<ItemRef>,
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
    /// After applying the orientation stored in the file. When only a thumbnail is at hand, as
    /// for a file in the cloud, just the proportions are right: see `approximate`.
    pub width: u32,
    pub height: u32,
    pub duration_ms: Option<f64>,
    /// Width and height are those of a thumbnail and not to be shown as the size.
    pub approximate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Visuals {
    /// Same order as the request.
    pub items: Vec<VisualInfo>,
}

/// Reading may take long, for example on a slow network. `request` is chosen by the caller,
/// here and in the other parameters that have it: every request of a window has a higher number
/// than the ones before; a page that was loaded anew may begin again. `media.cancelPreview`
/// gives one up.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PreviewParams {
    pub item: ItemRef,
    pub request: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct VisualsParams {
    /// At most 200.
    pub items: Vec<ItemRef>,
    pub request: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct PreviewRequest {
    pub request: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Previewed {
    /// Stands for the contents of the file at this moment. Requests for more of the preview and
    /// `media.applyEdit` carry it, and fail with `changed` when the file has changed since.
    pub version: String,
    pub preview: Preview,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Preview {
    /// Nothing to show but the icon and the properties. Also for folders, see
    /// `browse.folderSummary` and `browse.measure`, and for files that the user excluded from
    /// previews.
    None,
    /// Only a preview program that is installed on this computer can show it; see
    /// `shell.placePreview`.
    Program,
    Image {
        url: String,
        /// Neither is 0.
        width: u32,
        height: u32,
        /// Moves when it is shown at full size.
        animated: bool,
        /// An original is kept, so that it can be restored.
        edited: Option<EditedImage>,
        /// `media.applyEdit` can replace the file. `false` for RAW, animations and files with
        /// several pages or layers, of which only a copy can be saved, and for formats that
        /// cannot be written, such as SVG.
        replaceable: bool,
        /// Of a Photoshop file.
        layers: Option<Layers>,
    },
    /// Pages are pictures: `<url>/<page>`, from 1, with `?w=<px>`. For PDF, and for every other
    /// document whose pages can be drawn as they are printed.
    Pages {
        url: String,
        /// Width and height of every page in points, as it is shown. Of the first 10,000 pages;
        /// more are not shown.
        sizes: Vec<(f32, f32)>,
        /// At most 1,000.
        outline: Vec<OutlineItem>,
    },
    /// A text document or a presentation, without its exact layout.
    Document {
        contents: RichText,
        /// Headings of the whole document, at most 1,000.
        outline: Vec<Heading>,
        /// Picture of the first page, when the file contains one.
        cover: Option<VisualInfo>,
        /// A preview program that is installed on this computer, such as that of Office, can
        /// show it with its layout; see `shell.placePreview`.
        program: bool,
    },
    Text {
        /// The first 1 MB.
        text: String,
        /// Name of the programming or data language, such as `json`.
        language: Option<String>,
        /// Such as `UTF-8` or `gb18030`.
        encoding: String,
        /// Lines in the whole file; `null` when it is too long to count.
        lines: Option<u32>,
        truncated: bool,
        /// Markdown as it is meant to look; `media.richText` returns more.
        formatted: Option<RichText>,
        /// Headings of the whole Markdown file, at most 1,000.
        outline: Vec<Heading>,
    },
    /// `media.sheetCells` returns the contents.
    Sheets { sheets: Vec<Sheet> },
    Media {
        /// For a player, which asks for parts of the file. See above for `crossorigin`.
        url: String,
        video: bool,
        width: u32,
        height: u32,
        duration_ms: f64,
        /// Album cover, or a picture from the video.
        cover: Option<VisualInfo>,
        subtitles: Vec<Subtitles>,
    },
    /// `media.archiveEntries` returns the contents.
    Archive {
        /// At every depth.
        files: u32,
        folders: u32,
        /// Once extracted.
        bytes: f64,
        /// Extracting needs a password.
        encrypted: bool,
        /// Even the names need the password. The numbers are then 0.
        names_encrypted: bool,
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
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Layers {
    /// From the top, at most 200. Groups come before what is inside them.
    pub items: Vec<Layer>,
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Layer {
    pub name: String,
    pub kind: LayerKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum LayerKind {
    Picture,
    Text,
    Shape,
    Group,
    Adjustment,
    /// Another file inside of this one.
    SmartObject,
}

/// Text with its structure. The interface draws it with its own fonts and colors.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct RichText {
    /// At most 200, and not much more than 256 KB of text.
    pub blocks: Vec<Block>,
    /// Position of the first block that follows, for `media.richText`. `null` at the end.
    pub next: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct RichTextQuery {
    pub item: ItemRef,
    /// See [`Previewed::version`], here and in the other queries.
    pub version: String,
    /// Position of the first block, from 0.
    pub from: u32,
    pub request: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Heading {
    pub title: String,
    /// Depth, from 0.
    pub level: u8,
    /// Position of its block.
    pub block: u32,
    /// Page or slide, from 1; `null` when the file does not tell, as in [`Paragraph::page`].
    pub page: Option<u32>,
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
    /// A row of a table; the rows of one table follow each other.
    TableRow {
        /// It begins a table.
        first: bool,
        header: bool,
        /// Cells, at most 50.
        cells: Vec<Vec<Span>>,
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

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Sheet {
    pub name: String,
    /// Up to the last ones with contents.
    pub rows: u32,
    pub columns: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct SheetCell {
    /// As the program shows it.
    pub text: String,
    /// For the sum of a selection.
    pub number: Option<f64>,
}

/// Part of a sheet, at most 200 rows and 50 columns. Here and in the other queries, less is
/// returned when more was asked for, and nothing beyond the end.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SheetQuery {
    pub item: ItemRef,
    pub version: String,
    /// Position in `Preview::Sheets`, from 0, like the next two.
    pub sheet: u32,
    pub first_row: u32,
    pub first_column: u32,
    pub rows: u32,
    pub columns: u32,
    pub request: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SheetCells {
    pub rows: Vec<Vec<SheetCell>>,
}

/// The contents of one folder inside an archive.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ArchiveQuery {
    pub item: ItemRef,
    pub version: String,
    /// With `/` between folders; empty for the archive itself.
    pub folder: String,
    /// Number of entries to pass over.
    pub offset: u32,
    /// At most 200 are returned.
    pub limit: u32,
    /// Only for names that are encrypted.
    pub password: Option<Secret>,
    pub request: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ArchiveEntries {
    /// Folders first, then by name.
    pub entries: Vec<ArchiveEntry>,
    /// Number of entries of this folder.
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PageParams {
    pub item: ItemRef,
    pub version: String,
    /// From 1.
    pub page: u32,
    pub request: u32,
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
    pub version: String,
    pub request: u32,
    /// Letter case does not matter.
    pub text: String,
    /// Number of matches to pass over.
    pub offset: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Matches {
    /// In reading order, at most 200.
    pub items: Vec<PageMatch>,
    /// In the whole document.
    pub total: u32,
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
    /// 5, evenly distributed; fewer of a video that is shorter than 5 seconds.
    pub items: Vec<KeyFrame>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct KeyFrame {
    pub time_ms: f64,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct HistogramParams {
    pub item: ItemRef,
    pub edit: Option<ImageEdit>,
    pub request: u32,
}

/// Number of pixels for each of 256 values, relative to the highest number of the four, 0 to 1.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct Histogram {
    pub red: Vec<f32>,
    pub green: Vec<f32>,
    pub blue: Vec<f32>,
    pub luminance: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntry {
    /// Inside the archive, with `/` between folders, as `ops` takes it for extracting. Entries
    /// that would end up outside the folder they are extracted to are left out, and so are
    /// links. Of several with the same path, the last one counts.
    pub path: String,
    /// Number of files and folders directly inside; `null` for a file.
    pub items: Option<u32>,
    /// Once extracted, for a folder with everything inside.
    pub bytes: f64,
    pub modified_ms: Option<TimestampMs>,
    /// Address of a picture, which is extracted only when the address is requested. `null` for
    /// other files, those above 64 MB and encrypted ones.
    pub url: Option<String>,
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
    /// Not the whole text: the document has more than 16 MB of text or 200,000 paragraphs, is
    /// damaged further on, or takes longer than 120 seconds.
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

/// `Property::key` of the time when a picture or video was taken. The value is a `Time`.
pub const TAKEN: &str = "taken";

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
    /// A camera that does not tell its time zone is taken to be set to that of this computer.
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
    /// 1 to 5.
    Rating,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PropertiesParams {
    /// At most 200.
    pub items: Vec<ItemRef>,
    /// Only these, such as those of the visible columns. Empty means all.
    pub keys: Vec<PropertyKey>,
    pub request: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct Properties {
    pub items: Vec<Property>,
    /// The file could not be read, which is not the same as one without properties. Such as
    /// `onlyInCloud`.
    pub error: Option<ErrorInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PropertiesOfItems {
    /// Same order as the request.
    pub items: Vec<Properties>,
}

/// Everything that is done to a picture, in the order of the fields.
///
/// It always starts from the original, so that saving again and again loses nothing. The
/// original is the one that is kept, see [`EditedImage`], or else the file as it is. An edit
/// describes the whole result: begin with [`EditedImage::edit`] to go on with an earlier one.
///
/// A value outside its range makes the request fail with `invalidRequest`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageEdit {
    /// Clockwise quarter turns, 0 to 3, of the picture as it is shown.
    pub quarter_turns: u8,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    /// Degrees, -45 to 45, clockwise.
    pub straighten: f32,
    /// Perspective correction, -1 to 1. A positive value enlarges the left side.
    pub perspective_x: f32,
    /// A positive value enlarges the top.
    pub perspective_y: f32,
    /// Relative to the frame, 0 to 1. The frame is what straightening and perspective leave
    /// without empty corners: the largest part around the center that has the proportions of
    /// the turned picture. Nothing is enlarged for it, so it has fewer pixels.
    /// `media.editFrame` tells how many.
    pub crop: Option<Crop>,
    /// Pixels after cropping, at most 32,768 and at most 268 million together, or else saving
    /// fails with `tooLarge`. With one of the two the proportions stay. The picture may be
    /// enlarged.
    pub output_width: Option<u32>,
    pub output_height: Option<u32>,
    pub adjust: Adjustments,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// An original that is kept.
///
/// Replacing a file always keeps what it replaces, with one exception: when the file still is
/// what was last saved here, the original of that is kept already. So nothing that another
/// program wrote is ever lost, and a file may have several originals. The latest one counts,
/// and restoring it brings back the one before.
///
/// Originals are kept in the data of the application, apart from the cache, and
/// `media.clearCache` leaves them alone. They are looked up by the contents of the file first,
/// so that they also belong to one that was moved, renamed or copied, and then by its path. Many
/// programs save by putting a new file in the place of the old one, which therefore still counts
/// as the same file. A path is only forgotten when the file is known to have been moved or
/// deleted, such as by `ops`. An original that belongs to something else does no harm, since it
/// can then only be restored as a copy.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EditedImage {
    /// What was done to the original. `null` when another program has changed the file since:
    /// the next edit then starts from the file as it is, and the original can only be restored
    /// as a copy.
    pub edit: Option<ImageEdit>,
    /// Size of the original, as it is shown. While `edit` is not `null`, `&edit={}` shows it.
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EditFrameParams {
    /// Size of the original.
    pub width: u32,
    pub height: u32,
    pub edit: ImageEdit,
}

/// See [`ImageEdit::crop`].
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct EditFrame {
    pub width: u32,
    pub height: u32,
}

/// Every value from -1 to 1; 0 leaves the picture unchanged. A negative `denoise` counts as 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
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

/// What to do with each of the pictures. One that was edited before may have another edit than
/// the next one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EditChange {
    /// Instead of the edit that the picture has.
    Replace { edit: ImageEdit },
    /// Only the adjustments; turns, crop and size stay as they are.
    Adjust { adjust: Adjustments },
    /// Turns and then flips the picture as it is now, with its crop. In quarter turns
    /// clockwise, 0 to 3.
    Turn {
        quarter_turns: u8,
        flip_horizontal: bool,
        flip_vertical: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SaveMode {
    /// Replaces the file and keeps the original, see [`EditedImage`].
    Replace,
    /// Saves a new file beside it, under a name that is free, and leaves the file alone.
    Copy {
        /// `null` for the format of the file, or JPEG when that cannot be written.
        format: Option<ImageFormat>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EditItem {
    pub item: ItemRef,
    /// [`Previewed::version`] when the user has seen the picture large. When the file has
    /// changed since, it stays as it is and fails with `changed`.
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ApplyImageEdit {
    pub items: Vec<EditItem>,
    pub change: EditChange,
    pub mode: SaveMode,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOriginals {
    pub items: Vec<ItemRef>,
    /// Saves all originals of the files beside them, under names that are free, and leaves the
    /// files alone.
    pub as_copy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ImageFormat {
    Jpeg,
    Png,
    Tiff,
}

/// Saves copies of the files as they are, with their edits, beside them and under names that are
/// free. Never replaces a file.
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

/// Sent to the window that started the task, a few times a second at most, and once at the end.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EditProgress {
    pub task: TaskId,
    pub done: u32,
    pub total: u32,
    /// Pictures that could not be saved; their files are unchanged. `media.editResults` tells
    /// the reasons.
    pub failed: u32,
    /// Nothing follows, also after `media.cancelEdit`.
    pub finished: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
pub struct EditResultsQuery {
    pub task: TaskId,
    /// Only the pictures that could not be saved.
    pub failed: bool,
    /// Number of results to pass over.
    pub offset: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EditResults {
    /// In the order of the request, at most 200.
    pub items: Vec<EditResult>,
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EditResult {
    /// Position in the request, from 0.
    pub item: u32,
    /// The files that were written. More than one when several originals were saved as copies.
    pub paths: Vec<String>,
    pub error: Option<ErrorInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct SuggestParams {
    pub item: ItemRef,
    /// Its turns and flips are kept, everything else is suggested anew.
    pub edit: ImageEdit,
    pub request: u32,
}

/// Values suggested by the "automatic" button.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct EditSuggestion {
    pub adjust: Adjustments,
    /// 0 when nothing tells what is level.
    pub straighten: f32,
    /// Relative to the frame that this `straighten` gives, without perspective, so the two
    /// belong together. The best one first.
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
        /// Reads only the beginning of each file. Pictures whose size cannot be read have width
        /// and height 0. For files in the cloud and on locations that are not connected there is
        /// an address and a size only when a thumbnail is at hand, see above.
        GetVisuals = "media.visuals" (VisualsParams) -> Visuals;
        /// Pictures that left the screen before they appeared. WebView2 does not tell the host
        /// that a page has given up a request, so the interface does. Decoding that has not
        /// begun is dropped and the request answered with 404; asking again starts anew.
        Release = "media.release" (ReleaseParams) -> Empty;
        /// Fails with `onlyInCloud` for a file that would have to be downloaded, and with
        /// `corrupt` or `passwordRequired` when nothing can be shown. Only archives take a
        /// password; an encrypted document has to be opened in its own program.
        GetPreview = "media.preview" (PreviewParams) -> Previewed;
        /// The request then fails with `cancelled` within 200 ms, also when it arrives later
        /// than this.
        CancelPreview = "media.cancelPreview" (PreviewRequest) -> Empty;
        /// More of a document or of formatted Markdown.
        GetRichText = "media.richText" (RichTextQuery) -> RichText;
        GetSheetCells = "media.sheetCells" (SheetQuery) -> SheetCells;
        /// Fails with `passwordRequired` when the names are encrypted and the password is
        /// missing or wrong.
        GetArchiveEntries = "media.archiveEntries" (ArchiveQuery) -> ArchiveEntries;
        GetPageText = "media.pageText" (PageParams) -> PageText;
        FindInPages = "media.findInPages" (FindParams) -> Matches;
        /// Also for a gallery, one request for each visible file: four at a time are worked on,
        /// and the results are cached.
        GetWaveform = "media.waveform" (PreviewParams) -> Waveform;
        GetKeyFrames = "media.keyFrames" (PreviewParams) -> KeyFrames;
        GetHistogram = "media.histogram" (HistogramParams) -> Histogram;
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
        GetProperties = "media.properties" (PropertiesParams) -> PropertiesOfItems;
        /// Each picture succeeds or fails on its own. One that cannot be replaced, see
        /// `Preview::Image`, fails with `unsupported`.
        ///
        /// Tasks of `applyEdit`, `convert`, `undoEdit` and `restoreOriginal` that concern the
        /// same file run in the order in which they arrived.
        ApplyEdit = "media.applyEdit" (ApplyImageEdit) -> EditTask;
        /// Progress arrives as `media.editProgress`, as for `media.applyEdit`.
        Convert = "media.convert" (ConvertImages) -> EditTask;
        /// Keeps the pictures that are already saved.
        CancelEdit = "media.cancelEdit" (EditTask) -> Empty;
        /// Of a task that runs or is one of the latest 20.
        GetEditResults = "media.editResults" (EditResultsQuery) -> EditResults;
        /// Gives the files that the task has replaced the contents they had before, also after
        /// it was cancelled, and with them what `Preview::Image::edited` said; those that were
        /// changed since fail with `changed`. Copies stay, `ops` moves them to the recycle bin.
        ///
        /// For tasks of `applyEdit` and `restoreOriginal`, and for those of this command, which
        /// repeats the change. The latest 20 of all windows can be undone until the application
        /// ends; others fail with `notFound`.
        UndoEdit = "media.undoEdit" (EditTask) -> EditTask;
        SuggestEdit = "media.suggestEdit" (SuggestParams) -> EditSuggestion;
        GetEditFrame = "media.editFrame" (EditFrameParams) -> EditFrame;
        /// Progress arrives as `media.editProgress`. A picture without an original stays as it
        /// is and counts as saved, one that another program has changed since fails with
        /// `changed`, unless `asCopy` is set.
        RestoreOriginal = "media.restoreOriginal" (RestoreOriginals) -> EditTask;
        GetCacheInfo = "media.cacheInfo" (Empty) -> CacheInfo;
        /// Leaves the originals of edited pictures alone.
        ClearCache = "media.clearCache" (Empty) -> CacheInfo;
    }
    events {
        EditProgress = "media.editProgress";
    }
}
