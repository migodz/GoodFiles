//! What the interface shows of a file that is not a picture, a sound or a video.
//!
//! The functions run in the separate process, because any of the files may be damaged on
//! purpose. They know no addresses: pictures within documents are named by their part until
//! [`host`] replaces the names.

mod archive;
mod font;
pub(crate) mod host;
mod languages;
mod parts;
mod pdf;
mod properties;
mod rich;
mod sheets;
mod system_fonts;
mod text;

use crate::source::{Source, Trouble};
use crate::text::zipped::{Archive, Book, Container, identify, reopen};
use crate::text::{self as documents, Stop};
use gf_contracts::media::{
    Matches, PageText, Preview, Property, PropertyKey, SheetRows, VisualInfo,
};
use gf_contracts::{ErrorCode, ErrorInfo, FileKind};
use gf_worker::{Answer, Call, FilePath, Services};
use rich::Writer;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::io::{BufReader, Read, Seek};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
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
pub(crate) struct RowsOf {
    pub file: FilePath,
    pub sheet: u32,
    pub offset: u32,
    pub limit: u32,
}

pub(crate) enum ReadSheetRows {}

impl Call for ReadSheetRows {
    const NAME: &'static str = "media.readSheetRows";
    const LIMIT: Option<Duration> = LONGEST_STEP;
    type Params = RowsOf;
    type Result = SheetRows;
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
    type Params = PageOf;
    type Result = PageText;
}

#[derive(Serialize, Deserialize)]
pub(crate) struct TextIn {
    pub file: FilePath,
    pub text: String,
}

pub(crate) enum FindText {}

impl Call for FindText {
    const NAME: &'static str = "media.findText";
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

/// Title, author and the number of pages and the like. Empty for files that are not documents.
pub(crate) enum ReadProperties {}

impl Call for ReadProperties {
    const NAME: &'static str = "media.readDocumentProperties";
    type Params = FilePath;
    type Result = Vec<Property>;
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
    services.add::<ReadSheetRows>(move |task, params| {
        let book = this.book(&params.file.0, &|| task.alive())?;
        let rows = book.and_then(|book| book.rows(params.sheet, params.offset, params.limit));
        let rows = rows.ok_or(ErrorCode::NotFound)?;
        Ok(SheetRows { rows }.into())
    });
    let this = library.clone();
    services.add::<ReadPageText>(move |task, params| {
        let document = this.pdf(&params.file.0, &|| task.alive())?;
        Ok(done(document.text(params.page))?.into())
    });
    let this = library.clone();
    services.add::<FindText>(move |task, params| {
        let alive = || task.alive();
        let document = this.pdf(&params.file.0, &alive)?;
        Ok(document.find(&params.text, &alive).into())
    });
    services.add::<DrawPage>(move |task, params| {
        let document = library.pdf(&params.file.0, &|| task.alive())?;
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
        let bytes = with_file(&params.file.0, &|| task.alive(), |file| {
            let mut archive = open_archive(file)?;
            let part = match params.part {
                Some(part) => part,
                None => parts::cover(&mut archive)?.ok_or(ErrorCode::NotFound)?,
            };
            parts::read(&mut archive, &part)
        })?;
        Ok(Answer { result: (), bytes })
    });
    services.add::<ReadProperties>(|task, file| Ok(properties(&file.0, &|| task.alive())?.into()));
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

/// What a file is, by its contents, because names lie. Only text without a mark of its own
/// needs the name.
enum Format {
    /// A document or an ordinary archive.
    Zip,
    /// Office documents from before 2007.
    Compound,
    Rtf,
    Pdf,
    Font,
    /// Values separated by commas or the like.
    Separated,
    Text,
    /// Text only if it looks like that.
    Unknown,
    /// A document that is empty or something else than its name says.
    Damaged,
    /// Nothing that this module shows. 7z, RAR and TAR belong here until there is a reader for
    /// them; see [`archive::Listing`].
    Foreign,
}

fn format_of(path: &Path, head: &[u8]) -> Format {
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Format::Zip;
    }
    if head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return Format::Compound;
    }
    if head.starts_with(b"{\\rtf") {
        return Format::Rtf;
    }
    if head.windows(5).any(|window| window == b"%PDF-") {
        return Format::Pdf;
    }
    let kind = kind_of(path);
    match (kind, extension_of(path).as_str()) {
        (FileKind::Font, _) if font::is_font(head) => Format::Font,
        (_, "csv" | "tsv") => Format::Separated,
        // Written by programs of Apple, which use other formats as well.
        (_, "pages" | "numbers" | "key" | "xps") => Format::Foreign,
        (FileKind::Text | FileKind::Code, _) => Format::Text,
        (
            FileKind::Pdf
            | FileKind::Document
            | FileKind::Spreadsheet
            | FileKind::Presentation
            | FileKind::Font,
            _,
        )
        | (_, "zip") => Format::Damaged,
        (FileKind::Other, _) => match languages::of(path) {
            Some(_) => Format::Text,
            None => Format::Unknown,
        },
        _ => Format::Foreign,
    }
}

