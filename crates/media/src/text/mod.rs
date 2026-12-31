//! All text of a document, for the content index. Runs in the separate process.

pub(crate) mod biff;
pub(crate) mod chinese;
pub(crate) mod html;
pub(crate) mod legacy;
pub(crate) mod look;
pub(crate) mod mime;
pub(crate) mod office;
pub(crate) mod open;
pub(crate) mod pdf;
pub(crate) mod plain;
pub(crate) mod rtf;
pub(crate) mod sheets;
pub(crate) mod zipped;

use crate::source::{Source, Trouble};
use gf_contracts::media::Paragraph;
use gf_contracts::{ErrorCode, ErrorInfo, FileKind};
use gf_worker::{Answer, Call, FilePath, Services};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek};
use std::path::Path;
use std::time::Duration;

/// See `ExtractedText`. Most books have less than 2 MB of text.
const MOST_TEXT: usize = 16 << 20;
const MOST_PARAGRAPHS: usize = 200_000;
/// Longer paragraphs, such as a minified script, are divided.
const LONGEST_PARAGRAPH: usize = 16 << 10;
/// Work on one file, so that it does not keep others from being read.
const MOST_WORK: Duration = Duration::from_secs(120);

pub(crate) enum ReadText {}

impl Call for ReadText {
    const NAME: &'static str = "media.readText";
    type Params = FilePath;
    type Result = TextTable;
}

/// Describes the binary contents of the answer, which are the paragraphs without separators.
#[derive(Serialize, Deserialize)]
pub(crate) struct TextTable {
    /// Bytes and page of each paragraph; page 0 stands for none.
    paragraphs: Vec<(u32, u32)>,
    truncated: bool,
}

impl TextTable {
    /// The table comes from a process that is not trusted.
    pub fn read(&self, bytes: &[u8]) -> Option<Vec<Paragraph>> {
        let mut rest = bytes;
        let mut paragraphs = Vec::with_capacity(self.paragraphs.len());
        for &(length, page) in &self.paragraphs {
            let (text, next) = rest.split_at_checked(length as usize)?;
            rest = next;
            paragraphs.push(Paragraph {
                text: std::str::from_utf8(text).ok()?.to_owned(),
                page: (page > 0).then_some(page),
            });
        }
        Some(paragraphs)
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }
}

pub(crate) fn register(services: &mut Services) {
    services.add::<ReadText>(|task, file| {
        work_in_background();
        let alive = || task.alive();
        let text = extract(&file.0, &alive)?;
        Ok(Answer {
            result: TextTable {
                paragraphs: text.paragraphs,
                truncated: text.truncated,
            },
            bytes: text.text.into_bytes(),
        })
    });
}

/// The processes for text do nothing else, so this holds for all of their work.
fn work_in_background() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
        };
        // SAFETY: A plain value for this process. Without it, the work is only less polite.
        let _ = unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
    }
}

/// The text is long enough; readers stop and keep what they have.
#[derive(Debug)]
pub(crate) struct Full;

#[derive(Debug)]
pub(crate) enum Stop {
    Full,
    Failed(ErrorInfo),
}

impl From<Full> for Stop {
    fn from(_: Full) -> Self {
        Self::Full
    }
}

impl From<ErrorCode> for Stop {
    fn from(code: ErrorCode) -> Self {
        Self::Failed(code.into())
    }
}

impl From<std::io::Error> for Stop {
    fn from(error: std::io::Error) -> Self {
        // A library reports damaged contents like this, Windows never does.
        if error.raw_os_error().is_none() {
            return ErrorCode::Corrupt.into();
        }
        Self::Failed(ErrorInfo::from_io(&error))
    }
}

/// Collects paragraphs in reading order.
pub(crate) struct Text<'a> {
    text: String,
    paragraphs: Vec<(u32, u32)>,
    page: u32,
    truncated: bool,
    /// Contents are broken, so that something may be missing.
    damaged: bool,
    alive: &'a dyn Fn(),
    file: Trouble,
    /// Reading ends when the work has taken longer.
    until: Duration,
}

