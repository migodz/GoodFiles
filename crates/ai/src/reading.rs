//! Documents in pieces that fit a model.

use crate::job::{Item, Job};
use crate::model::tokens;
use gf_contracts::ai::ReadCategory;
use gf_contracts::media::{Paragraph, Picture};
use gf_contracts::{ErrorCode, FileKind};
use gf_runtime::Result;

/// Tokens of a line that names a page, at most.
const PAGE_MARK: usize = 7;

/// Tokens of a prompt that are not kept for the document: the task and the marks around it.
const FOR_TASK: usize = 900;

/// Tokens for data in one prompt: `wanted`, or less when the model has no room for them.
pub fn room(job: &Job, wanted: usize) -> usize {
    job.model.room().saturating_sub(FOR_TASK).clamp(200, wanted)
}

pub enum Document {
    Text(Text),
    /// It has no text, such as a photo or a scan. Of several pages, only the first is seen.
    Picture {
        picture: Picture,
        pages: bool,
    },
}

pub struct Text {
    pub paragraphs: Vec<Paragraph>,
    /// The highest page number; 0 without pages.
    pub pages: u32,
    pub truncated: bool,
}

/// Fails with `unsupported` when there is nothing to read: no text, and no picture or one that
/// the user did not allow.
pub fn read(job: &Job, item: &Item) -> Result<Document> {
    let text = match job.text(item) {
        Ok(text) => Some(text).filter(|text| !text.paragraphs.is_empty()),
        Err(error) if error.code == ErrorCode::Unsupported => None,
        Err(error) => return Err(error),
    };
    if let Some(text) = text {
        return Ok(Document::Text(Text {
            pages: text
                .paragraphs
                .iter()
                .filter_map(|p| p.page)
                .max()
                .unwrap_or(0),
            paragraphs: text.paragraphs,
            truncated: text.truncated,
        }));
    }
    if !job.may_read(ReadCategory::Images) || item.kind == FileKind::Folder {
        return Err(ErrorCode::Unsupported.into());
    }
    Ok(Document::Picture {
        picture: job.picture(item)?,
        pages: item.kind != FileKind::Image,
    })
}

impl Text {
    /// Leaves out what comes after `longest` tokens, but never everything.
    pub fn limit(&mut self, longest: usize) {
        let mut all = 0;
        let end = self.paragraphs.iter().position(|paragraph| {
            all += tokens(&paragraph.text);
            all > longest
        });
        if let Some(end) = end {
            self.paragraphs.truncate(end.max(1));
            self.truncated = true;
        }
    }
}

/// Neighbouring paragraphs that together have at most `longest` tokens as [`with_pages`] writes
/// them. A longer paragraph is divided.
pub fn chunks(paragraphs: &[Paragraph], longest: usize) -> Vec<Vec<Paragraph>> {
    let mut chunks = vec![];
    let mut chunk: Vec<Paragraph> = vec![];
    let mut left = longest;
    for paragraph in paragraphs {
        for text in divide(&paragraph.text, longest.saturating_sub(PAGE_MARK)) {
            let new_page = chunk.last().is_none_or(|last| last.page != paragraph.page);
            let mark = if new_page { PAGE_MARK } else { 0 };
            let size = tokens(text) + mark;
            if size > left && !chunk.is_empty() {
                chunks.push(std::mem::take(&mut chunk));
                left = longest;
            }
            left = left.saturating_sub(size);
            chunk.push(Paragraph {
                text: text.to_owned(),
                page: paragraph.page,
            });
        }
    }
    chunks.extend((!chunk.is_empty()).then_some(chunk));
    chunks
}

/// Pieces of at most `longest` tokens, which together are the whole text. They end after a
/// sentence where there is one, or else at a space.
pub fn divide(mut text: &str, longest: usize) -> Vec<&str> {
    let mut pieces = vec![];
    while tokens(text) > longest {
        // As many characters as fit in any case.
        let most = text
            .char_indices()
            .nth(longest.max(1))
            .map_or(text.len(), |(at, _)| at);
        let most = if text.is_char_boundary(most * 2) && tokens(&text[..most * 2]) <= longest {
            most * 2
        } else {
            most
        };
        let after = |found: &dyn Fn(usize, char) -> bool| {
            let mut all = text[..most].char_indices().rev();
            let last = all.find(|(at, c)| found(*at, *c));
            last.map(|(at, c)| at + c.len_utf8())
                .filter(|end| *end > most / 2)
        };
        let sentence = |at: usize, c: char| {
            "。！？；\n".contains(c) || c.is_whitespace() && text[..at].ends_with(['.', '!', '?'])
        };
        let end = after(&sentence)
            .or_else(|| after(&|_, c| c.is_whitespace()))
            .unwrap_or(most);
        let (piece, rest) = text.split_at(end);
        pieces.push(piece);
        text = rest;
    }
    if !text.is_empty() {
        pieces.push(text);
    }
    pieces
}

/// The text for the model, with a line before every page.
pub fn with_pages(paragraphs: &[Paragraph]) -> String {
    let mut text = String::new();
    let mut page = None;
    for paragraph in paragraphs {
        if paragraph.page != page
            && let Some(number) = paragraph.page
        {
            text.push_str(&format!("[page {number}]\n"));
        }
        page = paragraph.page;
        text.push_str(paragraph.text.trim());
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paragraph(text: &str, page: Option<u32>) -> Paragraph {
        Paragraph {
            text: text.into(),
            page,
        }
    }

    #[test]
    fn a_long_text_is_divided_without_loss() {
        for text in [
            "这是第一句。这是第二句，比较长一些！".repeat(40),
            "Some words without any end ".repeat(60),
            "x".repeat(900),
        ] {
            let pieces = divide(&text, 50);
            assert!(pieces.iter().all(|piece| tokens(piece) <= 50));
            assert!(pieces.len() < text.chars().count() / 12);
            assert_eq!(pieces.concat(), text);
        }
        assert!(divide(&"句子。".repeat(40), 50)[0].ends_with('。'));
        assert!(divide(&"A sentence. ".repeat(40), 50)[0].ends_with(". "));
        assert!(divide("", 50).is_empty());
    }

    #[test]
    fn chunks_keep_order_and_pages() {
        let paragraphs = [
            paragraph(&"甲".repeat(30), Some(1)),
            paragraph(&"乙".repeat(30), Some(2)),
            paragraph(&"丙".repeat(120), Some(3)),
        ];
        let chunks = chunks(&paragraphs, 64);
        assert!(chunks.iter().all(|chunk| tokens(&with_pages(chunk)) <= 64));
        assert_eq!(chunks[0].len(), 1);
        assert_eq!(
            chunks
                .concat()
                .iter()
                .map(|p| &*p.text)
                .collect::<String>()
                .len(),
            540
        );
        assert_eq!(chunks.last().unwrap()[0].page, Some(3));
        assert!(with_pages(&paragraphs[..2]).starts_with("[page 1]\n甲"));
    }

    #[test]
    fn a_limit_is_told() {
        let mut text = Text {
            paragraphs: vec![paragraph("甲乙丙", None); 5],
            pages: 0,
            truncated: false,
        };
        text.limit(100);
        assert!(!text.truncated);
        text.limit(9);
        assert_eq!((text.paragraphs.len(), text.truncated), (2, true));
        text.limit(1);
        assert_eq!(text.paragraphs.len(), 1);
    }
}
