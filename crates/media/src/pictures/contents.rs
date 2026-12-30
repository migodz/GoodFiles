//! What a picture file really is. Names lie, so the first bytes decide.

/// How many bytes [`Format::of`] should see. A drawing (SVG) may begin with a long comment.
pub const HEAD: usize = 4 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    /// Also an animation (APNG).
    Png,
    Gif,
    WebP,
    Avif,
    Bmp,
    Icon,
    Svg,
    Heif,
    /// Also the RAW formats that are built on it.
    Tiff,
    /// RAW of Fujifilm.
    Raf,
    /// Photoshop, also the format for large documents (PSB).
    Photoshop,
}

impl Format {
    pub fn of(head: &[u8]) -> Option<Self> {
        Some(match head {
            [0xFF, 0xD8, 0xFF, ..] => Self::Jpeg,
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Self::Png,
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Self::Gif,
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Self::WebP,
            [_, _, _, _, b'f', b't', b'y', b'p', ..] => return of_brands(head),
            // The size of the first header, because two letters alone may be a text.
            [
                b'B',
                b'M',
                _,
                _,
                _,
                _,
                0,
                0,
                0,
                0,
                _,
                _,
                _,
                _,
                12..=124,
                0,
                0,
                0,
                ..,
            ] => Self::Bmp,
            [0, 0, 1, 0, count, 0, ..] if *count > 0 => Self::Icon,
            // The last two of the first line are Olympus, the third Panasonic.
            [b'I', b'I', 42, 0, ..]
            | [b'M', b'M', 0, 42, ..]
            | [b'I', b'I', b'U', 0, ..]
            | [b'I', b'I', b'R', b'O' | b'S', ..] => Self::Tiff,
            [b'8', b'B', b'P', b'S', 0, 1 | 2, ..] => Self::Photoshop,
            _ if head.starts_with(b"FUJIFILMCCD-RAW ") => Self::Raf,
            _ if is_drawing(head) => Self::Svg,
            _ => return None,
        })
    }

    /// `None` for a format that WebView2 does not show.
    pub fn media_type(self) -> Option<&'static str> {
        Some(match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Gif => "image/gif",
            Self::WebP => "image/webp",
            Self::Avif => "image/avif",
            Self::Bmp => "image/bmp",
            Self::Icon => "image/x-icon",
            Self::Svg => "image/svg+xml",
            Self::Heif | Self::Tiff | Self::Raf | Self::Photoshop => return None,
        })
    }
}

/// What the page loads as a font. `None` for anything else.
pub fn font_type(head: &[u8]) -> Option<&'static str> {
    Some(match head.first_chunk()? {
        [0, 1, 0, 0] | b"true" => "font/ttf",
        b"OTTO" => "font/otf",
        b"ttcf" => "font/collection",
        b"wOFF" => "font/woff",
        b"wOF2" => "font/woff2",
        _ => return None,
    })
}

/// AVIF and HEIF share their container. The brands say what is inside.
fn of_brands(head: &[u8]) -> Option<Format> {
    let length = u32::from_be_bytes(*head.first_chunk()?) as usize;
    let brands = head.get(8..length.min(head.len()))?;
    // Between the first brand and the others lies a version, which equals none of these.
    let any = |known: &[&[u8; 4]]| {
        let (brands, _) = brands.as_chunks::<4>();
        brands.iter().any(|brand| known.contains(&brand))
    };
    if any(&[b"avif", b"avis"]) {
        Some(Format::Avif)
    } else if any(&[
        b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"mif1",
    ]) {
        Some(Format::Heif)
    } else {
        None
    }
}

fn is_drawing(head: &[u8]) -> bool {
    let head = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    head.trim_ascii_start().starts_with(b"<") && head.windows(5).any(is_root)
}

fn is_root(tag: &[u8]) -> bool {
    tag.starts_with(b"<svg") && tag.last().is_some_and(|b| b" \t\r\n>".contains(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_bytes_tell_the_format() {
        for (head, format) in [
            (&b"\xFF\xD8\xFF\xE0"[..], Some(Format::Jpeg)),
            (b"\x89PNG\r\n\x1A\n", Some(Format::Png)),
            (b"GIF89a", Some(Format::Gif)),
            (b"RIFF\x10\0\0\0WEBPVP8 ", Some(Format::WebP)),
            (b"RIFF\x10\0\0\0WAVEfmt ", None),
            (b"\0\0\0\x14ftypmif1\0\0\0\0avif", Some(Format::Avif)),
            (b"\0\0\0\x14ftypmif1\0\0\0\0heic", Some(Format::Heif)),
            (b"\0\0\0\x14ftypisom\0\0\0\0mp42", None),
            // The brand after the end of the box is not one.
            (b"\0\0\0\x10ftypisom\0\0\0\0avif", None),
            (b"II*\0\x08\0\0\0", Some(Format::Tiff)),
            (b"\0\0\x01\0\x02\0", Some(Format::Icon)),
            (
                b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0",
                Some(Format::Bmp),
            ),
            (b"BMW and other makers", None),
            (b"8BPS\0\x02\0\0", Some(Format::Photoshop)),
            (
                b"\xEF\xBB\xBF<?xml version='1.0'?>\n<svg width='1'>",
                Some(Format::Svg),
            ),
            (b"<html><svgs></html>", None),
            (b"", None),
        ] {
            assert_eq!(Format::of(head), format, "{:?}", head.escape_ascii());
        }
    }
}
