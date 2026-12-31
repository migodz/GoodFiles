//! Saves finished translations, tables and transcripts as new files. `ops` creates the file, so that it can
//! be undone like any other.

use crate::office;
use gf_contracts::ai::{AiUpdate, BlockStyle, ExtractedTable, TextBlock, Transcript};
use gf_contracts::ops::{
    Operation, OperationState, OperationStatus, Origin, Start, StartOperation, TaskParams,
};
use gf_contracts::path::path_text;
use gf_contracts::{ErrorCode, ErrorInfo, FileKind, TaskId};
use gf_runtime::{Context, Result, WindowId};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Results that are kept, over all windows.
const KEPT: usize = 20;
/// Another process of the application may still use a file that is younger.
const LEFT_OVER: Duration = Duration::from_hours(24);
/// Longest name that Windows allows, in UTF-16 units.
const LONGEST_NAME: usize = 255;

/// Gathers what a task sends.
#[derive(Default)]
pub struct Gathered(Mutex<Parts>);

#[derive(Default)]
struct Parts {
    target: String,
    blocks: Vec<TextBlock>,
    tables: Vec<ExtractedTable>,
}

impl Gathered {
    pub fn add(&self, update: &AiUpdate) {
        let mut parts = lock(&self.0);
        match update {
            AiUpdate::Translation { target, blocks } => {
                parts.target.clone_from(target);
                parts.blocks.extend_from_slice(blocks);
            }
            AiUpdate::Tables { tables } => parts.tables.extend_from_slice(tables),
            _ => {}
        }
    }
}

struct Finished {
    task: TaskId,
    window: WindowId,
    /// The document that it was made from.
    source: PathBuf,
    /// In which the user reads the interface.
    language: String,
    parts: Parts,
}

pub struct Saves {
    /// For files on their way to `ops`; holds nothing else.
    folder: PathBuf,
    finished: Mutex<VecDeque<Arc<Finished>>>,
    copies: Mutex<Copies>,
}

/// Files that `ops` copies.
#[derive(Default)]
struct Copies {
    count: u32,
    of: HashMap<TaskId, PathBuf>,
    /// Calls of `ops.start` that did not return yet.
    starting: usize,
    /// Tasks of `ops` that ended meanwhile, perhaps one of those.
    ended: Vec<TaskId>,
}

impl Saves {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            finished: Mutex::default(),
            copies: Mutex::default(),
        }
    }

    pub fn keep(
        &self,
        ctx: &Context,
        task: TaskId,
        source: PathBuf,
        language: String,
        all: &Gathered,
    ) {
        let parts = std::mem::take(&mut *lock(&all.0));
        if parts.blocks.is_empty() && parts.tables.is_empty() {
            return;
        }
        let mut finished = lock(&self.finished);
        if finished.len() == KEPT {
            finished.pop_front();
        }
        finished.push_back(Arc::new(Finished {
            task,
            window: ctx.window(),
            source,
            language,
            parts,
        }));
    }

    pub fn window_closed(&self, window: WindowId) {
        lock(&self.finished).retain(|finished| finished.window != window);
    }

    pub fn save(&self, ctx: &Context, task: TaskId) -> Result<TaskParams> {
        let of_task = |f: &&Arc<Finished>| f.task == task && f.window == ctx.window();
        let finished = lock(&self.finished).iter().find(of_task).cloned();
        let finished = finished.ok_or(ErrorCode::NotFound)?;
        self.create(ctx, &finished.source, finished.file()?)
    }

    /// `source` is the recording, whose name the file gets.
    pub fn save_transcript(
        &self,
        ctx: &Context,
        source: &Path,
        transcript: &Transcript,
    ) -> Result<TaskParams> {
        let file = (stem(source), ".txt".into(), spoken(transcript));
        self.create(ctx, source, file)
    }

    /// Beside `source`: a name without extension, the extension with its dot, and the contents.
    fn create(
        &self,
        ctx: &Context,
        source: &Path,
        (stem, extension, contents): (String, String, Vec<u8>),
    ) -> Result<TaskParams> {
        let parent = source.parent().ok_or(ErrorCode::NotFound)?;
        let copy = self.write(&contents, &extension)?;
        let started = (1..100)
            .map(|number| name(&stem, number, &extension))
            .filter(|name| fs::symlink_metadata(parent.join(name)).is_err())
            .map(|name| self.start(ctx, parent, name, &copy))
            .find(
                |started| !matches!(started, Err(error) if error.code == ErrorCode::AlreadyExists),
            )
            .unwrap_or_else(|| Err(ErrorCode::AlreadyExists.into()));
        if started.is_err() {
            let _ = fs::remove_file(copy);
        }
        started
    }

    fn write(&self, contents: &[u8], extension: &str) -> Result<PathBuf> {
        let count = {
            let mut copies = lock(&self.copies);
            copies.count += 1;
            copies.count
        };
        let failed = |error| ErrorInfo::from_io(&error);
        fs::create_dir_all(&self.folder).map_err(failed)?;
        if count == 1 {
            self.remove_left_over();
        }
        let name = format!("{}-{count}{extension}", std::process::id());
        let file = self.folder.join(name);
        fs::write(&file, contents).map_err(|error| {
            // Such as the first part of it, when the disk is full.
            let _ = fs::remove_file(&file);
            failed(error)
        })?;
        Ok(file)
    }

    /// From a time when the application ended early.
    fn remove_left_over(&self) {
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let modified = entry.metadata().and_then(|data| data.modified());
            let age = modified.ok().and_then(|time| time.elapsed().ok());
            if age.is_some_and(|age| age > LEFT_OVER) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    fn start(&self, ctx: &Context, parent: &Path, name: String, copy: &Path) -> Result<TaskParams> {
        lock(&self.copies).starting += 1;
        let started = ctx.call::<Start>(StartOperation {
            operation: Operation::CreateFile {
                parent: path_text(parent),
                name,
                template: Some(path_text(copy)),
            },
            origin: Origin::User,
        });
        let mut copies = lock(&self.copies);
        copies.starting -= 1;
        if let Ok(TaskParams { task }) = started {
            if copies.ended.contains(&task) {
                let _ = fs::remove_file(copy);
            } else {
                copies.of.insert(task, copy.into());
            }
        }
        if copies.starting == 0 {
            copies.ended.clear();
        }
        started
    }

    /// A copy is kept while the user can still try again.
    pub fn operation_changed(&self, status: &OperationStatus) {
        if !matches!(
            status.state,
            OperationState::Done | OperationState::Cancelled
        ) {
            return;
        }
        let mut copies = lock(&self.copies);
        if let Some(copy) = copies.of.remove(&status.task) {
            let _ = fs::remove_file(copy);
        } else if copies.starting > 0 {
            copies.ended.push(status.task);
        }
    }

    pub fn stop(&self) {
        for (_, copy) in lock(&self.copies).of.drain() {
            let _ = fs::remove_file(copy);
        }
    }
}

