//! What the interface shows of a file, large.
//!
//! The functions run in the separate process, because any of the files may be damaged on
//! purpose. They know no addresses: a picture within a document or an archive has its number
//! there until [`host`] makes an address of it.

mod archive;
mod desks;
mod font;
pub(crate) mod host;
mod languages;
mod library;
mod parts;
mod pdf;
mod program;
mod properties;
mod rich;
mod sheets;
mod system_fonts;
mod text;

use crate::location::look;
use crate::pictures::isolated::{Encoding, Size, decode, encode_page};
use crate::pictures::{Facts, Version};
use crate::properties::Readers;
use crate::source::{Source, Trouble};
use crate::text::Stop;
use crate::text::zipped::Archive;
use gf_contracts::media::{
    ArchiveEntries, Matches, PageText, Preview, Property, PropertyKey, RichText, SheetCells,
};
use gf_contracts::{ErrorCode, ErrorInfo, FileKind};
use gf_worker::{Answer, Call, FilePath, Services};
use library::{Format, Kept, Library, begin, format_of};
use serde::{Deserialize, Serialize};
use sheets::Area;
use std::io::BufReader;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use zip::ZipArchive;

/// Libraries that read a large workbook or draw a page say nothing meanwhile.
const LONGEST_STEP: Option<Duration> = Some(Duration::from_secs(30));

/// The preview of a file. Its addresses are numbers of parts, or empty where the file itself
/// is meant. The text of `Preview::Text` stands in the binary contents.
pub(crate) enum ReadPreview {}

