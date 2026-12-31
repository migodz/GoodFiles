//! Electronic books, and the web pages that are their chapters.

use super::word::length;
use super::{Spans, Tables, Writer, picture, web_link};
use crate::preview::parts;
use crate::text::Stop;
use crate::text::html::{Token, attribute, tokens, unescape};
use crate::text::zipped::{Archive, Book, folder_of, part, resolve, unquote};
use gf_contracts::media::{Block, Span};

/// Finding out the size of a picture means unpacking its beginning.
const MOST_MEASURED: usize = 200;
const DEEPEST: usize = 100;

pub fn read(archive: &mut Archive, book: &Book, writer: &mut Writer) -> Result<(), Stop> {
    let mut measured = 0;
    for chapter in &book.chapters {
        (writer.alive)();
        let Some(contents) = part(archive, chapter)? else {
            continue;
        };
        let folder = folder_of(chapter);
        page(&contents, writer, &mut |address, size, description| {
            let part = resolve(folder, &unquote(address));
            let mut size = size;
            if size.0 <= 0.0 || size.1 <= 0.0 {
                measured += 1;
                let known = (measured <= MOST_MEASURED).then(|| parts::size_of(archive, &part));
                let (width, height) = known.flatten().unwrap_or((0, 0));
                size = (width.into(), height.into());
            }
            picture(Some(part), size.0, size.1, description)
        })?;
    }
    Ok(())
}

/// Makes a block of a picture from its address, its size if the page says it, and its
/// description.
type Draw<'a> = dyn FnMut(&str, (f64, f64), &str) -> Block + 'a;

/// What the text that comes next belongs to.
#[derive(Default)]
struct Page {
    spans: Spans,
    /// Elements that change the look of text, with the look before each.
    looks: Vec<(String, Span)>,
    look: Span,
    heading: Option<u8>,
    /// Open lists; the next number of an ordered one.
    lists: Vec<Option<u32>>,
    /// Number of the item whose first paragraph has not come yet.
    item: Option<Option<String>>,
    quotes: usize,
    preformatted: usize,
    /// Open elements whose text is not part of the page.
    head: usize,
    tables: Tables,
}

fn page(contents: &str, writer: &mut Writer, draw: &mut Draw) -> Result<(), Stop> {
    let mut page = Page::default();
    for token in tokens(contents) {
        match token {
            Token::Text(raw) if page.head == 0 => {
                let mut text = String::new();
                unescape(raw, &mut text);
                match page.preformatted {
                    0 => page.spans.push_flowing(&text, &page.look),
                    _ => page.spans.push(&text, &page.look),
                }
            }
            Token::Text(_) => {}
            Token::Open { name, tag } => page.open(name, tag, writer, draw)?,
            Token::Close { name } => page.close(&name, writer)?,
        }
    }
    page.end_paragraph(writer)
}

impl Page {
    fn open(
        &mut self,
        name: String,
        tag: &str,
        writer: &mut Writer,
        draw: &mut Draw,
    ) -> Result<(), Stop> {
        let mut look = self.look.clone();
        match name.as_str() {
            "b" | "strong" => look.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" => look.italic = true,
            "u" | "ins" => look.underline = true,
            "s" | "del" | "strike" => look.strike = true,
            "code" | "kbd" | "samp" | "tt" if self.preformatted == 0 => look.code = true,
            "a" => {
                let link = attribute(tag, "href").and_then(|address| web_link(&address));
                look.link = link.or(look.link);
            }
            "span" | "font" | "small" | "sub" | "sup" | "mark" | "q" | "abbr" | "time" | "ruby"
            | "bdi" | "bdo" | "wbr" | "rb" => return Ok(()),
            // Reading aids above Chinese and Japanese characters.
            "rt" | "rp" => {
                self.head += 1;
                return Ok(());
            }
            "br" => {
                self.spans.push("\n", &self.look);
                return Ok(());
            }
            "img" | "image" => return self.picture(tag, writer, draw),
            _ => return self.block(&name, tag, writer),
        }
        if self.looks.len() < DEEPEST {
            self.looks
                .push((name, std::mem::replace(&mut self.look, look)));
        }
        Ok(())
    }

