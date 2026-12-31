//! Opens a file as what it is, and keeps the last ones, because further parts of the same
//! document are asked for one by one.

use super::rich::{self, Writer};
use super::system_fonts;
use super::{archive, font, languages, open_archive, parts, pdf, sheets, text, until_full};
use crate::location::{Found, look};
use crate::pictures::contents::{self, HEAD};
use crate::pictures::isolated::describe;
use crate::pictures::{Facts, Version};
use crate::playback;
use crate::source::Source;
use crate::text::zipped::{Book, Container, identify, reopen};
use crate::text::{self as documents, Stop};
use gf_contracts::media::Preview;
use gf_contracts::{ErrorCode, ErrorInfo, FileKind};
use std::cell::RefCell;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// Documents that are kept, and their size in memory. The last one is kept in any case.
const MOST_KEPT: usize = 4;
const MOST_BYTES: usize = 256 << 20;

/// What a file is, by its contents, because names lie. Only text without a mark of its own
/// needs the name.
pub enum Format {
    /// Whatever its name is.
    Picture,
    /// A document or an ordinary archive.
    Zip,
    /// Office documents from before 2007.
    Compound,
    Rtf,
    Pdf,
    Font,
    /// Sound or video, which `playback` describes.
    Playable,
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

pub fn format_of(path: &Path, head: &[u8]) -> Format {
    if is_picture(path, head) {
        return Format::Picture;
    }
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Format::Zip;
    }
    if head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return Format::Compound;
    }
    if head.starts_with(b"{\\rtf") {
        return Format::Rtf;
    }
    let beginning = &head[..head.len().min(1024)];
    if beginning.windows(5).any(|window| window == b"%PDF-") {
        return Format::Pdf;
    }
    let kind = kind_of(path);
    if let Some(format) = format_of_playable(kind, head) {
        return format;
    }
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
        (FileKind::Image, _) if head.is_empty() => Format::Damaged,
        // The decoders of Windows may know it.
        (FileKind::Image, _) => Format::Picture,
        (FileKind::Other, _) => match languages::of(path) {
            Some(_) => Format::Text,
            None => Format::Unknown,
        },
        _ => Format::Foreign,
    }
}

/// `None` for a file that has nothing to do with sound or video.
fn format_of_playable(kind: FileKind, head: &[u8]) -> Option<Format> {
    use playback::Container::{Aac, Mpeg};
    let is_named = matches!(kind, FileKind::Audio | FileKind::Video);
    match playback::Container::of(head) {
        // A few bytes that other files may contain as well.
        Some(Mpeg | Aac) if !is_named => None,
        Some(_) => Some(Format::Playable),
        None if !is_named => None,
        None if head.is_empty() => Some(Format::Damaged),
        // Such as a list of songs.
        None if documents::plain::sample(head, false).is_some() => Some(Format::Unknown),
        // Windows may know it.
        None => Some(Format::Playable),
    }
}

