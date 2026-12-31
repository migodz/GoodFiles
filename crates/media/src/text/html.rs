//! Text of web pages and of the chapters of electronic books. Not a browser: it skips tags,
//! scripts and styles, and ends a paragraph at every element that begins a new line.

use super::{Stop, Text, plain};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};
use std::collections::HashMap;
use std::io::Read;
use std::sync::OnceLock;

pub fn read(file: impl Read, text: &mut Text) -> Result<(), Stop> {
    let (bytes, truncated) = plain::bytes(file)?;
    text.truncated |= truncated;
    add_page(&bytes, None, false, text)
}

/// Adds a page as it is stored. `known` is the encoding if something outside the page tells it.
/// With `rows`, every row of a table is one paragraph, as in a sheet.
pub fn add_page(
    page: &[u8],
    known: Option<&'static Encoding>,
    rows: bool,
    text: &mut Text,
) -> Result<(), Stop> {
    let known = known.or_else(|| declared(&page[..page.len().min(2048)]));
    add_elements(&plain::decode(page, known), rows, text)
}

/// The encoding named in the page, as in `<meta charset="gbk">` or `<?xml encoding="…"?>`. One
/// that says UTF-16 in single bytes is not UTF-16 but, for every browser, UTF-8.
fn declared(head: &[u8]) -> Option<&'static Encoding> {
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    ["charset=", "encoding="].into_iter().find_map(|mark| {
        let (_, rest) = head.split_once(mark)?;
        let rest = rest.trim_start_matches(['"', '\'', ' ']);
        let end = rest.find(['"', '\'', ' ', '>', ';', '?', '/'])?;
        let encoding = Encoding::for_label(&rest.as_bytes()[..end])?;
        Some(match encoding == UTF_16LE || encoding == UTF_16BE {
            true => UTF_8,
            false => encoding,
        })
    })
}

pub fn add(contents: &str, text: &mut Text) -> Result<(), Stop> {
    add_elements(contents, false, text)
}

fn add_elements(contents: &str, rows: bool, text: &mut Text) -> Result<(), Stop> {
    let mut paragraph = String::new();
    // Within the small signs that tell how a Chinese or Japanese character is read. They would
    // stand in the middle of words.
    let mut reading = false;
    let mut in_row = false;
    for (count, token) in tokens(contents).enumerate() {
        text.after(count)?;
        let (name, begins) = match token {
            Token::Text(_) if reading => continue,
            Token::Text(raw) => {
                unescape(raw, &mut paragraph);
                continue;
            }
            Token::Open { name, .. } => (name, true),
            Token::Close { name } => (name, false),
        };
        match name.as_str() {
            "rt" | "rp" | "rtc" => reading = begins,
            "rb" | "ruby" => reading = false,
            name if is_inline(name) => {}
            name => {
                reading = false;
                in_row = match name {
                    "tr" => begins && rows,
                    "table" => false,
                    _ => in_row,
                };
                if in_row && name != "tr" {
                    paragraph.push(' ');
                } else {
                    text.add(&paragraph)?;
                    paragraph.clear();
                }
            }
        }
    }
    Ok(text.add(&paragraph)?)
}

pub enum Token<'a> {
    /// As it stands in the page; see [`unescape`].
    Text(&'a str),
    Open {
        /// In lower case.
        name: String,
        /// Everything after `<`; see [`attribute`].
        #[expect(dead_code, reason = "the previews need it")]
        tag: &'a str,
    },
    Close {
        name: String,
    },
}