    /// An element that begins a new line.
    fn block(&mut self, name: &str, tag: &str, writer: &mut Writer) -> Result<(), Stop> {
        self.end_paragraph(writer)?;
        match name {
            "head" | "title" => self.head += 1,
            // Ends the head, also when the tag for that is missing.
            "body" => self.head = 0,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.heading = name[1..].parse().ok();
            }
            "ul" => self.lists.push(None),
            "ol" => {
                let start = attribute(tag, "start").and_then(|start| start.parse().ok());
                self.lists.push(Some(start.unwrap_or(1)));
            }
            "li" => {
                let number = self.lists.last_mut().and_then(|next| {
                    let next = next.as_mut()?;
                    let number = format!("{next}.");
                    *next = next.saturating_add(1);
                    Some(number)
                });
                self.item = Some(number);
            }
            "blockquote" => self.quotes += 1,
            "pre" => self.preformatted += 1,
            "hr" => writer.add(Block::Rule)?,
            "table" => self.tables.begin(false),
            "tr" => {
                if let Some(table) = self.tables.current() {
                    table.row();
                }
            }
            "thead" => {
                if let Some(table) = self.tables.current() {
                    table.header = true;
                }
            }
            "td" | "th" => {
                if let Some(table) = self.tables.current() {
                    let width = attribute(tag, "colspan").and_then(|width| width.parse().ok());
                    table.wider = width.unwrap_or(1_usize).saturating_sub(1);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn close(&mut self, name: &str, writer: &mut Writer) -> Result<(), Stop> {
        if let Some(at) = self.looks.iter().rposition(|(open, _)| open == name) {
            if let Some((_, look)) = self.looks.drain(at..).next() {
                self.look = look;
            }
            return Ok(());
        }
        let count = match name {
            "rt" | "rp" => {
                self.head = self.head.saturating_sub(1);
                return Ok(());
            }
            "b" | "strong" | "i" | "em" | "cite" | "dfn" | "var" | "u" | "ins" | "s" | "del"
            | "strike" | "code" | "kbd" | "samp" | "tt" | "a" | "span" | "font" | "small"
            | "sub" | "sup" | "mark" | "q" | "abbr" | "time" | "ruby" | "bdi" | "bdo" | "wbr"
            | "rb" | "br" | "img" | "image" => return Ok(()),
            "head" | "title" => &mut self.head,
            "blockquote" => &mut self.quotes,
            "pre" => &mut self.preformatted,
            _ => &mut 0,
        };
        let less = count.saturating_sub(1);
        // The text before the tag still belongs to the element.
        self.end_paragraph(writer)?;
        match name {
            "head" | "title" => self.head = less,
            "blockquote" => self.quotes = less,
            "pre" => self.preformatted = less,
            "ul" | "ol" => {
                self.lists.pop();
                self.item = None;
            }
            "li" => self.item = None,
            "td" | "th" => {
                if let Some(table) = self.tables.current() {
                    table.end_cell();
                }
            }
            "table" => self.tables.end(writer)?,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.heading = None,
            _ => {}
        }
        Ok(())
    }

    fn picture(&mut self, tag: &str, writer: &mut Writer, draw: &mut Draw) -> Result<(), Stop> {
        let address = attribute(tag, "src").or_else(|| attribute(tag, "xlink:href"));
        let Some(address) = address.filter(|address| !address.contains(':')) else {
            return Ok(());
        };
        if self.head > 0 || self.tables.current().is_some() {
            return Ok(());
        }
        let size = |name| attribute(tag, name).map_or(0.0, |text| length(&text));
        let description = attribute(tag, "alt").unwrap_or_default();
        let block = draw(&address, (size("width"), size("height")), &description);
        self.end_paragraph(writer)?;
        Ok(writer.add(block)?)
    }

    fn end_paragraph(&mut self, writer: &mut Writer) -> Result<(), Stop> {
        let text = self.spans.take().finish();
        if text.is_empty() {
            return Ok(());
        }
        if let Some(table) = self.tables.current() {
            table.write(text);
            return Ok(());
        }
        let block = if let Some(level) = self.heading {
            Block::Heading { level, text }
        } else if self.preformatted > 0 {
            Block::Code {
                text: text.into_iter().map(|span| span.text).collect(),
                language: None,
            }
        } else if let Some(number) = self.item.take() {
            Block::ListItem {
                level: self.lists.len().clamp(1, 9) as u8 - 1,
                number,
                done: None,
                text,
            }
        } else if self.quotes > 0 {
            Block::Quote { text }
        } else {
            Block::Paragraph { text }
        };
        Ok(writer.add(block)?)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::outline;
    use super::*;

    fn blocks(contents: &str) -> String {
        let mut writer = Writer::new(&|| {});
        page(contents, &mut writer, &mut |address, size, description| {
            picture(Some(address.to_owned()), size.0, size.1, description)
        })
        .unwrap();
        outline(&writer.finish(None).part(0))
    }

    #[test]
    fn a_chapter_keeps_its_structure() {
        let found = blocks(
            r#"<html><head><title>书名</title></head><body>
            <h2>第一<i>章</i></h2><p>普通 <b>粗体 <em>都有</em></b>,
              <a href="https://example.com">链接</a><a href="other.xhtml">章节</a></p>
            <ol start="3"><li><p>三</p><p>续</p></li><li>四<ul><li>内</li></ul></li></ol>
            <blockquote><p>引用</p></blockquote><pre>a
  b</pre><hr/>
            <img src="a.png" width="40" height="30" alt="图"/><img src="https://example.com/x.png"/>
            <table><thead><tr><th>甲</th><th>乙</th></tr></thead><tr><td colspan="2">一</td></tr></table>
            <ruby>漢<rt>かん</rt></ruby>字</body></html>"#,
        );
        let expected = "## 第一_章_\n普通 **粗体 **_**都有**_, [链接](https://example.com)章节\n\
            3. 三\n续\n4. 四\n  - 内\n> 引用\n``` \"a\\n  b\"\n---\npicture a.png 40x30 图\n\
            table! 甲 | 乙 / 一 |\n漢字\n";
        assert_eq!(found.replace("**_都有_**", "_**都有**_"), expected);
    }

    #[test]
    fn unfinished_pages_do_not_hang_or_fail() {
        for contents in [
            "<b",
            "</b></p></table></li>",
            "<td>a</td>",
            "<li>a",
            "<head>a",
            "<pre>",
        ] {
            blocks(contents);
        }
        blocks(&"<b><ul><table><tr><td>".repeat(20_000));
    }
}
