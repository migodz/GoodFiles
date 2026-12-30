//! Markdown, as it is meant to look.

use super::{Spans, Tables, Writer, web_link};
use crate::text::html::{Token, tokens, unescape};
use crate::text::pdf::script::{is_wide, wide_end};
use crate::text::{Full, Stop};
use gf_contracts::media::{Block, Span};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

pub fn read(text: &str, writer: &mut Writer) -> Result<(), Stop> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut reader = Reader::default();
    for event in Parser::new_ext(text, options) {
        match event {
            Event::Start(tag) => reader.start(tag, writer)?,
            Event::End(tag) => reader.end(tag, writer)?,
            Event::Text(text) => match (&mut reader.code, reader.ignored) {
                (Some((_, code)), _) => code.push_str(&text),
                (None, false) => {
                    reader.join(&text);
                    reader.spans.push(&text, &reader.look);
                }
                (None, true) => {}
            },
            Event::Code(text) => {
                reader.join(&text);
                let look = Span {
                    code: true,
                    ..reader.look.clone()
                };
                reader.spans.push(&text, &look);
            }
            // Never interpreted: tags are left out and the text between them is shown.
            Event::Html(html) => {
                for token in tokens(&html) {
                    if let Token::Text(raw) = token {
                        let mut text = String::new();
                        unescape(raw, &mut text);
                        reader.spans.push_flowing(&text, &Span::default());
                    }
                }
            }
            Event::InlineHtml(tag) => {
                if tag.to_ascii_lowercase().starts_with("<br") {
                    reader.spans.push("\n", &reader.look);
                }
            }
            Event::SoftBreak => reader.line_ended = true,
            Event::HardBreak => reader.spans.push("\n", &reader.look),
            Event::Rule => writer.add(Block::Rule)?,
            Event::TaskListMarker(done) => {
                if let Some(item) = &mut reader.item {
                    item.1 = Some(done);
                }
            }
            _ => {}
        }
    }
    Ok(reader.end_paragraph(writer)?)
}

#[derive(Default)]
struct Reader {
    spans: Spans,
    look: Span,
    /// Look before each element that changes it.
    looks: Vec<Span>,
    heading: Option<u8>,
    lists: Vec<Option<u64>>,
    /// Number of the item whose first paragraph has not come yet, and whether it is done.
    item: Option<(Option<String>, Option<bool>)>,
    quotes: usize,
    /// Language and text of the block of code that is open.
    code: Option<(Option<String>, String)>,
    tables: Tables,
    line_ended: bool,
    ignored: bool,
}

impl Reader {
    fn start(&mut self, tag: Tag, writer: &mut Writer) -> Result<(), Full> {
        let mut look = self.look.clone();
        match tag {
            Tag::Emphasis => look.italic = true,
            Tag::Strong => look.bold = true,
            Tag::Strikethrough => look.strike = true,
            Tag::Link { dest_url, .. } => look.link = web_link(&dest_url),
            // Its description stands for it.
            Tag::Image { .. } => {}
            tag => return self.block(tag, writer),
        }
        self.looks.push(std::mem::replace(&mut self.look, look));
        Ok(())
    }