/// Only by contents that leave no doubt. A text may begin like some of the others.
fn is_picture(path: &Path, head: &[u8]) -> bool {
    use contents::Format::{Avif, Gif, Heif, Jpeg, Photoshop, Png, Svg, WebP};
    match contents::Format::of(head) {
        Some(Jpeg | Png | Gif | WebP | Avif | Heif | Photoshop) => true,
        // A page may contain a drawing.
        Some(Svg) => extension_of(path) == "svg",
        Some(_) => kind_of(path) == FileKind::Image,
        None => false,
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

pub fn begin(file: &mut Source) -> Result<Vec<u8>, Stop> {
    let mut head = Vec::new();
    file.by_ref().take(HEAD as u64).read_to_end(&mut head)?;
    file.rewind()?;
    Ok(head)
}

/// Tells whether a file is still the one that was read.
#[derive(PartialEq)]
struct Key {
    path: PathBuf,
    /// See `Found::stamp`.
    stamp: String,
}

#[derive(Clone)]
pub enum Kept {
    Pdf(Rc<pdf::Document>),
    Book(Rc<sheets::Book>),
    /// A text document, a presentation or formatted text.
    Rich(Rc<rich::Document>),
    Archive(Rc<archive::Listing>),
}

impl Kept {
    /// In memory, roughly.
    fn size(&self) -> usize {
        match self {
            Self::Pdf(document) => document.size(),
            Self::Book(book) => book.size(),
            Self::Rich(document) => document.size(),
            Self::Archive(listing) => listing.size(),
        }
    }

    fn show(&self) -> Preview {
        match self {
            Self::Pdf(document) => document.show(),
            Self::Book(book) => Preview::Sheets {
                sheets: book.show(),
            },
            Self::Rich(document) => Preview::Document {
                contents: document.part(0),
                outline: document.outline(),
                cover: document.cover.clone(),
                // The application asks Windows.
                program: false,
            },
            Self::Archive(listing) => listing.show(),
        }
    }
}

/// A file as it was opened.
enum Opened {
    Kept(Kept),
    Other(Box<Shown>),
}

/// What `media.preview` answers, without addresses.
pub struct Shown {
    pub preview: Preview,
    /// Of `Preview::Text`.
    pub text: String,
    /// Of `Preview::Image`.
    pub facts: Option<Facts>,
    /// Whether the file has sound or video, about which another function is asked.
    pub playable: bool,
}

impl From<Preview> for Shown {
    fn from(preview: Preview) -> Self {
        Self {
            preview,
            text: String::new(),
            facts: None,
            playable: false,
        }
    }
}

#[derive(Default)]
pub struct Library {
    /// The one used last comes last.
    kept: RefCell<Vec<(Key, Kept)>>,
    fonts: Arc<system_fonts::Fonts>,
}

impl Library {
    /// The preview of a file that was found here.
    pub fn preview(
        &self,
        path: &Path,
        found: &Found,
        alive: &dyn Fn(),
    ) -> Result<Shown, ErrorInfo> {
        if found.is_dir() {
            return Ok(Preview::None.into());
        }
        let opened = super::with_file(path, alive, |file| self.open(path, found, file, alive))?;
        Ok(match opened {
            // Its text is shown as well.
            Opened::Kept(Kept::Rich(document)) if text::is_markdown(path) => {
                let read = |mut file: Source| text::read(&mut file, path);
                match super::with_file(path, alive, read)? {
                    Some((mut preview, text)) => {
                        if let Preview::Text {
                            formatted, outline, ..
                        } = &mut preview
                        {
                            *formatted = Some(document.part(0));
                            *outline = document.outline();
                        }
                        Shown {
                            text,
                            ..preview.into()
                        }
                    }
                    // Something else under this name.
                    None => Kept::Rich(document).show().into(),
                }
            }
            Opened::Kept(kept) => kept.show().into(),
            Opened::Other(shown) => *shown,
        })
    }

    /// The document with the version of its file, if that is one with several parts. Fails with
    /// `changed` when it is not the one with this stamp any more.
    pub fn document(
        &self,
        path: &Path,
        stamp: Option<&str>,
        alive: &dyn Fn(),
    ) -> Result<(Version, Kept), ErrorInfo> {
        let found = look(path, alive)?;
        if stamp.is_some_and(|stamp| stamp != found.stamp()) {
            return Err(ErrorCode::Changed.into());
        }
        if found.is_dir() {
            return Err(ErrorCode::Unsupported.into());
        }
        match super::with_file(path, alive, |file| self.open(path, &found, file, alive))? {
            Opened::Kept(kept) => Ok((found.version, kept)),
            Opened::Other(..) => Err(ErrorCode::Unsupported.into()),
        }
    }

    fn open(
        &self,
        path: &Path,
        found: &Found,
        mut file: Source,
        alive: &dyn Fn(),
    ) -> Result<Opened, Stop> {
        // Somebody may have written it in between.
        if file.len() != found.metadata.len() || file.modified() != found.metadata.modified().ok() {
            return Err(ErrorCode::Changed.into());
        }
        let key = Key {
            path: path.to_owned(),
            stamp: found.stamp(),
        };
        if let Some(kept) = self.find(&key) {
            return Ok(Opened::Kept(kept));
        }
        let head = begin(&mut file)?;
        let opened = match format_of(path, &head) {
            Format::Picture => {
                drop(file);
                show_picture(path, alive)?
            }
            Format::Zip => read_archive(path, file, alive)?,
            Format::Compound if kind_of(path) == FileKind::Spreadsheet => {
                Opened::Kept(Kept::Book(Rc::new(sheets::Book::read(file, alive)?)))
            }
            Format::Compound | Format::Rtf => {
                drop(file);
                read_old(path, alive)?
            }
            Format::Pdf => {
                let document = pdf::Document::read(file, self.fonts.clone())?;
                Opened::Kept(Kept::Pdf(Rc::new(document)))
            }
            Format::Playable => other(Shown {
                playable: true,
                ..Preview::None.into()
            }),
            Format::Font => other(font::read(&mut file)?.into()),
            Format::Separated => {
                let name = path.file_stem().map(|name| name.to_string_lossy());
                let book = sheets::Book::read_text(file, &name.unwrap_or_default())?;
                book.map_or_else(nothing, |book| Opened::Kept(Kept::Book(Rc::new(book))))
            }
            Format::Text | Format::Unknown => match text::read(&mut file, path)? {
                Some(_) if text::is_markdown(path) => {
                    file.rewind()?;
                    let document = text::read_markdown(&mut file, alive)?;
                    Opened::Kept(Kept::Rich(Rc::new(document)))
                }
                Some((preview, text)) => other(Shown {
                    text,
                    ..preview.into()
                }),
                None => nothing(),
            },
            Format::Damaged => return Err(ErrorCode::Corrupt.into()),
            Format::Foreign => nothing(),
        };
        // Without a time, nobody knows whether the file is still the same.
        if let Opened::Kept(kept) = &opened
            && found.metadata.modified().is_ok()
        {
            self.keep(key, kept.clone());
        }
        Ok(opened)
    }

    fn find(&self, key: &Key) -> Option<Kept> {
        let mut kept = self.kept.borrow_mut();
        let at = kept.iter().position(|(known, _)| known == key)?;
        let found = kept.remove(at);
        let item = found.1.clone();
        kept.push(found);
        // The cells of a workbook that were read since count as well.
        trim(&mut kept);
        Some(item)
    }

    fn keep(&self, key: Key, item: Kept) {
        let mut kept = self.kept.borrow_mut();
        kept.retain(|(known, _)| known.path != key.path);
        kept.push((key, item));
        trim(&mut kept);
    }
}

fn trim(kept: &mut Vec<(Key, Kept)>) {
    let mut size: usize = kept.iter().map(|(_, item)| item.size()).sum();
    while kept.len() > 1 && (kept.len() > MOST_KEPT || size > MOST_BYTES) {
        size -= kept.remove(0).1.size();
    }
}

fn other(shown: Shown) -> Opened {
    Opened::Other(Box::new(shown))
}

fn nothing() -> Opened {
    other(Preview::None.into())
}

fn show_picture(path: &Path, alive: &dyn Fn()) -> Result<Opened, Stop> {
    let picture = match describe(path, alive) {
        Ok(picture) => picture,
        // No decoder for it is installed.
        Err(error) if error.code == ErrorCode::Unsupported => return Ok(nothing()),
        Err(error) => return Err(Stop::Failed(error)),
    };
    let preview = Preview::Image {
        // The application knows it.
        url: String::new(),
        width: picture.facts.width,
        height: picture.facts.height,
        animated: picture.animated,
        edited: None,
        replaceable: picture.replaceable,
        layers: picture.layers,
    };
    Ok(other(Shown {
        facts: Some(picture.facts),
        ..preview.into()
    }))
}

fn read_archive(path: &Path, file: Source, alive: &dyn Fn()) -> Result<Opened, Stop> {
    let mut archive = open_archive(file)?;
    let mut writer = Writer::new(alive);
    let kept = |book| Ok(Opened::Kept(Kept::Book(Rc::new(book))));
    let read = match identify(&mut archive)? {
        Container::Workbook => return kept(sheets::Book::read_new(archive, alive)?),
        Container::OpenWorkbook => {
            return kept(sheets::Book::read_open(reopen(archive)?, alive)?);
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
                let listing = archive::read_zip(&archive, alive)?;
                return Ok(Opened::Kept(Kept::Archive(Rc::new(listing))));
            }
            // Documents of Apple, which contain a picture of the first page.
            FileKind::Document | FileKind::Spreadsheet | FileKind::Presentation => Ok(()),
            _ => return Ok(nothing()),
        },
    };
    until_full(read)?;
    let mut document = writer.finish(parts::describe_cover(&mut archive));
    for visual in document.pictures() {
        parts::number(&archive, visual);
    }
    if document.is_empty() && document.cover.is_none() && is_foreign(path) {
        return Ok(nothing());
    }
    Ok(Opened::Kept(Kept::Rich(Rc::new(document))))
}

/// Whether the name is one of a format that only its own program reads.
fn is_foreign(path: &Path) -> bool {
    matches!(extension_of(path).as_str(), "pages" | "numbers" | "key")
}

/// The formats of which only the text is read.
fn read_old(path: &Path, alive: &dyn Fn()) -> Result<Opened, Stop> {
    let text = match documents::extract(path, alive) {
        Ok(text) => text,
        // Installers and messages use the same container.
        Err(error) if error.code == ErrorCode::Unsupported => return Ok(nothing()),
        Err(error) => return Err(Stop::Failed(error)),
    };
    let mut writer = Writer::new(alive);
    until_full(rich::plain(&text, &mut writer).map_err(Stop::from))?;
    Ok(Opened::Kept(Kept::Rich(Rc::new(writer.finish(None)))))
}