impl Finished {
    /// Name without extension, extension with its dot, and contents.
    fn file(&self) -> Result<(String, String, Vec<u8>)> {
        let path = &self.source;
        let stem = stem(path);
        let chinese = self.language.starts_with("zh");
        let Parts {
            target,
            blocks,
            tables,
        } = &self.parts;
        if blocks.is_empty() {
            let sheet = if chinese { "表格" } else { "Table" };
            return Ok((stem, ".xlsx".into(), office::workbook(tables, sheet)?));
        }
        let target = language(target, chinese);
        let stem = if chinese {
            format!("{stem}（{target}）")
        } else {
            format!("{stem} ({target})")
        };
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        let markdown = ["md", "markdown"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known));
        Ok(if markdown {
            (stem, format!(".{extension}"), text(blocks, true))
        } else if FileKind::of_extension(&extension) == FileKind::Text {
            (stem, ".txt".into(), text(blocks, false))
        } else {
            (stem, ".docx".into(), office::document(blocks)?)
        })
    }
}

fn stem(path: &Path) -> String {
    path_text(path.file_stem().map_or(path, Path::new))
}

/// A line for each segment, with the time at which it begins. No words of ours, because nobody
/// tells here which language the user reads.
fn spoken(transcript: &Transcript) -> Vec<u8> {
    let mut text = String::new();
    let mut write = |ms: f64, spoken: &str| {
        let seconds = (ms / 1_000.0) as u64;
        let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
        text.push('[');
        if hours > 0 {
            text.push_str(&format!("{hours}:"));
        }
        text.push_str(&format!("{minutes:02}:{seconds:02}] {spoken}\r\n"));
    };
    for segment in &transcript.segments {
        write(segment.start_ms, &segment.text);
    }
    if let Some(until) = transcript.until_ms {
        write(until, "…");
    }
    text.into_bytes()
}

fn text(blocks: &[TextBlock], markdown: bool) -> Vec<u8> {
    let mut text = String::new();
    let mut after_item = false;
    for block in blocks {
        let item = block.style == BlockStyle::ListItem;
        if markdown && !text.is_empty() && !(item && after_item) {
            text.push_str("\r\n");
        }
        after_item = item;
        match block.style {
            BlockStyle::Heading { level } if markdown => {
                text.push_str(&"#".repeat(level.clamp(1, 6).into()));
                text.push(' ');
            }
            BlockStyle::ListItem => text.push_str("- "),
            _ => {}
        }
        for (at, line) in block.text.lines().enumerate() {
            if at > 0 {
                text.push_str("\r\n");
            }
            text.push_str(line);
        }
        text.push_str("\r\n");
    }
    text.into_bytes()
}