impl<'a> Text<'a> {
    fn new(alive: &'a dyn Fn(), file: Trouble, until: Duration) -> Self {
        Self {
            text: String::new(),
            paragraphs: vec![],
            page: 0,
            truncated: false,
            damaged: false,
            alive,
            file,
            until,
        }
    }

    /// For what is read separately and added later. It may take a part of the time.
    fn beside(&self) -> Self {
        let done = self.file.worked();
        let until = done + self.until.saturating_sub(done) / 4;
        Self::new(self.alive, self.file.clone(), until)
    }

    /// Between steps of the work, each of which takes less than a second or so: tells that it
    /// goes on, and ends it when it has taken too long.
    fn go_on(&mut self) -> Result<(), Full> {
        (self.alive)();
        if self.file.worked() > self.until {
            self.truncated = true;
            return Err(Full);
        }
        Ok(())
    }

    /// Like [`Text::go_on`] for each of many short steps, of which this many are done.
    fn after(&mut self, steps: usize) -> Result<(), Full> {
        match steps % 4096 {
            4095 => self.go_on(),
            _ => Ok(()),
        }
    }

    /// Keeps what stands before the damage. Everything else that went wrong ends reading.
    fn damaged_by(&mut self, stop: Stop) -> Result<(), Stop> {
        match stop {
            Stop::Failed(error) if error.code == ErrorCode::Corrupt => {
                self.damaged = true;
                Ok(())
            }
            stop => Err(stop),
        }
    }

    /// Text and page of every paragraph; page 0 stands for none.
    pub fn paragraphs(&self) -> impl Iterator<Item = (&str, u32)> {
        let mut rest = self.text.as_str();
        self.paragraphs.iter().map_while(move |&(length, page)| {
            let (paragraph, next) = rest.split_at_checked(length as usize)?;
            rest = next;
            Some((paragraph, page))
        })
    }

    /// Paragraphs that follow are on this page, from 1; 0 for none.
    fn page(&mut self, page: u32) -> Result<(), Full> {
        self.page = page;
        self.go_on()
    }

    /// Adds a paragraph. Runs of white space become one space, and what shows only where a line
    /// may end, such as a soft hyphen, is left out, because nobody searches for it.
    fn add(&mut self, paragraph: &str) -> Result<(), Full> {
        const HIDDEN: [char; 4] = ['\u{AD}', '\u{200B}', '\u{2060}', '\u{FEFF}'];
        if paragraph.contains(HIDDEN) {
            return self.add(&paragraph.replace(HIDDEN, ""));
        }
        let mut start = self.text.len();
        for word in paragraph.split(|c: char| c.is_whitespace() || c.is_control()) {
            if word.is_empty() {
                continue;
            }
            for piece in pieces(word) {
                if self.text.len() - start + piece.len() >= LONGEST_PARAGRAPH {
                    self.end(start)?;
                    start = self.text.len();
                }
                self.text.push_str(piece);
            }
            self.text.push(' ');
        }
        self.end(start)
    }

    fn end(&mut self, start: usize) -> Result<(), Full> {
        if self.text.ends_with(' ') && self.text.len() > start {
            self.text.pop();
        }
        let length = self.text.len() - start;
        if length > 0 {
            self.paragraphs
                .push((u32::try_from(length).unwrap_or(0), self.page));
            if self.paragraphs.len().is_multiple_of(1024) {
                self.go_on()?;
            }
        }
        if self.text.len() >= MOST_TEXT || self.paragraphs.len() >= MOST_PARAGRAPHS {
            self.truncated = true;
            return Err(Full);
        }
        Ok(())
    }
}

/// Divides a word that is longer than a paragraph may be, which in Chinese is one without
/// spaces, after a punctuation mark if possible.
fn pieces(mut word: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let mut end = word.floor_char_boundary(LONGEST_PARAGRAPH / 2);
        if end < word.len() {
            let marks = ['。', '！', '？', '；', '，', '、', '.', ',', ';'];
            let mark = word[..end].char_indices().rfind(|(_, c)| marks.contains(c));
            end = mark.map_or(end, |(start, mark)| start + mark.len_utf8());
        }
        let (piece, rest) = word.split_at(end);
        word = rest;
        (!piece.is_empty()).then_some(piece)
    })
}

