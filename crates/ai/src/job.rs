//! What one task works with.

use crate::model::{Answer, Heard, Model, Part, Prompt, Sound, fitting, tokens};
use crate::searches::Searches;
use gf_access::Closed;
use gf_contracts::ai::{AiUpdate, ReadCategory};
use gf_contracts::media::{
    self, CancelExtraction, ExtractText, ExtractTextParams, ExtractedText, Extraction, GetPicture,
    GetProperties, GetSound, ItemParams, Picture, PictureParams, PropertyValue, SoundParams, TAKEN,
};
use gf_contracts::path::path_text;
use gf_contracts::{ErrorCode, ErrorInfo, FileKind, ItemRef, TimestampMs};
use gf_runtime::{CancelToken, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, UNIX_EPOCH};

/// Longer side of the pictures that a model gets.
const PICTURE_SIZE: u32 = 512;

pub const CHECK_EVERY: Duration = Duration::from_millis(50);

/// A request that was checked: the model is ready, and the user allowed what it reads.
#[derive(Clone)]
pub struct Job<'a> {
    pub ctx: &'a Context,
    /// Receives every result.
    pub report: &'a (dyn Fn(AiUpdate) + Sync),
    pub model: &'a dyn Model,
    /// Of the whole task.
    pub task: &'a CancelToken,
    /// Can also end only a part of the task.
    pub cancel: &'a CancelToken,
    /// Everything else must not reach the model.
    pub allowed: Vec<ReadCategory>,
    /// Of what the model writes for the user, as a BCP 47 tag.
    pub language: String,
    pub closed: Closed,
    /// Whether the model turned out not to accept pictures.
    pub blind: Arc<AtomicBool>,
    pub searches: &'a Searches,
}

impl Job<'_> {
    /// Every question to the model goes through here.
    pub fn ask(&self, prompt: &Prompt, written: &mut dyn FnMut(&str)) -> Result<Answer> {
        self.task.check()?;
        self.model.ask(prompt, self.cancel, written)
    }

    /// The same for recordings.
    pub fn hear(&self, sound: &Sound) -> Result<Vec<Heard>> {
        self.task.check()?;
        self.model.hear(sound, self.cancel)
    }

    pub fn may_read(&self, category: ReadCategory) -> bool {
        self.allowed.contains(&category)
    }

    /// Whether pictures are of use where the task can do without them.
    pub fn sees(&self) -> bool {
        self.may_read(ReadCategory::Images) && !self.blind.load(Ordering::Relaxed)
    }

    /// Fails with `excluded` for an item in a closed folder.
    pub fn item(&self, item: &ItemRef) -> Result<Item> {
        let mut items = self.items(std::slice::from_ref(item))?;
        items.pop().ok_or_else(|| ErrorCode::Internal.into())
    }

    pub fn items(&self, items: &[ItemRef]) -> Result<Vec<Item>> {
        let (items, closed, cancel) = (items.to_vec(), self.closed.clone(), self.cancel.clone());
        let look = move |ctx: &Context| {
            let item = |item| {
                cancel.check()?;
                let path = ctx.path_of(item)?;
                let written = path_text(&path);
                let looked = closed.check(&path).and_then(|_| Item::at(path));
                looked.map_err(|error| error.at(written))
            };
            items.iter().map(item).collect()
        };
        self.wait(look, || {})
    }

    /// Where the item or folder really is. Fails with `excluded` for one that is closed.
    pub fn open(&self, path: PathBuf) -> Result<PathBuf> {
        let closed = self.closed.clone();
        let check = move |_: &Context| {
            let checked = closed.check(&path);
            checked.map_err(|error| error.at(path_text(&path)))
        };
        self.wait(check, || {})
    }

    /// Enough of a file for the model to tell what it is about: the picture, or the beginning
    /// of the text with at most `longest` tokens. `None` when it has neither, or when the user
    /// did not allow it.
    pub fn glimpse(&self, item: &Item, longest: usize) -> Result<Option<Part>> {
        let seen = match item.kind {
            FileKind::Image | FileKind::Video | FileKind::Design if self.sees() => {
                self.picture(item).map(Part::Picture)
            }
            FileKind::Document
            | FileKind::Spreadsheet
            | FileKind::Presentation
            | FileKind::Pdf
            | FileKind::Text
            | FileKind::Code
                if self.may_read(ReadCategory::Contents) =>
            {
                self.text(item)
                    .map(|text| Part::Text(beginning(&text, longest)))
            }
            _ => return Ok(None),
        };
        match seen {
            Ok(Part::Text(text)) if text.is_empty() => Ok(None),
            Ok(part) => Ok(Some(part)),
            Err(error) if error.code == ErrorCode::Unsupported => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn picture(&self, item: &Item) -> Result<Picture> {
        if !self.may_read(ReadCategory::Images) {
            return Err(ErrorCode::ConsentRequired.into());
        }
        let params = PictureParams {
            item: item.reference(),
            size: PICTURE_SIZE,
        };
        self.wait(move |ctx| ctx.call::<GetPicture>(params), || {})
    }

    pub fn text(&self, item: &Item) -> Result<ExtractedText> {
        self.extract(|extraction| {
            let params = ExtractTextParams {
                item: item.reference(),
                extraction,
            };
            move |ctx: &Context| ctx.call::<ExtractText>(params)
        })
    }

    /// The part of a recording from `start_ms` on.
    pub fn sound(&self, item: &Item, start_ms: f64, longest_ms: f64) -> Result<media::Sound> {
        self.extract(|extraction| {
            let params = SoundParams {
                item: item.reference(),
                start_ms,
                longest_ms,
                extraction,
            };
            move |ctx: &Context| ctx.call::<GetSound>(params)
        })
    }

    /// Reads the contents of a file. `ask` gets the number by which this can be cancelled.
    fn extract<T: Send + 'static, A>(&self, ask: impl FnOnce(u32) -> A) -> Result<T>
    where
        A: FnOnce(&Context) -> Result<T> + Send + 'static,
    {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        if !self.may_read(ReadCategory::Contents) {
            return Err(ErrorCode::ConsentRequired.into());
        }
        // Other modules count from 0, this one from the middle.
        let extraction = (1 << 31) | NEXT.fetch_add(1, Ordering::Relaxed);
        self.wait(ask(extraction), || {
            let _ = self.ctx.call::<CancelExtraction>(Extraction { extraction });
        })
    }

    /// When the picture was taken, as the file tells.
    pub fn taken(&self, item: &Item) -> Option<TimestampMs> {
        if !matches!(item.kind, FileKind::Image | FileKind::Video) {
            return None;
        }
        let params = ItemParams {
            item: item.reference(),
        };
        let found = self
            .wait(move |ctx| ctx.call::<GetProperties>(params), || {})
            .ok()?;
        found.items.into_iter().find_map(|p| match p.value {
            PropertyValue::Time(time) if p.key == TAKEN => Some(time),
            _ => None,
        })
    }

    pub fn wait<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&Context) -> Result<T> + Send + 'static,
        stop: impl Fn(),
    ) -> Result<T> {
        // The user may have withdrawn a permission.
        let task = self.task.clone();
        let ask = move |ctx: &Context| task.check().and_then(|()| ask(ctx));
        wait(self.ctx, self.cancel, ask, stop)
    }
}

