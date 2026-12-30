//! All text of a document, for the content index. Runs in the separate process.

mod html;
mod legacy;
mod office;
mod pdf;
mod plain;
mod rtf;
mod sheets;
mod zipped;

use crate::source::{Source, Trouble};
use gf_contracts::media::Paragraph;
use gf_contracts::{ErrorCode, ErrorInfo, FileKind};
use gf_worker::{Answer, Call, FilePath, Services};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek};
use std::path::Path;

/// See `ExtractedText`. Most books have less than 2 MB of text.
const MOST_TEXT: usize = 16 << 20;
const MOST_PARAGRAPHS: usize = 200_000;
/// Longer paragraphs, such as a minified script, are divided.
const LONGEST_PARAGRAPH: usize = 16 << 10;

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
    alive: &'a dyn Fn(),
}

impl Text<'_> {
    /// Paragraphs that follow are on this page, from 1; 0 for none.
    fn page(&mut self, page: u32) {
        (self.alive)();
        self.page = page;
    }

    /// Adds a paragraph. Runs of white space become one space.
    fn add(&mut self, paragraph: &str) -> Result<(), Full> {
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
                (self.alive)();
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

fn extract<'a>(path: &Path, alive: &'a dyn Fn()) -> Result<Text<'a>, ErrorInfo> {
    let mut text = Text {
        text: String::new(),
        paragraphs: vec![],
        page: 0,
        truncated: false,
        alive,
    };
    let trouble = Trouble::default();
    match read(path, &mut text, trouble.clone()) {
        Err(Stop::Failed(error)) => Err(trouble.take().unwrap_or(error)),
        // A reader that keeps what stands before the damage must not take this for damage.
        Ok(()) | Err(Stop::Full) => trouble.take().map_or(Ok(text), Err),
    }
}

fn read(path: &Path, text: &mut Text, trouble: Trouble) -> Result<(), Stop> {
    let mut file = Source::open(path, text.alive, trouble).map_err(Stop::Failed)?;
    let mut head = Vec::new();
    file.by_ref().take(1024).read_to_end(&mut head)?;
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
    if head.windows(5).any(|window| window == b"%PDF-") {
        return pdf::read(file, text);
    }
    let extension = path.extension().and_then(|extension| extension.to_str());
    let extension = extension.unwrap_or("").to_ascii_lowercase();
    match (FileKind::of_extension(&extension), extension.as_str()) {
        (_, "html" | "htm" | "xhtml") => html::read(file, text),
        (FileKind::Text | FileKind::Code, _) | (_, "csv" | "tsv") => plain::read(file, text),
        // A document that is empty or something else than its name says.
        (
            FileKind::Pdf | FileKind::Document | FileKind::Spreadsheet | FileKind::Presentation,
            _,
        ) if extension != "pages" && extension != "numbers" && extension != "key" => {
            Err(ErrorCode::Corrupt.into())
        }
        _ => Err(ErrorCode::Unsupported.into()),
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// Text and page of every paragraph.
    pub fn collect(
        reader: impl FnOnce(&mut Text) -> Result<(), Stop>,
    ) -> Result<Vec<(String, u32)>, ErrorCode> {
        let mut text = Text {
            text: String::new(),
            paragraphs: vec![],
            page: 0,
            truncated: false,
            alive: &|| {},
        };
        match reader(&mut text) {
            Ok(()) | Err(Stop::Full) => {}
            Err(Stop::Failed(error)) => return Err(error.code),
        }
        let table = TextTable {
            paragraphs: text.paragraphs,
            truncated: text.truncated,
        };
        let paragraphs = table.read(text.text.as_bytes()).unwrap();
        Ok(paragraphs
            .into_iter()
            .map(|p| (p.text, p.page.unwrap_or(0)))
            .collect())
    }
}

#[cfg(test)]
mod tests;
