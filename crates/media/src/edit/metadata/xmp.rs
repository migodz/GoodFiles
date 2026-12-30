//! XMP, a text in which programs describe a picture.
//!
//! Only what editing makes wrong is changed, by looking for the usual names of the values. An
//! XML library would write everything anew, and other programs are particular about the form.

use std::ops::Range;

/// `None` for a text that is not UTF-8, which no usual program writes into a picture.
pub fn corrected(xmp: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut text = std::str::from_utf8(xmp).ok()?.to_owned();
    let (width, height) = (width.to_string(), height.to_string());
    for (name, value) in [
        ("tiff:Orientation", "1"),
        ("tiff:ImageWidth", &width),
        ("tiff:ImageLength", &height),
        ("exif:PixelXDimension", &width),
        ("exif:PixelYDimension", &height),
    ] {
        text = replace(&text, name, value);
    }
    // Small copies of the picture, the reference to a second part that is not kept, and the
    // claim that a picture for bright screens follows.
    text = without_element(&text, "xmp:Thumbnails");
    for name in ["xmpNote:HasExtendedXMP", "hdrgm:Version"] {
        text = without_attribute(&text, name);
        text = without_element(&text, name);
    }
    Some(text.into_bytes())
}

/// Sets every value with this name, written as `name="value"` or `<name>value</name>`.
fn replace(text: &str, name: &str, value: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(name) {
        let tag = rest[..at].ends_with('<');
        let (before, after) = rest.split_at(at + name.len());
        result.push_str(before);
        rest = after;
        let old = match tag {
            true => after.starts_with('>').then(|| after.find('<')).flatten(),
            false => quoted(after).map(|old| old.end),
        };
        let start = if tag {
            Some(1)
        } else {
            quoted(after).map(|old| old.start)
        };
        if let (Some(start), Some(end)) = (start, old) {
            result.push_str(&after[..start]);
            result.push_str(value);
            rest = &after[end..];
        }
    }
    result + rest
}

/// Where the value of an attribute lies in what follows its name.
fn quoted(after: &str) -> Option<Range<usize>> {
    let value = after.trim_start().strip_prefix('=')?.trim_start();
    let mark = value.chars().next().filter(|mark| "\"'".contains(*mark))?;
    let start = after.len() - value.len() + 1;
    let length = value[1..].find(mark)?;
    Some(start..start + length)
}

fn without_attribute(text: &str, name: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(name) {
        let (before, after) = rest.split_at(at);
        let end = match quoted(&after[name.len()..]) {
            Some(value) => name.len() + value.end + 1,
            None => 0,
        };
        result.push_str(before);
        if end == 0 {
            result.push_str(name);
        }
        rest = &after[end.max(name.len())..];
    }
    result + rest
}

fn without_element(text: &str, name: &str) -> String {
    let (open, close) = (format!("<{name}"), format!("</{name}>"));
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(&open) {
        let (before, after) = rest.split_at(at);
        let Some(end) = after.find(&close) else { break };
        result.push_str(before);
        rest = &after[end + close.len()..];
    }
    result + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(text: &str) -> String {
        String::from_utf8(corrected(text.as_bytes(), 640, 480).unwrap()).unwrap()
    }

    #[test]
    fn values_are_corrected_in_both_forms() {
        for (before, expected) in [
            ("<a tiff:Orientation=\"6\"/>", "<a tiff:Orientation=\"1\"/>"),
            (
                "<a tiff:Orientation = '6' exif:PixelXDimension='9'/>",
                "<a tiff:Orientation = '1' exif:PixelXDimension='640'/>",
            ),
            (
                "<tiff:Orientation>8</tiff:Orientation><exif:PixelYDimension>9</exif:PixelYDimension>",
                "<tiff:Orientation>1</tiff:Orientation><exif:PixelYDimension>480</exif:PixelYDimension>",
            ),
            (
                "<dc:title>tiff:Orientation 6</dc:title>",
                "<dc:title>tiff:Orientation 6</dc:title>",
            ),
            ("<tiff:Orientation/>", "<tiff:Orientation/>"),
            ("tiff:Orientation=\"6", "tiff:Orientation=\"6"),
            ("tiff:Orientation", "tiff:Orientation"),
        ] {
            assert_eq!(after(before), expected);
        }
        assert_eq!(corrected(b"\xFF\xFE<\0", 1, 1), None);
    }

    #[test]
    fn small_copies_and_references_are_removed() {
        for (before, expected) in [
            (
                "<a><xmp:Thumbnails><rdf:Alt>…</rdf:Alt></xmp:Thumbnails><b/></a>",
                "<a><b/></a>",
            ),
            ("<a><xmp:Thumbnails>", "<a><xmp:Thumbnails>"),
            (
                "<a xmpNote:HasExtendedXMP=\"0F\" b=\"1\" hdrgm:Version='1.0'/>",
                "<a  b=\"1\" />",
            ),
            ("<hdrgm:Version>1.0</hdrgm:Version>x", "x"),
        ] {
            assert_eq!(after(before), expected);
        }
    }
}
