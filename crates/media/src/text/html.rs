//! Text of web pages and of the chapters of electronic books. Not a browser: it skips tags,
//! scripts and styles, and ends a paragraph at every element that begins a new line.

use super::plain::decode_all;
use super::{Stop, Text};
use encoding_rs::Encoding;
use std::io::Read;

pub fn read(mut file: impl Read, text: &mut Text) -> Result<(), Stop> {
    let mut head = Vec::new();
    file.by_ref().take(2048).read_to_end(&mut head)?;
    let known = declared(&head);
    let (contents, truncated) = decode_all(head.as_slice().chain(file), known)?;
    text.truncated |= truncated;
    add(&contents, text)
}

/// The encoding named in the page, as in `<meta charset="gbk">` or `<?xml encoding="…"?>`.
fn declared(head: &[u8]) -> Option<&'static Encoding> {
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    ["charset=", "encoding="].into_iter().find_map(|mark| {
        let (_, rest) = head.split_once(mark)?;
        let rest = rest.trim_start_matches(['"', '\'', ' ']);
        let end = rest.find(['"', '\'', ' ', '>', ';', '?', '/'])?;
        Encoding::for_label(&rest.as_bytes()[..end])
    })
}

pub fn add(contents: &str, text: &mut Text) -> Result<(), Stop> {
    let mut paragraph = String::new();
    let mut rest = contents;
    while let Some((before, tag)) = rest.split_once('<') {
        unescape(before, &mut paragraph);
        if let Some(comment) = tag.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, rest)| rest);
            continue;
        }
        let closing = tag.starts_with('/');
        let name = tag.trim_start_matches('/');
        let length = name.find(|c: char| !c.is_ascii_alphanumeric());
        let name = name[..length.unwrap_or(name.len())].to_ascii_lowercase();
        rest = after_tag(tag);
        if !closing && matches!(name.as_str(), "script" | "style" | "template") {
            rest = skip(rest, &name);
        }
        if !INLINE.contains(&name.as_str()) {
            text.add(&paragraph)?;
            paragraph.clear();
        }
    }
    unescape(rest, &mut paragraph);
    Ok(text.add(&paragraph)?)
}

const INLINE: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "del", "dfn", "em", "font", "i", "img", "ins",
    "kbd", "mark", "q", "ruby", "rb", "s", "samp", "small", "span", "strong", "sub", "sup", "time",
    "tt", "u", "var", "wbr",
];

/// Quoted values may contain `>`.
fn after_tag(tag: &str) -> &str {
    let mut quote = None;
    for (at, c) in tag.char_indices() {
        match (quote, c) {
            (None, '>') => return &tag[at + 1..],
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if open == c => quote = None,
            _ => {}
        }
    }
    ""
}

/// What follows the end of an element whose contents are not text.
fn skip<'a>(contents: &'a str, name: &str) -> &'a str {
    let end = contents.match_indices("</").find(|(at, _)| {
        let found = contents.as_bytes()[at + 2..].get(..name.len());
        found.is_some_and(|found| found.eq_ignore_ascii_case(name.as_bytes()))
    });
    end.map_or("", |(at, _)| &contents[at..])
}

fn unescape(raw: &str, to: &mut String) {
    let mut rest = raw;
    while let Some((before, entity)) = rest.split_once('&') {
        to.push_str(before);
        let name = entity.split_once(';').filter(|(name, _)| name.len() < 12);
        let found = name.and_then(|(name, after)| Some((character(name)?, after)));
        match found {
            Some((c, after)) => {
                to.push(c);
                rest = after;
            }
            None => {
                to.push('&');
                rest = entity;
            }
        }
    }
    to.push_str(rest);
}

fn character(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let hexadecimal = number.strip_prefix(['x', 'X']);
        let code = match hexadecimal {
            Some(digits) => u32::from_str_radix(digits, 16),
            None => number.parse(),
        };
        return char::from_u32(code.ok()?);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" | "ensp" | "emsp" | "thinsp" => ' ',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "ldquo" => '“',
        "rdquo" => '”',
        "lsquo" => '‘',
        "rsquo" => '’',
        "middot" => '·',
        "copy" => '©',
        "reg" => '®',
        "times" => '×',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::collect;
    use super::*;

    #[test]
    fn a_page_gives_its_visible_text() {
        let page = r#"<!DOCTYPE html><html><head><title>标题</title>
            <style>p > a { color: red }</style><script>if (a < b) { "</p>" }</script></head>
            <body><!-- <p>不可见</p> --><h1 title="a > b">第一<b>章</b></h1>
            <p>5 &lt; 6 &amp; &#x4F60;&#22909;&nbsp;R&D</p>末尾</body></html>"#;
        let found = collect(|text| read(page.as_bytes(), text)).unwrap();
        let found: Vec<_> = found.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(found, ["标题", "第一章", "5 < 6 & 你好 R&D", "末尾"]);
    }

    #[test]
    fn the_declared_encoding_is_used() {
        let page = "<meta charset=\"gbk\"><p>中文</p>";
        let bytes = encoding_rs::GBK.encode(page).0;
        let found = collect(|text| read(&*bytes, text)).unwrap();
        assert_eq!(found, [("中文".to_owned(), 0)]);
    }

    #[test]
    fn unfinished_pages_do_not_hang_or_fail() {
        for page in [
            "<",
            "<p",
            "a &",
            "<!--",
            "<script>",
            "</",
            "<a title=\"",
            "&#xFFFFFFFF;",
        ] {
            collect(|text| read(page.as_bytes(), text)).unwrap();
        }
    }
}