/// The name of a file that does not exist yet, short enough for Windows.
fn name(stem: &str, number: u32, extension: &str) -> String {
    let end = match number {
        1 => extension.to_owned(),
        _ => format!(" ({number}){extension}"),
    };
    let mut left = LONGEST_NAME.saturating_sub(end.encode_utf16().count());
    let fits = |c: &char| {
        let length = c.len_utf16();
        let fits = length <= left;
        left -= length.min(left);
        fits
    };
    let stem: String = stem.chars().take_while(fits).collect();
    stem + &end
}

/// What a language is called, or its tag.
fn language(tag: &str, chinese: bool) -> &str {
    #[rustfmt::skip]
    const NAMES: [(&str, &str, &str); 14] = [
        ("zh-TW", "繁体中文", "Traditional Chinese"),
        ("zh-HK", "繁体中文", "Traditional Chinese"),
        ("zh-Hant", "繁体中文", "Traditional Chinese"),
        ("zh", "简体中文", "Simplified Chinese"),
        ("en", "英语", "English"),
        ("ja", "日语", "Japanese"),
        ("ko", "韩语", "Korean"),
        ("fr", "法语", "French"),
        ("de", "德语", "German"),
        ("es", "西班牙语", "Spanish"),
        ("pt", "葡萄牙语", "Portuguese"),
        ("it", "意大利语", "Italian"),
        ("ru", "俄语", "Russian"),
        ("ar", "阿拉伯语", "Arabic"),
    ];
    let known = NAMES.iter().find(|(known, _, _)| {
        tag.strip_prefix(known)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    });
    match known {
        Some((_, name, _)) if chinese => name,
        Some((_, _, name)) => name,
        None => tag,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finished(source: &str, language: &str, target: &str) -> Finished {
        let block = |style, text: &str| TextBlock {
            style,
            text: text.into(),
        };
        Finished {
            task: TaskId(1),
            window: WindowId(1),
            source: source.into(),
            language: language.into(),
            parts: Parts {
                target: target.into(),
                blocks: vec![
                    block(BlockStyle::Heading { level: 2 }, "Title"),
                    block(BlockStyle::ListItem, "a"),
                    block(BlockStyle::ListItem, "b"),
                    block(BlockStyle::Paragraph, "one\ntwo"),
                ],
                tables: vec![],
            },
        }
    }

    #[test]
    fn a_translation_keeps_the_format_of_plain_text() {
        let (stem, extension, contents) = finished("a/说明.MD", "zh-CN", "en").file().unwrap();
        assert_eq!((stem.as_str(), extension.as_str()), ("说明（英语）", ".MD"));
        let expected = "## Title\r\n\r\n- a\r\n- b\r\n\r\none\r\ntwo\r\n";
        assert_eq!(String::from_utf8(contents).unwrap(), expected);

        let (stem, extension, contents) = finished("a/x.log", "en", "zh-CN").file().unwrap();
        assert_eq!(stem, "x (Simplified Chinese)");
        assert_eq!(extension, ".txt");
        assert!(contents.starts_with(b"Title\r\n- a\r\n"));

        let (_, extension, contents) = finished("a/x.pdf", "en", "xx").file().unwrap();
        assert_eq!(extension, ".docx");
        assert!(contents.starts_with(b"PK"));
    }

    #[test]
    fn names_are_numbered_and_fit() {
        assert_eq!(name("a", 1, ".txt"), "a.txt");
        assert_eq!(name("a", 2, ".txt"), "a (2).txt");
        let long = name(&"😀".repeat(200), 12, ".docx");
        assert!(long.encode_utf16().count() <= LONGEST_NAME);
        assert!(long.ends_with(" (12).docx"));
    }

    #[test]
    fn languages_have_names() {
        assert_eq!(language("en-GB", true), "英语");
        assert_eq!(language("zh-TW", false), "Traditional Chinese");
        assert_eq!(language("est", false), "est");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_that_could_not_be_written_whole_is_removed() {
        let folder = crate::testing::scratch();
        let saves = Saves::new(folder.clone());
        // Everything written there meets a full disk.
        let file = folder.join(format!("{}-1.docx", std::process::id()));
        std::os::unix::fs::symlink("/dev/full", &file).unwrap();
        let error = saves.write(b"text", ".docx").unwrap_err();
        assert_eq!(error.code, ErrorCode::DiskFull);
        assert!(fs::symlink_metadata(&file).is_err());
        fs::remove_dir_all(folder).unwrap();
    }
}