pub(crate) fn extract<'a>(path: &Path, alive: &'a dyn Fn()) -> Result<Text<'a>, ErrorInfo> {
    let trouble = Trouble::within(MOST_WORK);
    let file = Source::open(path, alive, trouble.clone())?;
    extract_from(file, path, &trouble, alive)
}

fn extract_from<'a>(
    file: Source,
    path: &Path,
    trouble: &Trouble,
    alive: &'a dyn Fn(),
) -> Result<Text<'a>, ErrorInfo> {
    let mut text = Text::new(alive, trouble.clone(), trouble.most());
    let result = read(file, path, &mut text);
    // A reader that keeps what stands before the damage must not take this for damage.
    if let Some(error) = trouble.take() {
        return Err(error);
    }
    // Whatever a library says about contents that it could not read to the end.
    if trouble.is_late() {
        text.truncated = true;
        return Ok(text);
    }
    match result {
        Err(Stop::Failed(error)) => Err(error),
        _ if text.damaged && text.paragraphs.is_empty() => Err(ErrorCode::Corrupt.into()),
        _ => {
            text.truncated |= text.damaged;
            Ok(text)
        }
    }
}

fn read(mut file: Source, path: &Path, text: &mut Text) -> Result<(), Stop> {
    let mut head = Vec::new();
    file.by_ref()
        .take(plain::HEAD as u64)
        .read_to_end(&mut head)?;
    if mime::may_be_message(&head) {
        file.by_ref().take(64 << 10).read_to_end(&mut head)?;
    }
    file.rewind()?;
    // By contents, because names lie; only text without a mark of its own needs the name.
    if head.starts_with(b"PK\x03\x04") {
        return zipped::read(file, text);
    }
    if head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return legacy::read(file, text);
    }
    if head.starts_with(b"{\\rtf") {
        return rtf::read(file, text);
    }
    if head.windows(5).take(1024).any(|window| window == b"%PDF-") {
        return pdf::read(file, text);
    }
    let extension = path.extension().and_then(|extension| extension.to_str());
    let extension = extension.unwrap_or("").to_ascii_lowercase();
    let form = |named| Form::of(&head, named);
    if let Some(Form::Xml(read)) = form(false) {
        let (bytes, truncated) = plain::bytes(file)?;
        text.truncated |= truncated;
        return read(&zipped::xml_of(bytes), text);
    }
    let is_mail = extension == "eml"
        && plain::sample(&head, true).is_some_and(|head| mime::is_old_message(head.trim_start()));
    if is_mail {
        return mime::read(file, text);
    }
    match (FileKind::of_extension(&extension), extension.as_str()) {
        (_, "html" | "htm" | "xhtml" | "shtml") => html::read(file, text),
        (FileKind::Text | FileKind::Code, _) | (_, "csv" | "tsv") => match form(true) {
            // The source of a page is also what another program saved as `.txt`.
            Some(_) => plain::read(file, text),
            None => Err(ErrorCode::Unsupported.into()),
        },
        // What business systems export is often a web page or a text with tabs, and Word and
        // Excel open it.
        (_, "doc" | "wps" | "xls" | "et") => match form(false) {
            Some(Form::Page) => {
                let (page, truncated) = plain::bytes(file)?;
                text.truncated |= truncated;
                html::add_page(&page, None, extension == "xls" || extension == "et", text)
            }
            Some(Form::Message) => mime::read(file, text),
            Some(Form::Plain) if !head.is_empty() => plain::read(file, text),
            _ => Err(ErrorCode::Corrupt.into()),
        },
        (_, "pages" | "numbers" | "key") => Err(ErrorCode::Unsupported.into()),
        // A document that is empty or something else than its name says.
        (
            FileKind::Pdf | FileKind::Document | FileKind::Spreadsheet | FileKind::Presentation,
            _,
        ) => Err(ErrorCode::Corrupt.into()),
        // Among these are many texts, such as `README`, subtitles and settings.
        (FileKind::Other | FileKind::Shortcut, _) | (_, "svg") => match form(false) {
            Some(Form::Page) => html::read(file, text),
            Some(Form::Message) => mime::read(file, text),
            Some(_) => plain::read(file, text),
            None => Err(ErrorCode::Unsupported.into()),
        },
        _ => Err(ErrorCode::Unsupported.into()),
    }
}

