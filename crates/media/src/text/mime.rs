//! Mail messages, and web pages in one file (MHT), which Word and Excel write as well. Both
//! are MIME: parts with headers, divided by boundaries.

use super::{Stop, Text, html, plain};
use encoding_rs::Encoding;
use std::io::Read;

/// Of messages within messages.
const DEEPEST: usize = 8;

fn is_header(line: &str) -> bool {
    let name = line.split(':').next().unwrap_or("");
    name.len() < line.len()
        && !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Whether nothing but header lines has been read until now, so that what says that it is a
/// message may still follow. Every server on the way adds some lines at the beginning.
pub fn may_be_message(head: &[u8]) -> bool {
    let head = String::from_utf8_lossy(head);
    let mut lines = head.lines();
    // The last line may be cut off.
    lines.next_back();
    let goes_on = |line: &str| line.starts_with([' ', '\t']);
    lines.clone().next().is_some_and(is_header)
        && lines.all(|line| is_header(line) || goes_on(line))
}

/// Whether the beginning of a text is that of a message: header lines, one of which says so.
pub fn is_message(head: &str) -> bool {
    let mut lines = head.lines().take_while(|line| !line.is_empty());
    lines.clone().next().is_some_and(is_header)
        && lines.any(|line| starts_with(line, "mime-version:"))
}

/// Whether the beginning of a file that is named like a message is one. Old programs and some
/// servers do not write the line that says so.
pub fn is_old_message(head: &str) -> bool {
    const USUAL: [&str; 6] = [
        "from:",
        "to:",
        "subject:",
        "date:",
        "received:",
        "message-id:",
    ];
    let mut lines = head.lines().take_while(|line| !line.is_empty());
    let found = |name: &&&str| lines.clone().any(|line| starts_with(line, name));
    let count = USUAL.iter().filter(found).count();
    lines.next().is_some_and(is_header) && count >= 2
}

fn starts_with(line: &str, name: &str) -> bool {
    let start = line.as_bytes().get(..name.len());
    start.is_some_and(|start| start.eq_ignore_ascii_case(name.as_bytes()))
}

pub fn read(file: impl Read, text: &mut Text) -> Result<(), Stop> {
    let (bytes, truncated) = plain::bytes(file)?;
    text.truncated |= truncated;
    message(&bytes, 0, text)
}

fn message(bytes: &[u8], depth: usize, text: &mut Text) -> Result<(), Stop> {
    let part = Part::of(bytes, text)?;
    for name in ["subject", "from", "to", "cc"] {
        let value = part.header(name);
        // What browsers write into a saved page.
        if !value.starts_with("<Saved by") {
            text.add(&value)?;
        }
    }
    part.read(depth, text)
}

struct Part<'a> {
    /// Names in lower case, and values on one line.
    headers: Vec<(String, String)>,
    body: &'a [u8],
}

impl<'a> Part<'a> {
    fn of(bytes: &'a [u8], text: &mut Text) -> Result<Self, Stop> {
        let mut headers: Vec<(String, String)> = Vec::new();
        let mut rest = bytes;
        for count in 0.. {
            if rest.is_empty() {
                break;
            }
            text.after(count)?;
            let end = rest.iter().position(|byte| *byte == b'\n');
            let (line, after) = rest.split_at(end.map_or(rest.len(), |end| end + 1));
            rest = after;
            let line = plain::decode(line, None);
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if line.starts_with([' ', '\t'])
                && let Some((_, value)) = headers.last_mut()
            {
                value.push(' ');
                value.push_str(line.trim_start());
            } else if let Some((name, value)) = line.split_once(':') {
                headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
            }
        }
        Ok(Self {
            headers,
            body: rest,
        })
    }

    fn header(&self, name: &str) -> String {
        let found = self.headers.iter().find(|(found, _)| found == name);
        found.map_or_else(String::new, |(_, value)| encoded_words(value))
    }

    /// The kind of the contents in lower case, and one of its details.
    fn kind(&self, detail: &str) -> (String, Option<String>) {
        let value = self.header("content-type");
        let mut parts = value.split(';');
        let kind = parts.next().unwrap_or("").trim().to_ascii_lowercase();
        let detail = parts.find_map(|part| {
            let (name, value) = part.split_once('=')?;
            let wanted = name.trim().eq_ignore_ascii_case(detail);
            wanted.then(|| value.trim().trim_matches('"').to_owned())
        });
        (kind, detail)
    }

    fn read(&self, depth: usize, text: &mut Text) -> Result<(), Stop> {
        let attached = self.header("content-disposition");
        if depth > DEEPEST || starts_with(&attached, "attachment") {
            return Ok(());
        }
        let (kind, boundary) = self.kind("boundary");
        if kind.starts_with("multipart/")
            && let Some(boundary) = boundary
        {
            let parts = parts(self.body, &boundary, text)?;
            // The same contents in several formats.
            if kind == "multipart/alternative"
                && let Some(plain) = parts.iter().find(|p| p.kind("").0 == "text/plain")
            {
                return plain.read(depth + 1, text);
            }
            return parts.iter().try_for_each(|part| part.read(depth + 1, text));
        }
        let encoding = self.kind("charset").1;
        let encoding = encoding.and_then(|name| Encoding::for_label(name.as_bytes()));
        match kind.as_str() {
            "text/html" => html::add_page(&self.contents(), encoding, false, text),
            "text/plain" | "" => plain::add(&plain::decode(&self.contents(), encoding), text),
            "message/rfc822" => message(&self.contents(), depth + 1, text),
            _ => Ok(()),
        }
    }