impl Call for ReadPreview {
    const NAME: &'static str = "media.readPreview";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = FilePath;
    type Result = Shown;
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Shown {
    pub preview: Preview,
    /// See `Previewed::version`. The other calls take it as their `version`.
    pub stamp: String,
    /// For the addresses.
    pub version: Version,
    /// Of `Preview::Image`.
    pub facts: Option<Facts>,
    pub folder: bool,
    /// Whether the file has sound or video. The preview is `Preview::None` then.
    pub playable: bool,
}

/// A part that may contain pictures, with their numbers instead of addresses.
#[derive(Serialize, Deserialize)]
pub(crate) struct Part<T> {
    pub contents: T,
    /// Of the file, for the addresses.
    pub version: Version,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct BlocksOf {
    pub file: FilePath,
    pub version: String,
    pub from: u32,
}

pub(crate) enum ReadRichText {}

impl Call for ReadRichText {
    const NAME: &'static str = "media.readRichText";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = BlocksOf;
    type Result = Part<RichText>;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct CellsOf {
    pub file: FilePath,
    pub version: String,
    pub sheet: u32,
    pub first_row: u32,
    pub first_column: u32,
    pub rows: u32,
    pub columns: u32,
}

pub(crate) enum ReadSheetCells {}

impl Call for ReadSheetCells {
    const NAME: &'static str = "media.readSheetCells";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = CellsOf;
    type Result = SheetCells;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct EntriesOf {
    pub file: FilePath,
    pub version: String,
    pub folder: String,
    pub offset: u32,
    pub limit: u32,
}

/// Names that are encrypted need the password as well, once there is a reader for such files.
pub(crate) enum ReadArchiveEntries {}

impl Call for ReadArchiveEntries {
    const NAME: &'static str = "media.readArchiveEntries";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = EntriesOf;
    type Result = Part<ArchiveEntries>;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct PageOf {
    pub file: FilePath,
    pub version: String,
    /// From 1.
    pub page: u32,
}

pub(crate) enum ReadPageText {}

impl Call for ReadPageText {
    const NAME: &'static str = "media.readPageText";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = PageOf;
    type Result = PageText;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct TextIn {
    pub file: FilePath,
    pub version: String,
    pub text: String,
    pub offset: u32,
}

pub(crate) enum FindText {}

impl Call for FindText {
    const NAME: &'static str = "media.findText";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = TextIn;
    type Result = Matches;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct PictureOfPage {
    pub file: FilePath,
    /// From 1.
    pub page: u32,
    /// In pixels.
    pub width: u32,
}

/// Draws a page of a PDF. The picture is smaller than asked for when it would be larger than
/// any screen. The binary contents are the picture.
pub(crate) enum DrawPage {}

impl Call for DrawPage {
    const NAME: &'static str = "media.drawPage";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = PictureOfPage;
    type Result = Encoding;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct PictureIn {
    pub file: FilePath,
    /// Its place in the archive that the file is.
    pub entry: u32,
    pub size: Size,
}

/// A picture within a document or an archive. The binary contents are the picture, as it is
/// stored there if the result is `None`. Fails with `notFound` when there is none.
pub(crate) enum ReadPicture {}

impl Call for ReadPicture {
    const NAME: &'static str = "media.readPicture";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = PictureIn;
    type Result = Option<Encoding>;
}

pub(crate) fn register(services: &mut Services) {
    let library = Rc::new(Library::default());
    let this = library.clone();
    services.add::<ReadPreview>(move |task, file| {
        let alive = || task.alive();
        let found = look(&file.0, &alive)?;
        let shown = this.preview(&file.0, &found, &alive)?;
        Ok(Answer {
            result: Shown {
                preview: shown.preview,
                stamp: found.stamp(),
                version: found.version,
                facts: shown.facts,
                folder: found.is_dir(),
                playable: shown.playable,
            },
            bytes: shown.text.into_bytes(),
        })
    });
    let this = library.clone();
    services.add::<ReadRichText>(move |task, params| {
        let version = Some(params.version.as_str());
        match this.document(&params.file.0, version, &|| task.alive())? {
            (version, Kept::Rich(document)) => {
                let contents = document.part(params.from);
                Ok(Part { contents, version }.into())
            }
            _ => Err(ErrorCode::Unsupported.into()),
        }
    });
    let this = library.clone();
    services.add::<ReadSheetCells>(move |task, params| {
        let alive = || task.alive();
        let version = Some(params.version.as_str());
        let (_, Kept::Book(book)) = this.document(&params.file.0, version, &alive)? else {
            return Err(ErrorCode::Unsupported.into());
        };
        let span = |start: u32, length| start..start.saturating_add(length);
        let area = Area {
            rows: span(params.first_row, params.rows),
            columns: span(params.first_column, params.columns),
        };
        let rows = done(book.cells(params.sheet, &area, &alive))?;
        Ok(SheetCells { rows }.into())
    });
    let this = library.clone();
    services.add::<ReadArchiveEntries>(move |task, params| {
        let version = Some(params.version.as_str());
        let opened = this.document(&params.file.0, version, &|| task.alive())?;
        let (version, Kept::Archive(listing)) = opened else {
            return Err(ErrorCode::Unsupported.into());
        };
        let entries = listing.entries(&params.folder, params.offset, params.limit);
        let contents = entries.ok_or(ErrorCode::NotFound)?;
        Ok(Part { contents, version }.into())
    });
    let this = library.clone();
    services.add::<ReadPageText>(move |task, params| {
        let version = Some(params.version.as_str());
        let document = pdf_of(&this, &params.file.0, version, &|| task.alive())?;
        Ok(done(document.text(params.page))?.into())
    });
    let this = library.clone();
    services.add::<FindText>(move |task, params| {
        let alive = || task.alive();
        let version = Some(params.version.as_str());
        let document = pdf_of(&this, &params.file.0, version, &alive)?;
        Ok(document.find(&params.text, params.offset, &alive).into())
    });
    services.add::<DrawPage>(move |task, params| {
        // The application compares the file with its address, before and after.
        let document = pdf_of(&library, &params.file.0, None, &|| task.alive())?;
        let drawn = done(document.draw(params.page, params.width))?;
        task.alive();
        let picture = encode_page(drawn.width, drawn.height, &drawn.pixels)?;
        Ok(Answer {
            result: picture.encoding,
            bytes: picture.bytes,
        })
    });
    services.add::<ReadPicture>(|task, params| {
        let alive = || task.alive();
        look(&params.file.0, &alive)?;
        let (name, contents) = with_file(&params.file.0, &alive, |file| {
            parts::read(&mut open_archive(file)?, params.entry as usize)
        })?;
        alive();
        let (result, bytes) = decode(&name, contents, params.size, &alive)?;
        Ok(Answer { result, bytes })
    });
}

/// Title, author and the number of pages and the like.
pub(crate) fn add_properties(readers: &mut Readers) {
    let documents = [
        FileKind::Document,
        FileKind::Spreadsheet,
        FileKind::Presentation,
        FileKind::Pdf,
    ];
    readers.add(&documents, |path, _, alive| properties(path, alive));
}

fn pdf_of(
    library: &Library,
    path: &Path,
    version: Option<&str>,
    alive: &dyn Fn(),
) -> Result<Rc<pdf::Document>, ErrorInfo> {
    match library.document(path, version, alive)? {
        (_, Kept::Pdf(document)) => Ok(document),
        _ => Err(ErrorCode::Unsupported.into()),
    }
}

/// Opens a file and runs `work` with it. Trouble with its location comes before what a library
/// made of it.
fn with_file<'a, T>(
    path: &Path,
    alive: &'a dyn Fn(),
    work: impl FnOnce(Source<'a>) -> Result<T, Stop>,
) -> Result<T, ErrorInfo> {
    let trouble = Trouble::default();
    let result = work(Source::open(path, alive, trouble.clone())?);
    match (trouble.take(), result) {
        (Some(error), _) => Err(error),
        (None, result) => done(result),
    }
}

fn done<T>(result: Result<T, Stop>) -> Result<T, ErrorInfo> {
    result.map_err(|stop| match stop {
        Stop::Failed(error) => error,
        // Readers that can be stopped by a limit keep what they have.
        Stop::Full => ErrorCode::TooLarge.into(),
    })
}

/// A reader that stopped at a limit has done its work.
fn until_full(result: Result<(), Stop>) -> Result<(), Stop> {
    match result {
        Err(Stop::Full) => Ok(()),
        result => result,
    }
}

fn open_archive(file: Source<'_>) -> Result<Archive<'_>, Stop> {
    Ok(ZipArchive::new(BufReader::new(file))?)
}

fn properties(path: &Path, alive: &dyn Fn()) -> Result<Vec<Property>, ErrorInfo> {
    with_file(path, alive, |mut file| {
        let mut facts = properties::Facts::default();
        let head = begin(&mut file)?;
        match format_of(path, &head) {
            Format::Zip => properties::of_archive(&mut open_archive(file)?, &mut facts)?,
            Format::Compound => properties::of_old(file, &mut facts)?,
            Format::Pdf => {
                let document = pdf::Document::read(file, Arc::default())?;
                let [title, author] = document.facts();
                facts.text(PropertyKey::Title, &title.unwrap_or_default());
                facts.text(PropertyKey::Author, &author.unwrap_or_default());
                facts.count(PropertyKey::Pages, document.pages() as u32);
            }
            _ => {}
        }
        Ok(facts.finish())
    })
}

/// Days from the first of January 1970 to a date, or `None` for one that does not exist.
fn days_from_civil(year: u32, month: u8, day: u8) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Years begin in March, so that the day that is added in leap years is the last one.
    let (month, day) = (i64::from(month), i64::from(day));
    let year = i64::from(year) - i64::from(month <= 2);
    let (era, year) = (year.div_euclid(400), year.rem_euclid(400));
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    Some(era * 146_097 + year * 365 + year / 4 - year / 100 + day_of_year - 719_468)
}

#[cfg(test)]
mod tests;