type ReadXml = fn(&str, &mut Text) -> Result<(), Stop>;

/// What a text is, whatever the name of the file says.
enum Form {
    /// A document in one XML file, with its reader.
    Xml(ReadXml),
    Page,
    /// Mail, or a web page saved in one file.
    Message,
    Plain,
}

impl Form {
    /// `None` for contents that are not text. `named` says that the name promises text.
    fn of(head: &[u8], named: bool) -> Option<Self> {
        let sample = plain::sample(head, named)?;
        let sample = sample.trim_start();
        if mime::is_message(sample) {
            return Some(Self::Message);
        }
        if sample.starts_with('<') {
            let readers: [(&str, ReadXml); 4] = [
                ("<office:document", open::read_flat),
                ("<w:wordDocument", office::office_text),
                ("<pkg:package", office::office_text),
                (
                    "urn:schemas-microsoft-com:office:spreadsheet",
                    sheets::read_flat,
                ),
            ];
            let reader = readers.iter().find(|(mark, _)| sample.contains(mark));
            // Pages that Excel saves have the last mark, too.
            if let Some((_, reader)) = reader
                && !sample.contains("<html")
            {
                return Some(Self::Xml(*reader));
            }
        }
        let start = sample.to_ascii_lowercase();
        let first = [
            "<!doctype html",
            "<html",
            "<head",
            "<body",
            "<table",
            "<meta",
        ];
        let is_page = first.iter().any(|mark| start.starts_with(mark))
            || start.starts_with('<') && start.contains("<html");
        Some(if is_page { Self::Page } else { Self::Plain })
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Text and page of every paragraph.
    pub type Found = Vec<(String, u32)>;

    impl Text<'_> {
        pub fn unlimited() -> Self {
            Self::new(&|| {}, Trouble::default(), Duration::MAX)
        }
    }

    pub fn collect(reader: impl FnOnce(&mut Text) -> Result<(), Stop>) -> Result<Found, ErrorCode> {
        let mut text = Text::unlimited();
        match reader(&mut text) {
            Ok(()) | Err(Stop::Full) => Ok(found(text).0),
            Err(Stop::Failed(error)) => Err(error.code),
        }
    }

    /// Also tells whether something was left out.
    fn found(text: Text) -> (Found, bool) {
        let table = TextTable {
            paragraphs: text.paragraphs,
            truncated: text.truncated,
        };
        let paragraphs = table.read(text.text.as_bytes()).unwrap();
        let page = |p: Paragraph| (p.text, p.page.unwrap_or(0));
        (paragraphs.into_iter().map(page).collect(), text.truncated)
    }

    pub fn read_path(path: &Path) -> Result<(Found, bool), ErrorCode> {
        let text = extract(path, &|| {});
        text.map(found).map_err(|error| error.code)
    }

    /// Reads these contents from a file of this name.
    pub fn read_file(name: &str, contents: &[u8]) -> Result<(Found, bool), ErrorCode> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let folder = format!("gf-media-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, contents).unwrap();
        let result = std::panic::catch_unwind(|| read_path(&path));
        std::fs::remove_dir_all(&folder).unwrap();
        result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }

    pub fn collect_file(name: &str, contents: &[u8]) -> Result<Found, ErrorCode> {
        read_file(name, contents).map(|(found, _)| found)
    }
}

#[cfg(test)]
mod tests;