/// In lower case.
fn extension_of(path: &Path) -> String {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.unwrap_or("").to_ascii_lowercase()
}

fn kind_of(path: &Path) -> FileKind {
    FileKind::of_extension(&extension_of(path))
}

fn begin(file: &mut Source) -> Result<Vec<u8>, Stop> {
    let mut head = Vec::new();
    file.by_ref().take(1024).read_to_end(&mut head)?;
    file.rewind()?;
    Ok(head)
}

/// Tells whether a file is still the one that was read.
#[derive(PartialEq)]
struct Key {
    path: PathBuf,
    length: u64,
    modified: Option<SystemTime>,
}

impl Key {
    fn of(path: &Path, file: &Source) -> Self {
        Self {
            path: path.to_owned(),
            length: file.len(),
            modified: file.modified(),
        }
    }
}

#[derive(Clone)]
enum Kept {
    Pdf(Rc<pdf::Document>),
    /// `None` for a file that is no workbook.
    Book(Option<Rc<sheets::Book>>),
}

/// The document that was read last, because rows and pages of the same one follow.
#[derive(Default)]
struct Library {
    kept: RefCell<Option<(Key, Kept)>>,
    fonts: Arc<system_fonts::Fonts>,
}

impl Library {
    fn find(&self, key: &Key) -> Option<Kept> {
        let kept = self.kept.borrow();
        let (known, item) = kept.as_ref()?;
        (known == key && key.modified.is_some()).then(|| item.clone())
    }

    /// Two large documents may not fit into the memory of the process.
    fn forget(&self) {
        self.kept.replace(None);
    }

    fn keep(&self, key: Key, item: Kept) {
        self.kept.replace(Some((key, item)));
    }

    fn pdf(&self, path: &Path, alive: &dyn Fn()) -> Result<Rc<pdf::Document>, ErrorInfo> {
        with_file(path, alive, |file| self.read_pdf(path, file))
    }

    fn read_pdf(&self, path: &Path, file: Source) -> Result<Rc<pdf::Document>, Stop> {
        let key = Key::of(path, &file);
        if let Some(Kept::Pdf(document)) = self.find(&key) {
            return Ok(document);
        }
        self.forget();
        let document = Rc::new(pdf::Document::read(file, self.fonts.clone())?);
        self.keep(key, Kept::Pdf(document.clone()));
        Ok(document)
    }

    /// `None` for a file that is no workbook.
    fn book(&self, path: &Path, alive: &dyn Fn()) -> Result<Option<Rc<sheets::Book>>, ErrorInfo> {
        with_file(path, alive, |mut file| {
            let key = Key::of(path, &file);
            if let Some(Kept::Book(book)) = self.find(&key) {
                return Ok(book);
            }
            let head = begin(&mut file)?;
            match format_of(path, &head) {
                Format::Zip => {
                    let mut archive = open_archive(file)?;
                    match identify(&mut archive)? {
                        Container::OpenWorkbook => {
                            self.read_book(key, || sheets::Book::read_open(reopen(archive)?, alive))
                        }
                        _ => self.read_book(key, || sheets::Book::read(reopen(archive)?, alive)),
                    }
                }
                Format::Compound => self.read_book(key, || sheets::Book::read(file, alive)),
                Format::Separated => self.read_separated(key, path, file),
                _ => Err(ErrorCode::Unsupported.into()),
            }
        })
    }

    fn read_book(
        &self,
        key: Key,
        read: impl FnOnce() -> Result<sheets::Book, Stop>,
    ) -> Result<Option<Rc<sheets::Book>>, Stop> {
        self.forget();
        let book = Some(Rc::new(read()?));
        self.keep(key, Kept::Book(book.clone()));
        Ok(book)
    }

    fn read_separated(
        &self,
        key: Key,
        path: &Path,
        file: Source,
    ) -> Result<Option<Rc<sheets::Book>>, Stop> {
        self.forget();
        let name = path.file_stem().map(|name| name.to_string_lossy());
        let book = sheets::Book::read_text(file, &name.unwrap_or_default())?.map(Rc::new);
        self.keep(key, Kept::Book(book.clone()));
        Ok(book)
    }

