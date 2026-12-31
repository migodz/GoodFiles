//! Pictures inside documents.

use crate::text::Stop;
use crate::text::zipped::{Archive, Book, links_of, part};
use gf_contracts::ErrorCode;
use gf_contracts::media::VisualInfo;
use std::io::Read;
use zip::result::ZipError;

/// A picture that is longer is not shown.
const LONGEST: u64 = super::archive::LONGEST_PICTURE;
/// Holds the size of a picture, also behind the thumbnail that cameras store.
const HEAD: u64 = 256 << 10;

/// Name and contents of a picture as the document stores it, such as a PNG or JPEG file.
/// `number` is its place in the archive.
pub fn read(archive: &mut Archive, number: usize) -> Result<(String, Vec<u8>), Stop> {
    let mut bytes = Vec::new();
    let part = match archive.by_index(number) {
        Err(ZipError::FileNotFound) => return Err(ErrorCode::NotFound.into()),
        part => part?,
    };
    let name = String::from_utf8_lossy(part.name_raw()).into_owned();
    part.take(LONGEST + 1).read_to_end(&mut bytes)?;
    match bytes.len() as u64 > LONGEST {
        true => Err(ErrorCode::TooLarge.into()),
        false => Ok((name, bytes)),
    }
}

/// Writes the number of a part in the place of its name, for an address.
pub fn number(archive: &Archive, visual: &mut VisualInfo) {
    let name = visual.url.take();
    let number = name.and_then(|name| archive.index_for_name(&name));
    visual.url = number.map(|number| number.to_string());
}

/// Name of the part with a picture of the first page, or of the cover of a book.
pub fn cover(archive: &mut Archive) -> Result<Option<String>, Stop> {
    if let Some(links) = part(archive, "_rels/.rels")? {
        let links = links_of(&links, "");
        let cover = links
            .into_iter()
            .find(|link| link.kind.ends_with("/thumbnail"));
        return Ok(cover.map(|link| link.target));
    }
    // OpenDocument, then Pages, Numbers and Keynote.
    for name in [
        "Thumbnails/thumbnail.png",
        "preview.jpg",
        "QuickLook/Thumbnail.jpg",
    ] {
        if archive.index_for_name(name).is_some() {
            return Ok(Some(name.to_owned()));
        }
    }
    if archive.index_for_name("META-INF/container.xml").is_some() {
        return Ok(Book::open(archive)?.cover);
    }
    Ok(None)
}

/// The cover, if there is one that can be drawn. The address is the name of its part.
pub fn describe_cover(archive: &mut Archive) -> Option<VisualInfo> {
    let part = cover(archive).ok()??;
    let (width, height) = size_of(archive, &part)?;
    Some(VisualInfo {
        url: Some(part),
        width,
        height,
        duration_ms: None,
        approximate: false,
    })
}

/// Width and height of a picture, if it is of a usual format.
pub fn size_of(archive: &mut Archive, name: &str) -> Option<(u32, u32)> {
    let mut head = Vec::new();
    let part = archive.by_name(name).ok()?;
    // What stands before the damage may be enough.
    let _ = part.take(HEAD).read_to_end(&mut head);
    size(&head)
}

/// From the beginning of a PNG, JPEG, GIF, BMP or WebP file.
fn size(head: &[u8]) -> Option<(u32, u32)> {
    let big = |at: usize| Some(u32::from_be_bytes(*head.get(at..)?.first_chunk()?));
    let short = |at: usize| {
        Some(u32::from(u16::from_le_bytes(
            *head.get(at..)?.first_chunk()?,
        )))
    };
    if head.starts_with(b"\x89PNG") {
        return Some((big(16)?, big(20)?));
    }
    if head.starts_with(b"GIF8") {
        return Some((short(6)?, short(8)?));
    }
    if head.starts_with(b"BM") {
        let long = |at: usize| Some(i32::from_le_bytes(*head.get(at..)?.first_chunk()?));
        return Some((long(18)?.unsigned_abs(), long(22)?.unsigned_abs()));
    }
    if head.starts_with(b"RIFF") {
        let long = |at: usize| Some(u32::from_le_bytes(*head.get(at..)?.first_chunk()?));
        return match head.get(12..16)? {
            b"VP8X" => Some(((long(24)? & 0xFF_FFFF) + 1, (long(27)? & 0xFF_FFFF) + 1)),
            b"VP8L" => {
                let bits = long(21)?;
                Some(((bits & 0x3FFF) + 1, (bits >> 14 & 0x3FFF) + 1))
            }
            _ => Some((short(26)? & 0x3FFF, short(28)? & 0x3FFF)),
        };
    }
    if !head.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    loop {
        let [0xFF, kind] = *head.get(at..)?.first_chunk()? else {
            return None;
        };
        let length = usize::from(u16::from_be_bytes(*head.get(at + 2..)?.first_chunk()?));
        // Start of frame, in one of its variants.
        if matches!(kind, 0xC0..=0xCF) && !matches!(kind, 0xC4 | 0xC8 | 0xCC) {
            let [_, h1, h2, w1, w2] = *head.get(at + 4..)?.first_chunk()?;
            let wide = |high, low| u32::from(u16::from_be_bytes([high, low]));
            return Some((wide(w1, w2), wide(h1, h2)));
        }
        at += 2 + length;
    }
}

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn the_size_is_read_from_the_beginning() {
        let png = b"\x89PNG\r\n\x1A\n\0\0\0\rIHDR\0\0\x01\x02\0\0\0\x03\x08";
        assert_eq!(size(png), Some((258, 3)));
        assert_eq!(size(b"GIF89a\x05\0\x06\x01"), Some((5, 262)));
        let jpeg = b"\xFF\xD8\xFF\xE0\0\x04ab\xFF\xC2\0\x11\x08\0\x10\0\x20\x03";
        assert_eq!(size(jpeg), Some((32, 16)));
        let webp = b"RIFF\0\0\0\0WEBPVP8X\x0A\0\0\0\0\0\0\0\x07\0\0\x03\0\0\0";
        assert_eq!(size(webp), Some((8, 4)));
        for cut in [
            &png[..10],
            &jpeg[..9],
            &webp[..14],
            b"",
            b"text",
            b"\xFF\xD8\0\0",
        ] {
            assert_eq!(size(cut), None);
        }
    }
}