    fn block(&mut self, tag: Tag, writer: &mut Writer) -> Result<(), Full> {
        self.end_paragraph(writer)?;
        match tag {
            Tag::Heading { level, .. } => self.heading = Some(level as u8),
            Tag::BlockQuote(_) => self.quotes += 1,
            Tag::CodeBlock(kind) => {
                let language = match &kind {
                    CodeBlockKind::Fenced(info) => info.split([' ', ',', '{']).next(),
                    CodeBlockKind::Indented => None,
                };
                let language = language.filter(|language| !language.is_empty());
                let language = language.map(str::to_ascii_lowercase);
                self.code = Some((language, String::new()));
            }
            Tag::List(first) => self.lists.push(first),
            Tag::Item => {
                let number = self.lists.last_mut().and_then(|next| {
                    let next = next.as_mut()?;
                    let number = format!("{next}.");
                    *next = next.saturating_add(1);
                    Some(number)
                });
                self.item = Some((number, None));
            }
            Tag::Table(_) => self.tables.begin(true),
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = self.tables.current() {
                    table.row();
                }
            }
            Tag::MetadataBlock(_) => self.ignored = true,
            _ => {}
        }
        Ok(())
    }

    fn end(&mut self, tag: TagEnd, writer: &mut Writer) -> Result<(), Full> {
        if matches!(
            tag,
            TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Link
                | TagEnd::Image
        ) {
            self.look = self.looks.pop().unwrap_or_default();
            return Ok(());
        }
        self.end_paragraph(writer)?;
        match tag {
            TagEnd::Heading(_) => self.heading = None,
            TagEnd::BlockQuote(_) => self.quotes = self.quotes.saturating_sub(1),
            TagEnd::CodeBlock => {
                if let Some((language, mut text)) = self.code.take() {
                    text.truncate(text.trim_end().len());
                    writer.add(Block::Code { text, language })?;
                }
            }
            TagEnd::List(_) => {
                self.lists.pop();
            }
            TagEnd::Item => self.item = None,
            TagEnd::TableCell => {
                if let Some(table) = self.tables.current() {
                    table.end_cell();
                }
            }
            TagEnd::Table => self.tables.end(writer)?,
            TagEnd::MetadataBlock(_) => self.ignored = false,
            _ => {}
        }
        Ok(())
    }

    /// A line end before this text is a space, but not between Chinese characters.
    fn join(&mut self, next: &str) {
        if std::mem::take(&mut self.line_ended)
            && !(wide_end(self.spans.last()) && next.starts_with(is_wide))
        {
            self.spans.push(" ", &self.look);
        }
    }

    fn end_paragraph(&mut self, writer: &mut Writer) -> Result<(), Full> {
        self.line_ended = false;
        let text = self.spans.take().finish();
        if text.is_empty() {
            return Ok(());
        }
        if let Some(table) = self.tables.current() {
            table.write(text);
            return Ok(());
        }
        writer.add(if let Some(level) = self.heading {
            Block::Heading { level, text }
        } else if let Some((number, done)) = self.item.take() {
            Block::ListItem {
                level: self.lists.len().clamp(1, 9) as u8 - 1,
                number,
                done,
                text,
            }
        } else if self.quotes > 0 {
            Block::Quote { text }
        } else {
            Block::Paragraph { text }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::outline;
    use super::*;

    fn blocks(text: &str) -> String {
        let mut writer = Writer::new(&|| {});
        read(text, &mut writer).unwrap();
        outline(&writer.finish(None).part(0))
    }

    #[test]
    fn every_element_becomes_its_block() {
        let text = "---\ntitle: 隐藏\n---\n# 标题 `代码`\n\n一行**粗**\n接着 *斜* ~~删~~\nword\nnext\n\n\
            1. 甲\n2. 乙\n   - 丙\n\n- [x] 完成\n- [ ] 未完成\n\n> 引用\n\n```Rust\nfn a() {}\n```\n\n\
            ---\n\n| a | b |\n|---|---|\n| 1 | [链](https://example.com) |\n\n\
            [本地](file.md) ![图片](a.png) <https://example.com>\n";
        assert_eq!(
            blocks(text),
            "# 标题 `代码`\n一行**粗**接着 _斜_ ~删~ word next\n1. 甲\n2. 乙\n  - 丙\n[x] 完成\n\
            [ ] 未完成\n> 引用\n```rust \"fn a() {}\"\n---\n\
            table! a | b / 1 | [链](https://example.com)\n\
            本地 图片 [https://example.com](https://example.com)\n"
        );
    }

    #[test]
    fn html_is_never_interpreted() {
        let text = "<script>alert(1)</script>\n\n<p align=\"center\"><b>文字</b> &amp; <img src=x></p>\n\n\
            a <a href=\"javascript:x\">b</a><br>c [d](javascript:alert(1))\n";
        assert_eq!(blocks(text), "文字 &\na b⏎c d\n");
    }

    #[test]
    fn deep_nesting_ends_in_an_answer() {
        for text in [
            ">".repeat(20_000),
            "- ".repeat(20_000),
            "[".repeat(50_000),
            "*a".repeat(50_000),
        ] {
            let mut writer = Writer::new(&|| {});
            let result = read(&text, &mut writer);
            assert!(matches!(result, Ok(()) | Err(Stop::Full)));
        }
    }
}