/// Tags and the text between them, without comments, scripts and styles. Like a browser, takes
/// `<` for a tag only when a letter or `/`, `!` or `?` follows.
pub fn tokens(contents: &str) -> impl Iterator<Item = Token<'_>> {
    let is_xml = contents.trim_start().starts_with("<?xml");
    let mut rest = contents;
    std::iter::from_fn(move || {
        loop {
            let tag = rest.strip_prefix('<').unwrap_or(rest);
            let first = tag.bytes().next()?;
            if tag.len() == rest.len()
                || !matches!(first, b'/' | b'!' | b'?' | b'a'..=b'z' | b'A'..=b'Z')
            {
                let end = tag
                    .find('<')
                    .map_or(rest.len(), |at| rest.len() - tag.len() + at);
                let (text, after) = rest.split_at(end);
                rest = after;
                return Some(Token::Text(text));
            }
            if let Some(comment) = tag.strip_prefix("!--") {
                let short = comment.strip_prefix('>').or(comment.strip_prefix("->"));
                let end = || comment.split_once("-->").map_or("", |(_, rest)| rest);
                rest = short.unwrap_or_else(end);
                continue;
            }
            let closing = first == b'/';
            let name = if closing { &tag[1..] } else { tag };
            if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
                // `<!DOCTYPE`, `<?xml` and what is broken.
                rest = tag.split_once('>').map_or("", |(_, rest)| rest);
                continue;
            }
            let name = name_of(name);
            rest = after_tag(tag);
            if closing {
                return Some(Token::Close { name });
            }
            let empty = is_xml && tag[..tag.len() - rest.len()].ends_with("/>");
            if !empty && matches!(name.as_str(), "script" | "style" | "template") {
                rest = skip(rest, &name);
            }
            return Some(Token::Open { name, tag });
        }
    })
}

/// In lower case, with the prefix of a vocabulary such as in `o:p`.
fn name_of(tag: &str) -> String {
    let length = tag.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | ':' | '_')));
    tag[..length.unwrap_or(tag.len())].to_ascii_lowercase()
}

/// Value of an attribute of a tag, given in lower case.
#[cfg_attr(not(test), expect(dead_code, reason = "the previews need it"))]
pub fn attribute(tag: &str, wanted: &str) -> Option<String> {
    let mut rest = &tag[..tag.len() - after_tag(tag).len()];
    rest = rest.trim_end_matches('>');
    rest = &rest[rest.find(char::is_whitespace)?..];
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        let end = rest.find(|c: char| c.is_whitespace() || c == '=')?;
        let (name, after) = rest.split_at(end);
        let Some(value) = after.trim_start().strip_prefix('=') else {
            rest = after;
            continue;
        };
        let value = value.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (value, after) = match quote {
            Some(quote) => value[1..].split_once(quote).unwrap_or((&value[1..], "")),
            None => value.split_at(value.find(char::is_whitespace).unwrap_or(value.len())),
        };
        if name.eq_ignore_ascii_case(wanted) {
            let mut found = String::new();
            unescape(value, &mut found);
            return Some(found);
        }
        rest = after;
    }
}

const INLINE: &[&str] = &[
    "a", "abbr", "acronym", "b", "bdi", "bdo", "big", "blink", "button", "cite", "code", "data",
    "del", "dfn", "em", "font", "i", "img", "input", "ins", "kbd", "label", "mark", "nobr",
    "output", "picture", "q", "rb", "rp", "rt", "rtc", "ruby", "s", "samp", "small", "source",
    "span", "strike", "strong", "sub", "sup", "time", "tt", "u", "var", "wbr",
];

/// Whether the element stands within a line. So do all that HTML does not know.
fn is_inline(name: &str) -> bool {
    INLINE.contains(&name) || name.contains(['-', ':'])
}