    fn contents(&self) -> Vec<u8> {
        match &*self
            .header("content-transfer-encoding")
            .to_ascii_lowercase()
        {
            "base64" => base64(self.body),
            "quoted-printable" => quoted(self.body, false),
            _ => self.body.to_vec(),
        }
    }
}

fn parts<'a>(body: &'a [u8], boundary: &str, text: &mut Text) -> Result<Vec<Part<'a>>, Stop> {
    let mark = format!("--{boundary}");
    let mut parts = Vec::new();
    // What stands before the first boundary is for old programs.
    let mut start = None;
    let mut at = 0;
    let lines = body.split_inclusive(|byte| *byte == b'\n');
    for (count, line) in lines.enumerate() {
        text.after(count)?;
        if line.starts_with(mark.as_bytes()) {
            if let Some(start) = start.replace(at + line.len()) {
                parts.push(Part::of(&body[start..at], text)?);
            }
            if line[mark.len()..].starts_with(b"--") {
                return Ok(parts);
            }
        }
        at += line.len();
    }
    // Cut off.
    if let Some(start) = start {
        parts.push(Part::of(&body[start..], text)?);
    }
    Ok(parts)
}

/// Resolves `=?utf-8?B?…?=` in a header.
fn encoded_words(value: &str) -> String {
    let mut decoded = String::new();
    let mut rest = value;
    let mut after_word = false;
    while let Some((before, word)) = rest.split_once("=?") {
        let mut fields = word.splitn(4, '?');
        let found = (|| {
            let encoding = Encoding::for_label(fields.next()?.as_bytes())?;
            let bytes = match (fields.next()?, fields.next()?) {
                ("B" | "b", contents) => base64(contents.as_bytes()),
                (_, contents) => quoted(contents.as_bytes(), true),
            };
            let after = fields.next()?.strip_prefix('=')?;
            Some((encoding.decode(&bytes).0.into_owned(), after))
        })();
        // White space between two such words does not count.
        if found.is_none() || !after_word || !before.trim().is_empty() {
            decoded.push_str(before);
        }
        after_word = found.is_some();
        match found {
            Some((word, after)) => {
                decoded.push_str(&word);
                rest = after;
            }
            None => {
                decoded.push_str("=?");
                rest = word;
            }
        }
    }
    decoded.push_str(rest);
    decoded
}

fn base64(contents: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(contents.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0);
    for byte in contents {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    bytes
}

/// "Quoted printable". In a header, `_` stands for a space.
fn quoted(contents: &[u8], header: bool) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(contents.len());
    let mut rest = contents;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        match (byte, after) {
            (b'=', [b'\r', b'\n', after @ ..] | [b'\n', after @ ..]) => rest = after,
            (b'=', [high, low, after @ ..]) => {
                let digit = |byte: u8| char::from(byte).to_digit(16);
                match (digit(*high), digit(*low)) {
                    (Some(high), Some(low)) => {
                        bytes.push((high << 4 | low) as u8);
                        rest = after;
                    }
                    _ => bytes.push(byte),
                }
            }
            (b'_', _) if header => bytes.push(b' '),
            _ => bytes.push(byte),
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::super::testing::collect;
    use super::*;

    fn lines(message: &str) -> Vec<String> {
        let found = collect(|text| read(message.as_bytes(), text)).unwrap();
        found.into_iter().map(|(text, _)| text).collect()
    }

    #[test]
    fn a_message_gives_its_subject_and_its_text_once() {
        let message = "From: GoodFiles <a@example.com>\r\n\
            Subject: =?utf-8?B?5a2j5bqm?=\r\n =?gbk?Q?=B1=A8=B8=E6_1?=\r\nMIME-Version: 1.0\r\n\
            Content-Type: multipart/mixed;\r\n boundary=\"outer\"\r\n\r\nfor old programs\r\n\
            --outer\r\nContent-Type: multipart/alternative; boundary=inner\r\n\r\n\
            --inner\r\nContent-Type: text/plain; charset=utf-8\r\n\
            Content-Transfer-Encoding: quoted-printable\r\n\r\n=E4=BD=A0=\r\n=E5=A5=BD 1=3D1\r\n\
            --inner\r\nContent-Type: text/html\r\n\r\n<p>again</p>\r\n--inner--\r\n\
            --outer\r\nContent-Type: text/plain\r\nContent-Disposition: attachment\r\n\r\n\
            attached\r\n--outer--\r\n";
        assert!(is_message(message));
        assert_eq!(
            lines(message),
            ["季度报告 1", "GoodFiles <a@example.com>", "你好 1=1"]
        );
    }

    #[test]
    fn a_saved_page_gives_its_text() {
        let page = "MIME-Version: 1.0\nContent-Type: multipart/related; boundary=\"b\"\n\n--b\n\
            Content-Type: text/html; charset=\"gb2312\"\nContent-Transfer-Encoding: base64\n\n\
            PHA+1tDOxDwvcD4=\n--b\nContent-Type: image/png\n\nabc\n--b--\n";
        assert_eq!(lines(page), ["中文"]);
        // Cut off, or no message at all.
        for end in 0..page.len() {
            lines(&page[..end]);
        }
        assert!(!is_message("a text: with a colon\n\nMIME-Version: 1.0"));
    }
}