    /// The preview, and the text of `Preview::Text`.
    fn preview(&self, path: &Path, alive: &dyn Fn()) -> Result<(Preview, String), ErrorInfo> {
        if path.is_dir() {
            return Ok((folder(path, alive)?, String::new()));
        }
        let mut text = String::new();
        let preview = with_file(path, alive, |mut file| {
            let head = begin(&mut file)?;
            let format = format_of(path, &head);
            if matches!(format, Format::Zip) {
                return self.archive(path, file, alive);
            }
            if matches!(format, Format::Compound) && is_workbook(path) {
                let key = Key::of(path, &file);
                let book = self.read_book(key, || sheets::Book::read(file, alive))?;
                return Ok(show_book(book, alive));
            }
            Ok(match format {
                Format::Pdf => self.read_pdf(path, file)?.show(),
                Format::Font => font::read(&mut file)?,
                Format::Separated => {
                    let key = Key::of(path, &file);
                    show_book(self.read_separated(key, path, file)?, alive)
                }
                Format::Text | Format::Unknown => match text::read(&mut file, path, alive)? {
                    Some((preview, contents)) => {
                        text = contents;
                        preview
                    }
                    None => Preview::None,
                },
                Format::Compound | Format::Rtf => {
                    drop(file);
                    return old_document(path, alive);
                }
                Format::Damaged => return Err(ErrorCode::Corrupt.into()),
                Format::Zip | Format::Foreign => Preview::None,
            })
        })?;
        Ok((preview, text))
    }

    fn archive(&self, path: &Path, file: Source, alive: &dyn Fn()) -> Result<Preview, Stop> {
        let key = Key::of(path, &file);
        let mut archive = open_archive(file)?;
        let mut writer = Writer::new(alive);
        let read = match identify(&mut archive)? {
            Container::Workbook => {
                let book = self.read_book(key, || sheets::Book::read(reopen(archive)?, alive))?;
                return Ok(show_book(book, alive));
            }
            Container::OpenWorkbook => {
                let read = || sheets::Book::read_open(reopen(archive)?, alive);
                return Ok(show_book(self.read_book(key, read)?, alive));
            }
            Container::Word(main) => rich::word::read(&mut archive, &main, &mut writer),
            Container::Slides(main) => rich::slides::read(&mut archive, &main, &mut writer),
            Container::OpenText => rich::open::read(&mut archive, false, &mut writer),
            Container::OpenSlides => rich::open::read(&mut archive, true, &mut writer),
            Container::Book => {
                let book = Book::open(&mut archive)?;
                rich::book::read(&mut archive, &book, &mut writer)
            }
            Container::Other => match kind_of(path) {
                FileKind::Archive | FileKind::Other | FileKind::Application => {
                    return archive::read_zip(&archive, alive);
                }
                // Documents of Apple, which contain a picture of the first page.
                FileKind::Document | FileKind::Spreadsheet | FileKind::Presentation => Ok(()),
                _ => return Ok(Preview::None),
            },
        };
        until_full(read)?;
        let cover = parts::describe_cover(&mut archive);
        if writer.contents.blocks.is_empty() && cover.is_none() && is_foreign(path) {
            return Ok(Preview::None);
        }
        Ok(Preview::Document {
            contents: writer.contents,
            cover,
        })
    }
}

/// Counts what lies directly in a folder.
fn folder(path: &Path, alive: &dyn Fn()) -> Result<Preview, ErrorInfo> {
    let entries = std::fs::read_dir(path).map_err(|error| ErrorInfo::from_io(&error))?;
    let (mut folders, mut files) = (0_u32, 0_u32);
    for entry in entries {
        alive();
        let entry = entry.map_err(|error| ErrorInfo::from_io(&error))?;
        match entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            true => folders += 1,
            false => files += 1,
        }
    }
    Ok(Preview::Folder { folders, files })
}

/// Whether the name is one of a format that only its own program reads.
fn is_foreign(path: &Path) -> bool {
    matches!(extension_of(path).as_str(), "pages" | "numbers" | "key")
}

/// Workbooks from before 2007, among them those of WPS.
fn is_workbook(path: &Path) -> bool {
    kind_of(path) == FileKind::Spreadsheet
}

fn show_book(book: Option<Rc<sheets::Book>>, alive: &dyn Fn()) -> Preview {
    book.map_or(Preview::None, |book| Preview::Sheets {
        sheets: book.show(alive),
    })
}

/// The formats of which only the text is read.
fn old_document(path: &Path, alive: &dyn Fn()) -> Result<Preview, Stop> {
    let text = match documents::extract(path, alive) {
        Ok(text) => text,
        // Installers and messages use the same container.
        Err(error) if error.code == ErrorCode::Unsupported => return Ok(Preview::None),
        Err(error) => return Err(Stop::Failed(error)),
    };
    let mut writer = Writer::new(alive);
    until_full(rich::plain(&text, &mut writer).map_err(Stop::from))?;
    Ok(Preview::Document {
        contents: writer.contents,
        cover: None::<VisualInfo>,
    })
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