/// Quoted values may contain `>`. A quotation mark counts only where a value begins.
fn after_tag(tag: &str) -> &str {
    let mut rest = tag;
    while let Some(at) = rest.find(['>', '=']) {
        let (before, after) = (&rest[at..], &rest[at + 1..]);
        if before.starts_with('>') {
            return after;
        }
        let value = after.trim_start();
        let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            let end = value.find(|c: char| c.is_whitespace() || c == '>');
            rest = end.map_or("", |end| &value[end..]);
            continue;
        };
        rest = match value[1..].split_once(quote) {
            Some((_, rest)) => rest,
            // The mark at the end was forgotten.
            None => value,
        };
        if rest.len() == value.len() {
            return value.split_once('>').map_or("", |(_, rest)| rest);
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

/// Adds text with its entities, such as `&amp;`, resolved. Old pages leave out the semicolon.
pub fn unescape(raw: &str, to: &mut String) {
    let mut rest = raw;
    while let Some((before, entity)) = rest.split_once('&') {
        to.push_str(before);
        let digits = entity.starts_with('#');
        let end = entity[usize::from(digits)..].find(|c: char| !c.is_ascii_alphanumeric());
        let end = end.map_or(entity.len(), |end| end + usize::from(digits));
        let (name, after) = entity.split_at(end);
        let after_mark = after.strip_prefix(';');
        match character(name).filter(|c| after_mark.is_some() || digits || *c <= '\u{FF}') {
            Some(c) => {
                to.push(c);
                rest = after_mark.unwrap_or(after);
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
        return match code.ok()? {
            // Meant as numbers of the old encoding of Windows.
            code @ 0x80..=0x9F => {
                let byte = [code as u8];
                encoding_rs::WINDOWS_1252
                    .decode_without_bom_handling(&byte)
                    .0
                    .chars()
                    .next()
            }
            0 => None,
            code => char::from_u32(code),
        };
    }
    static NAMES: OnceLock<HashMap<&str, char>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let mut others = OTHERS.split(' ');
        let others =
            std::iter::from_fn(move || Some((others.next()?, others.next()?.chars().next()?)));
        let spaces = [
            ("nbsp", ' '),
            ("ensp", ' '),
            ("emsp", ' '),
            ("thinsp", ' '),
            ("apos", '\''),
        ];
        LATIN
            .split(' ')
            .zip('\u{A0}'..)
            .chain(others)
            .chain(spaces)
            .collect()
    });
    names.get(name).copied()
}

/// Names of the characters from U+00A0 to U+00FF.
const LATIN: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg \
    plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 \
    iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml \
    Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash \
    Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring \
    aelig ccedil egrave eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve \
    oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml";

/// All others that HTML 4 names, each followed by its character.
const OTHERS: &str = "quot \" amp & lt < gt > OElig Œ oelig œ Scaron Š scaron š Yuml Ÿ fnof ƒ circ ˆ tilde ˜ \
    Alpha Α Beta Β Gamma Γ Delta Δ Epsilon Ε Zeta Ζ Eta Η Theta Θ Iota Ι Kappa Κ Lambda Λ \
    Mu Μ Nu Ν Xi Ξ Omicron Ο Pi Π Rho Ρ Sigma Σ Tau Τ Upsilon Υ Phi Φ Chi Χ Psi Ψ Omega Ω \
    alpha α beta β gamma γ delta δ epsilon ε zeta ζ eta η theta θ iota ι kappa κ lambda λ \
    mu μ nu ν xi ξ omicron ο pi π rho ρ sigmaf ς sigma σ tau τ upsilon υ phi φ chi χ psi ψ \
    omega ω thetasym ϑ upsih ϒ piv ϖ zwnj \u{200C} zwj \u{200D} lrm \u{200E} rlm \u{200F} \
    ndash – mdash — lsquo ‘ rsquo ’ sbquo ‚ ldquo “ rdquo ” bdquo „ dagger † Dagger ‡ bull \
    • hellip … permil ‰ prime ′ Prime ″ lsaquo ‹ rsaquo › oline ‾ frasl ⁄ euro € image ℑ \
    weierp ℘ real ℜ trade ™ alefsym ℵ larr ← uarr ↑ rarr → darr ↓ harr ↔ crarr ↵ lArr ⇐ \
    uArr ⇑ rArr ⇒ dArr ⇓ hArr ⇔ forall ∀ part ∂ exist ∃ empty ∅ nabla ∇ isin ∈ notin ∉ ni \
    ∋ prod ∏ sum ∑ minus − lowast ∗ radic √ prop ∝ infin ∞ ang ∠ and ∧ or ∨ cap ∩ cup ∪ \
    int ∫ there4 ∴ sim ∼ cong ≅ asymp ≈ ne ≠ equiv ≡ le ≤ ge ≥ sub ⊂ sup ⊃ nsub ⊄ sube ⊆ \
    supe ⊇ oplus ⊕ otimes ⊗ perp ⊥ sdot ⋅ lceil ⌈ rceil ⌉ lfloor ⌊ rfloor ⌋ lang \u{2329} \
    rang \u{232A} loz ◊ spades ♠ clubs ♣ hearts ♥ diams ♦";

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

    fn texts(page: &str) -> Vec<String> {
        let found = collect(|text| read(page.as_bytes(), text)).unwrap();
        found.into_iter().map(|(text, _)| text).collect()
    }

    #[test]
    fn marks_that_begin_no_tag_or_value_are_text() {
        assert_eq!(
            texts("<p>x < 5 it's small</p><p>a<3 & b<-1</p><p>end"),
            ["x < 5 it's small", "a<3 & b<-1", "end"]
        );
        assert_eq!(texts("<p class=it's>one</p>'two'"), ["one", "'two'"]);
        assert_eq!(texts("<a title='5 > 4' \"x>one</a>two"), ["onetwo"]);
        assert_eq!(texts("<a href=\"x>one</a><p>two</p>"), ["one", "two"]);
        assert_eq!(texts("a<!-->b<!-- c -->d</>e<?php ?>f"), ["abdef"]);
    }

    #[test]
    fn entities_of_html_are_characters() {
        let page = "caf&eacute; &bull; 5&euro; 20&deg; soft&shy;ware &Omega;&zwnj; &#150; &#x20AC;";
        assert_eq!(texts(page), ["café • 5€ 20° software Ω\u{200C} – €"]);
        // Old pages end them with anything.
        assert_eq!(
            texts("&copy 2026 A&amp B R&D &unknown; &Omega x"),
            ["© 2026 A& B R&D &unknown; &Omega x"]
        );
        assert_eq!(LATIN.split(' ').count(), 96);
        assert_eq!(OTHERS.split(' ').count(), 2 * (252 - 96 - 3));
    }

    #[test]
    fn a_page_that_cannot_be_utf16_is_utf8() {
        assert_eq!(texts("<meta charset=\"utf-16\"><p>中文</p>"), ["中文"]);
        // Says UTF-8, but is not.
        let bytes = encoding_rs::GBK
            .encode("<meta charset=\"utf-8\"><p>中文的网页</p>")
            .0;
        let found = collect(|text| read(&*bytes, text)).unwrap();
        assert_eq!(found, [("中文的网页".to_owned(), 0)]);
    }

    #[test]
    fn elements_within_a_line_do_not_divide_words() {
        assert_eq!(
            texts("a<strike>b</strike><label>c</label><o:p>d</o:p><my-tag>e</my-tag>"),
            ["abcde"]
        );
        let ruby = "<ruby>漢<rp>(</rp><rt>かん</rt><rp>)</rp>字<rt>じ</ruby>の本";
        assert_eq!(texts(ruby), ["漢字の本"]);
    }

    #[test]
    fn an_empty_script_of_a_book_hides_nothing() {
        let page =
            "<?xml version=\"1.0\"?><html><script src=\"a.js\"/><p>one</p><style>x</style></html>";
        assert_eq!(texts(page), ["one"]);
    }

    #[test]
    fn attributes_are_read_in_every_notation() {
        let tag = "a class=x HREF='a?b=1&amp;c' data title=\"5 > 4\" id = y/> text";
        let found = |name| attribute(tag, name);
        assert_eq!(found("href").as_deref(), Some("a?b=1&c"));
        assert_eq!(found("title").as_deref(), Some("5 > 4"));
        assert_eq!(found("class").as_deref(), Some("x"));
        assert_eq!((found("data"), found("missing")), (None, None));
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
