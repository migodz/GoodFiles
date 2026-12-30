//! What the interface shows of a file that is not a picture, a sound or a video.
//!
//! The functions run in the separate process, because any of the files may be damaged on
//! purpose. They know no addresses: pictures within documents are named by their part until
//! [`host`] replaces the names.

mod archive;
mod desks;
mod font;
pub(crate) mod host;
mod languages;
mod library;
mod parts;
mod pdf;
mod properties;
mod rich;
mod sheets;
mod system_fonts;
mod text;

use crate::location::look;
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

/// The preview of a file. Its addresses are names of parts, or empty where the file itself is
/// meant. The text of `Preview::Text` stands in the binary contents.
pub(crate) enum ReadPreview {}

impl Call for ReadPreview {
    const NAME: &'static str = "media.readPreview";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = FilePath;
    type Result = Preview;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct BlocksOf {
    pub file: FilePath,
    pub from: u32,
}

pub(crate) enum ReadRichText {}

impl Call for ReadRichText {
    const NAME: &'static str = "media.readRichText";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = BlocksOf;
    /// With names of parts instead of addresses.
    type Result = RichText;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct CellsOf {
    pub file: FilePath,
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
    type Result = ArchiveEntries;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct PageOf {
    pub file: FilePath,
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

/// Size in pixels. The binary contents are four bytes for each pixel (RGBA, opaque).
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Pixels {
    pub width: u32,
    pub height: u32,
}

/// Draws a page of a PDF. The picture is smaller than asked for when it would be larger than
/// any screen.
pub(crate) enum DrawPage {}

impl Call for DrawPage {
    const NAME: &'static str = "media.drawPage";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = PictureOfPage;
    type Result = Pixels;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct PictureIn {
    pub file: FilePath,
    /// Name of the part, or `None` for the cover.
    pub part: Option<String>,
}

/// Reads a picture within a document. The binary contents are the picture as the document
/// stores it, such as a PNG or JPEG file. Fails with `notFound` when there is none.
pub(crate) enum ReadPicture {}

impl Call for ReadPicture {
    const NAME: &'static str = "media.readPicture";
    type Params = PictureIn;
    type Result = ();
}

pub(crate) fn register(services: &mut Services) {
    let library = Rc::new(Library::default());
    let this = library.clone();
    services.add::<ReadPreview>(move |task, file| {
        let (result, text) = this.preview(&file.0, &|| task.alive())?;
        Ok(Answer {
            result,
            bytes: text.into_bytes(),
        })
    });
    let this = library.clone();
    services.add::<ReadRichText>(move |task, params| {
        match this.document(&params.file.0, &|| task.alive())? {
            Kept::Rich(document) => Ok(document.part(params.from).into()),
            _ => Err(ErrorCode::Unsupported.into()),
        }
    });
    let this = library.clone();
    services.add::<ReadSheetCells>(move |task, params| {
        let alive = || task.alive();
        let Kept::Book(book) = this.document(&params.file.0, &alive)? else {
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
        let Kept::Archive(listing) = this.document(&params.file.0, &|| task.alive())? else {
            return Err(ErrorCode::Unsupported.into());
        };
        let entries = listing.entries(&params.folder, params.offset, params.limit);
        Ok(entries.ok_or(ErrorCode::NotFound)?.into())
    });
    let this = library.clone();
    services.add::<ReadPageText>(move |task, params| {
        let document = pdf_of(&this, &params.file.0, &|| task.alive())?;
        Ok(done(document.text(params.page))?.into())
    });
    let this = library.clone();
    services.add::<FindText>(move |task, params| {
        let alive = || task.alive();
        let document = pdf_of(&this, &params.file.0, &alive)?;
        Ok(document.find(&params.text, params.offset, &alive).into())
    });
    services.add::<DrawPage>(move |task, params| {
        let document = pdf_of(&library, &params.file.0, &|| task.alive())?;
        let drawn = done(document.draw(params.page, params.width))?;
        Ok(Answer {
            result: Pixels {
                width: drawn.width,
                height: drawn.height,
            },
            bytes: drawn.pixels,
        })
    });
    services.add::<ReadPicture>(|task, params| {
        let alive = || task.alive();
        look(&params.file.0, &alive)?;
        let bytes = with_file(&params.file.0, &alive, |file| {
            let mut archive = open_archive(file)?;
            let part = match params.part {
                Some(part) => part,
                None => parts::cover(&mut archive)?.ok_or(ErrorCode::NotFound)?,
            };
            parts::read(&mut archive, &part)
        })?;
        Ok(Answer { result: (), bytes })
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
    alive: &dyn Fn(),
) -> Result<Rc<pdf::Document>, ErrorInfo> {
    match library.document(path, alive)? {
        Kept::Pdf(document) => Ok(document),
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
