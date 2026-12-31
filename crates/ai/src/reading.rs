//! Documents in pieces that fit a model.

use crate::job::{Item, Job};
use crate::model::{fitting, tokens};
use gf_contracts::ErrorCode;
use gf_contracts::media::Paragraph;
use gf_runtime::Result;

/// Tokens of a prompt that are not kept for the document: the task and the marks around it.
const FOR_TASK: usize = 900;

/// Tokens for data in one prompt: `wanted`, or less when the model has no room for them.
pub fn room(job: &Job, wanted: usize) -> usize {
    job.model.room().saturating_sub(FOR_TASK).clamp(200, wanted)
}

pub struct Text {
    pub paragraphs: Vec<Paragraph>,
    /// The highest page number; 0 without pages.
    pub pages: u32,
    pub truncated: bool,
}

/// Fails with `unsupported` for what has no text, such as a photo or a scan.
pub fn read(job: &Job, item: &Item) -> Result<Text> {
    let text = job.text(item)?;
    if text.paragraphs.is_empty() {
        return Err(ErrorCode::Unsupported.into());
    }
    let pages = text.paragraphs.iter().filter_map(|p| p.page).max();
    Ok(Text {
        pages: pages.unwrap_or(0),
        paragraphs: text.paragraphs,
        truncated: text.truncated,
    })
}

impl Text {
    /// Leaves out what comes after the first `longest` characters, but never everything. Three
    /// letters or digits count as one character, because a Chinese one says about as much.
    /// [`tokens`] would leave more out of a table only because models split numbers.
    pub fn limit(&mut self, longest: usize) {
        let thirds = |c: char| if c >= '\u{2E80}' { 3 } else { 1 };
        let mut left = longest;
        let end = self.paragraphs.iter().position(|paragraph| {
            let size = paragraph.text.chars().map(thirds).sum::<usize>() / 3 + 1;
            let fits = size <= left;
            left = if fits { left - size } else { left };
            !fits
        });
        let Some(end) = end else {
            return;
        };
        self.truncated = true;
        // A text file without line breaks is a single paragraph.
        let text = &mut self.paragraphs[end].text;
        let mut all = 0;
        let cut = text.char_indices().find(|(at, c)| {
            all += thirds(*c);
            all >= left * 3 && (*at > 0 || end > 0)
        });
        text.truncate(cut.map_or(text.len(), |(at, _)| at));
        let kept = end + usize::from(!text.is_empty());
        self.paragraphs.truncate(kept);
    }
}

/// Tokens of the line that [`with_pages`] writes before a page.
fn page_mark(page: Option<u32>) -> usize {
    page.map_or(0, |number| tokens(&page_line(number)))
}

fn page_line(number: u32) -> String {
    format!("[page {number}]\n")
}

/// Neighbouring paragraphs that together have at most `longest` tokens as [`with_pages`] writes
/// them. A longer paragraph is divided.
pub fn chunks(paragraphs: &[Paragraph], longest: usize) -> Vec<Vec<Paragraph>> {
    let mut chunks = vec![];
    let mut chunk: Vec<Paragraph> = vec![];
    let mut left = longest;
    for paragraph in paragraphs {
        let mark = page_mark(paragraph.page);
        // The end of the line is one more.
        for text in divide(&paragraph.text, longest.saturating_sub(mark + 1)) {
            let mut size = tokens(text) + 1;
            if chunk.last().is_some_and(|last| last.page != paragraph.page) {
                size += mark;
            }
            if size > left && !chunk.is_empty() {
                chunks.push(std::mem::take(&mut chunk));
            }
            if chunk.is_empty() {
                left = longest;
                size = tokens(text) + 1 + mark;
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
/// sentence where there is one, or else at a space. No piece is empty, even if not a single
/// character fits.
pub fn divide(mut text: &str, longest: usize) -> Vec<&str> {
    let mut pieces = vec![];
    loop {
        let one = text.chars().next().map_or(0, char::len_utf8);
        let most = fitting(text, longest).max(one);
        if most == text.len() {
            break;
        }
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
            text.push_str(&page_line(number));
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

    /// Such as emoji, which take several tokens each.
    #[test]
    fn pieces_of_any_text_fit() {
        let characters = [
            'a', ' ', '7', '。', 'é', 'я', '合', '𠮷', '😀', '\n', '\u{301}',
        ];
        for one in characters {
            for other in characters {
                let text = format!("{one}{other}{other}").repeat(400);
                let pieces = divide(&text, 50);
                assert!(pieces.iter().all(|piece| tokens(piece) <= 50), "{text}");
                assert_eq!(pieces.concat(), text);
                // Not much smaller than they may be either.
                assert!(pieces.len() <= tokens(&text) / 24 + 1, "{text}");
            }
        }
        // Not even one fits, but the text has to end.
        assert_eq!(divide("😀😀", 2), ["😀", "😀"]);
    }

    #[test]
    fn chunks_of_any_text_fit() {
        for text in ["a", "7", "😀", "合同", "12,5"] {
            for page in [None, Some(7), Some(123_456)] {
                let short = vec![paragraph(text, page); 500];
                let pages = (0..500).map(|n| paragraph(text, page.map(|page| page + n)));
                let long = [paragraph(&text.repeat(500), page)];
                for all in [short, pages.collect(), long.into()] {
                    for chunk in chunks(&all, 200) {
                        let written = with_pages(&chunk);
                        assert!(tokens(&written) <= 200, "{text} {page:?}");
                    }
                }
            }
        }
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

    /// A text file without line breaks can have millions of characters.
    #[test]
    fn a_paragraph_that_is_too_long_is_cut() {
        for (long, kept) in [("7".repeat(9_000), 297), ("合".repeat(9_000), 99)] {
            let mut text = Text {
                paragraphs: vec![paragraph(&long, None), paragraph("b", None)],
                pages: 0,
                truncated: false,
            };
            text.limit(100);
            assert_eq!(text.paragraphs.len(), 1);
            assert!(text.truncated);
            let left = text.paragraphs[0].text.chars().count();
            assert!((kept..kept + 3).contains(&left), "{left}");
        }
    }
}