/// Asks another module or a drive, and stops waiting for it when the task is cancelled.
pub fn wait<T: Send + 'static>(
    ctx: &Context,
    cancel: &CancelToken,
    ask: impl FnOnce(&Context) -> Result<T> + Send + 'static,
    stop: impl Fn(),
) -> Result<T> {
    cancel.check()?;
    let (answer, answered) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name("ai-wait".into())
        .spawn(move || {
            let _ = answer.send(ask(&ctx));
        })
        .map_err(|_| ErrorCode::OutOfMemory)?;
    loop {
        match answered.recv_timeout(CHECK_EVERY) {
            Ok(answer) => return answer,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(ErrorCode::Internal.into()),
        }
        if cancel.is_cancelled() {
            stop();
            return Err(ErrorCode::Cancelled.into());
        }
    }
}

/// The first paragraphs, with at most `longest` tokens.
fn beginning(text: &ExtractedText, longest: usize) -> String {
    let mut beginning = String::new();
    let mut left = longest;
    for paragraph in &text.paragraphs {
        // With the end of the line.
        let size = tokens(&paragraph.text) + 1;
        if size > left {
            beginning.push_str(&paragraph.text[..fitting(&paragraph.text, left)]);
            break;
        }
        left -= size;
        beginning.push_str(&paragraph.text);
        beginning.push('\n');
    }
    beginning.truncate(beginning.trim_end().len());
    beginning
}

/// A file or folder, as it was when the task began.
#[derive(Debug, Clone)]
pub struct Item {
    /// As the user sees it. Links in it are resolved only to check the access.
    pub path: PathBuf,
    /// With extension.
    pub name: String,
    pub kind: FileKind,
    /// `None` for folders.
    pub size: Option<u64>,
    pub modified_ms: Option<TimestampMs>,
}

impl Item {
    pub fn at(path: PathBuf) -> Result<Self> {
        let info = std::fs::metadata(&path).map_err(|error| ErrorInfo::from_io(&error))?;
        let kind = if info.is_dir() {
            FileKind::Folder
        } else {
            let extension = path.extension().unwrap_or_default();
            FileKind::of_extension(&extension.to_string_lossy())
        };
        let modified = info.modified().ok();
        Ok(Self {
            name: path_text(path.file_name().map_or(path.as_path(), Path::new)),
            kind,
            size: (!info.is_dir()).then_some(info.len()),
            modified_ms: modified
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .and_then(|time| i64::try_from(time.as_millis()).ok()),
            path,
        })
    }

    pub fn reference(&self) -> ItemRef {
        ItemRef::Path {
            path: path_text(&self.path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_contracts::media::Paragraph;

    #[test]
    fn the_beginning_of_any_text_fits() {
        for text in ["a", "7", "😀", "合同", "12,5 𠮷", "a\nb"] {
            for times in [1, 40, 2_000] {
                let paragraph = Paragraph {
                    text: text.repeat(times),
                    page: None,
                };
                let all = ExtractedText {
                    paragraphs: vec![paragraph; 300],
                    truncated: false,
                };
                let beginning = beginning(&all, 200);
                let size = tokens(&beginning);
                assert!((100..=200).contains(&size), "{text} {times}: {size}");
            }
        }
    }
}
