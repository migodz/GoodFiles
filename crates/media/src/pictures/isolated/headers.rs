//! Reads the size of a picture without decoding it.
//!
//! The formats that WebView2 shows itself are read here and not by Windows, so that a page is
//! laid out with exactly the size that WebView2 then finds.

use crate::pictures::contents::Format;
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;

/// More parts than this has no real picture.
const MOST_PARTS: usize = 4096;
/// More than any description of a picture needs.
const LONGEST_META: usize = 4 << 20;

/// Size of a picture as it is stored and how it has to be turned to be shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub width: u32,
    pub height: u32,
    /// As in EXIF: 1 to 8, where 1 means as it is stored.
    pub orientation: u8,
}

impl Header {
    fn upright(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            orientation: 1,
        }
    }

    /// Width and height as the picture is shown.
    pub fn shown(self) -> (u32, u32) {
        if self.orientation >= 5 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

/// `None` when the file is damaged, cannot be read, or has a format that is not read here.
pub fn read(format: Format, file: &mut (impl Read + Seek)) -> Option<Header> {
    file.rewind().ok()?;
    let header = match format {
        Format::Jpeg => jpeg(file)?.0,
        Format::Png => png(file)?,
        Format::Gif => {
            let [_, _, _, _, _, _, w1, w2, h1, h2] = bytes(file)?;
            Header::upright(
                u16::from_le_bytes([w1, w2]).into(),
                u16::from_le_bytes([h1, h2]).into(),
            )
        }
        Format::WebP => webp(file)?,
        Format::Avif | Format::Heif => container(file)?,
        Format::Bmp => bmp(file)?,
        Format::Icon => icon(file)?,
        Format::Svg => drawing(file)?,
        Format::Tiff | Format::Raf | Format::Photoshop => return None,
    };
    (header.width > 0 && header.height > 0).then_some(header)
}

pub fn bytes<const N: usize>(file: &mut impl Read) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// Left and top of the first picture of a GIF, which may cover only a part of the whole.
pub fn first_of_gif(file: &mut (impl Read + Seek)) -> Option<(u32, u32)> {
    file.rewind().ok()?;
    let head: [u8; 13] = bytes(file)?;
    skip(file, colors(head[10]))?;
    next_in_gif(file)?;
    let [x1, x2, y1, y2] = bytes(file)?;
    Some((
        u16::from_le_bytes([x1, x2]).into(),
        u16::from_le_bytes([y1, y2]).into(),
    ))
}

/// Goes behind the mark with which the next picture of a GIF begins.
fn next_in_gif(file: &mut (impl Read + Seek)) -> Option<()> {
    for _ in 0..MOST_PARTS {
        match bytes(file)? {
            [0x2C] => return Some(()),
            // An extension begins with a label.
            [0x21] => {
                skip(file, 1)?;
                skip_blocks(file)?;
            }
            _ => return None,
        }
    }
    None
}

/// Blocks of a GIF, of which the last is empty.
fn skip_blocks(file: &mut (impl Read + Seek)) -> Option<()> {
    loop {
        let [length] = bytes(file)?;
        if length == 0 {
            return Some(());
        }
        skip(file, length.into())?;
    }
}

/// Whether a picture moves when WebView2 shows it.
pub fn moves(format: Format, file: &mut (impl Read + Seek)) -> bool {
    file.rewind().is_ok() && has_several(format, file).unwrap_or(false)
}

fn has_several(format: Format, file: &mut (impl Read + Seek)) -> Option<bool> {
    match format {
        Format::Gif => second_of_gif(file),
        Format::Png => {
            let _: [u8; 8] = bytes(file)?;
            for _ in 0..MOST_PARTS {
                let length = u32::from_be_bytes(bytes(file)?);
                match &bytes(file)? {
                    b"acTL" => return Some(u32::from_be_bytes(bytes(file)?) > 1),
                    b"IDAT" | b"IEND" => return Some(false),
                    _ => skip(file, length as usize + 4)?,
                }
            }
            None
        }
        Format::WebP => {
            let head: [u8; 21] = bytes(file)?;
            Some(&head[12..16] == b"VP8X" && head[20] & 2 != 0)
        }
        Format::Avif => {
            let head: [u8; 12] = bytes(file)?;
            Some(head.ends_with(b"avis"))
        }
        _ => None,
    }
}

/// Whether there is a second picture. Damage behind the first one does not matter.
fn second_of_gif(file: &mut (impl Read + Seek)) -> Option<bool> {
    let head: [u8; 13] = bytes(file)?;
    skip(file, colors(head[10]))?;
    next_in_gif(file)?;
    let [.., packed] = bytes::<9>(file)?;
    skip(file, colors(packed))?;
    // How long the codes are at first.
    skip(file, 1)?;
    skip_blocks(file)?;
    Some(next_in_gif(file).is_some())
}

/// Length of the table with the colors of a GIF, or of one of its pictures.
fn colors(packed: u8) -> usize {
    if packed & 0x80 == 0 {
        0
    } else {
        3 << ((packed & 7) + 1)
    }
}

fn some_bytes(file: &mut impl Read, length: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(length as u64).read_to_end(&mut bytes).ok()?;
    (bytes.len() == length).then_some(bytes)
}

/// Also tells whether the picture is an ordinary one: RAW files contain others, which only
/// their own decoders read.
pub fn jpeg(file: &mut (impl Read + Seek)) -> Option<(Header, bool)> {
    let [0xFF, 0xD8] = bytes(file)? else {
        return None;
    };
    let mut orientation = 1;
    for _ in 0..MOST_PARTS {
        let [0xFF, mut marker] = bytes(file)? else {
            return None;
        };
        while marker == 0xFF {
            [marker] = bytes(file)?;
        }
        if matches!(marker, 0x01 | 0xD0..=0xD7) {
            continue;
        }
        let length = usize::from(u16::from_be_bytes(bytes(file)?)).checked_sub(2)?;
        match marker {
            0xC4 | 0xC8 | 0xCC => skip(file, length)?,
            0xC0..=0xCF => {
                let [_, h1, h2, w1, w2] = bytes(file)?;
                let header = Header {
                    width: u16::from_be_bytes([w1, w2]).into(),
                    height: u16::from_be_bytes([h1, h2]).into(),
                    orientation,
                };
                return Some((header, marker <= 0xC2));
            }
            0xE1 => {
                let part = some_bytes(file, length)?;
                if let Some(exif) = part.strip_prefix(b"Exif\0\0") {
                    orientation = turned(exif).unwrap_or(orientation);
                }
            }
            0xD9 | 0xDA => return None,
            _ => skip(file, length)?,
        }
    }
    None
}

fn skip(file: &mut impl Seek, length: usize) -> Option<()> {
    let length = i64::try_from(length).ok()?;
    file.seek(SeekFrom::Current(length)).ok().map(drop)
}

/// The orientation in EXIF data.
fn turned(exif: &[u8]) -> Option<u8> {
    let little = match exif.first_chunk()? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let two = |at: usize| {
        let bytes = *exif.get(at..)?.first_chunk()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let four = |at: usize| {
        let bytes = *exif.get(at..)?.first_chunk()?;
        Some(if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    let list = usize::try_from(four(4)?).ok()?;
    let mut entries = (0..usize::from(two(list)?)).map(|i| list + 2 + i * 12);
    let entry = entries.find(|&entry| two(entry) == Some(274))?;
    let value = u8::try_from(two(entry + 8)?).ok()?;
    (1..=8).contains(&value).then_some(value)
}

fn png(file: &mut (impl Read + Seek)) -> Option<Header> {
    let _: [u8; 16] = bytes(file)?;
    let width = u32::from_be_bytes(bytes(file)?);
    let height = u32::from_be_bytes(bytes(file)?);
    let mut header = Header::upright(width, height);
    skip(file, 5 + 4)?;
    for _ in 0..MOST_PARTS {
        // The size is known; a file that breaks off here is still shown in part.
        let Some(length) = bytes(file).map(u32::from_be_bytes) else {
            break;
        };
        let kind: Option<[u8; 4]> = bytes(file);
        match kind.as_ref() {
            Some(b"eXIf") if length <= 1 << 20 => {
                let exif = some_bytes(file, length as usize)?;
                header.orientation = turned(&exif).unwrap_or(1);
                break;
            }
            Some(b"IDAT" | b"IEND") | None => break,
            Some(_) => skip(file, length as usize + 4)?,
        }
    }
    Some(header)
}

/// WebView2 does not turn these, whatever their EXIF data says.
fn webp(file: &mut impl Read) -> Option<Header> {
    let head: [u8; 30] = bytes(file)?;
    let u24 = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], 0]);
    let (width, height) = match &head[12..16] {
        b"VP8X" => (u24(24) + 1, u24(27) + 1),
        b"VP8L" => {
            let packed = u24(21) | u32::from(head[24]) << 24;
            ((packed & 0x3FFF) + 1, (packed >> 14 & 0x3FFF) + 1)
        }
        b"VP8 " => (u24(26) & 0x3FFF, u24(27) >> 8 & 0x3FFF),
        _ => return None,
    };
    Some(Header::upright(width, height))
}

fn bmp(file: &mut impl Read) -> Option<Header> {
    let head: [u8; 26] = bytes(file)?;
    let four = |at: usize| Some(i32::from_le_bytes(*head.get(at..)?.first_chunk()?));
    let two = |at: usize| Some(u16::from_le_bytes(*head.get(at..)?.first_chunk()?));
    Some(if four(14)? == 12 {
        Header::upright(two(18)?.into(), two(20)?.into())
    } else {
        // Lines from top to bottom have a negative height.
        Header::upright(four(18)?.unsigned_abs(), four(22)?.unsigned_abs())
    })
}

/// The size of the largest picture.
fn icon(file: &mut impl Read) -> Option<Header> {
    largest_in_icon(file).map(|(header, _)| header)
}

/// Size and place of the largest picture of an icon.
fn largest_in_icon(file: &mut impl Read) -> Option<(Header, Range<usize>)> {
    let [_, _, _, _, count, _] = bytes(file)?;
    let size = |side: u8| if side == 0 { 256 } else { u32::from(side) };
    let mut largest = 0;
    let mut found = None;
    for _ in 0..count {
        let entry: [u8; 16] = bytes(file)?;
        let (width, height) = (size(entry[0]), size(entry[1]));
        if width * height > largest {
            largest = width * height;
            let [.., a, b, c, d, e, f, g, h] = entry;
            let length = u32::from_le_bytes([a, b, c, d]) as usize;
            let start = u32::from_le_bytes([e, f, g, h]) as usize;
            let place = start..start.saturating_add(length);
            found = Some((Header::upright(width, height), place));
        }
    }
    found
}

/// The largest picture of an icon when it is a PNG file. Windows refuses such a picture inside
/// an icon unless it has an alpha channel, but many programs write it without one.
#[cfg(any(windows, test))]
pub fn png_in_icon(mut contents: &[u8]) -> Option<&[u8]> {
    let whole = contents;
    let (_, place) = largest_in_icon(&mut contents)?;
    let picture = whole.get(place)?;
    picture.starts_with(b"\x89PNG").then_some(picture)
}

/// A box of an AVIF or HEIF file, and what follows it.
struct Part<'a> {
    kind: [u8; 4],
    contents: &'a [u8],
}

fn parts(mut data: &[u8]) -> impl Iterator<Item = Part<'_>> {
    std::iter::from_fn(move || {
        let length = u32::from_be_bytes(*data.first_chunk()?) as usize;
        let kind = *data.get(4..)?.first_chunk()?;
        let contents = data.get(8..length)?;
        data = &data[length..];
        Some(Part { kind, contents })
    })
}

fn part<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let mut parts = parts(data);
    Some(parts.find(|part| part.kind == *kind)?.contents)
}

/// Size and orientation of the main picture of an AVIF or HEIF file. Windows turns these by
/// itself; for the layout it matters only that a quarter turn exchanges width and height.
fn container(file: &mut (impl Read + Seek)) -> Option<Header> {
    let mut meta = None;
    for _ in 0..16 {
        let length = u32::from_be_bytes(bytes(file)?) as usize;
        let kind: [u8; 4] = bytes(file)?;
        let length = length.checked_sub(8)?;
        if kind == *b"meta" {
            meta = Some(some_bytes(file, length.min(LONGEST_META))?);
            break;
        }
        skip(file, length)?;
    }
    let meta = meta?;
    // Version and flags come first.
    let meta = meta.get(4..)?;
    let main = match part(meta, b"pitm")? {
        [0, _, _, _, id @ ..] => u16::from_be_bytes(*id.first_chunk()?).into(),
        [_, _, _, _, id @ ..] => u32::from_be_bytes(*id.first_chunk()?),
        _ => return None,
    };
    let properties = part(meta, b"iprp")?;
    let all: Vec<_> = parts(part(properties, b"ipco")?).collect();
    let mut header = Header::upright(0, 0);
    let mut turns = 0;
    for number in assigned(part(properties, b"ipma")?, main)? {
        let Some(property) = number.checked_sub(1).and_then(|at| all.get(at)) else {
            continue;
        };
        let contents = property.contents;
        match &property.kind {
            b"ispe" => {
                header.width = u32::from_be_bytes(*contents.get(4..)?.first_chunk()?);
                header.height = u32::from_be_bytes(*contents.get(8..)?.first_chunk()?);
            }
            b"irot" => turns = contents.first()? & 3,
            b"imir" => header.orientation = 2,
            _ => {}
        }
    }
    header.orientation = match (turns, header.orientation) {
        (0, mirrored) => mirrored,
        (2, _) => 3,
        // Against the clock.
        (1, _) => 8,
        _ => 6,
    };
    Some(header)
}

/// Numbers of the properties of one picture, from 1.
fn assigned(list: &[u8], item: u32) -> Option<Vec<usize>> {
    let (&[version, _, _, flags], rest) = list.split_first_chunk()?;
    let mut rest = rest;
    let mut take = |length: usize| {
        let (bytes, after) = rest.split_at_checked(length)?;
        rest = after;
        Some(bytes.iter().fold(0_u32, |all, &b| all << 8 | u32::from(b)))
    };
    let (id, wide) = (if version == 0 { 2 } else { 4 }, flags & 1 == 1);
    for _ in 0..take(4)? {
        let found = take(id)? == item;
        let mut numbers = vec![];
        for _ in 0..take(1)? {
            // The highest bit says that a reader must know the property.
            numbers.push(if wide {
                take(2)? & 0x7FFF
            } else {
                take(1)? & 0x7F
            });
        }
        if found {
            return numbers
                .into_iter()
                .map(|n| usize::try_from(n).ok())
                .collect();
        }
    }
    None
}

/// A drawing has the size that it names, or that of its own coordinates.
fn drawing(file: &mut impl Read) -> Option<Header> {
    let mut text = Vec::new();
    file.take(64 << 10).read_to_end(&mut text).ok()?;
    let mut reader = Reader::from_reader(text.as_slice());
    let mut buffer = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer).ok()? {
            Event::Start(tag) | Event::Empty(tag) => {
                return (tag.local_name().as_ref() == "svg").then(|| size_of_drawing(&tag));
            }
            Event::Eof => return None,
            _ => buffer.clear(),
        }
    }
}

fn size_of_drawing(tag: &BytesStart) -> Header {
    let value = |name: &str| {
        let value = tag.try_get_attribute(name).ok()??;
        Some(value.value.into_owned())
    };
    let coordinates = value("viewBox").and_then(|text| {
        let numbers = text.split(|c: char| c == ',' || c.is_whitespace());
        let numbers = numbers.filter(|part| !part.is_empty()).map(str::parse);
        let numbers: Vec<f64> = numbers.collect::<Result<_, _>>().ok()?;
        match numbers[..] {
            [_, _, width, height] if width > 0.0 && height > 0.0 => Some((width, height)),
            _ => None,
        }
    });
    let named = |name| value(name).and_then(|text| length(&text));
    let (width, height) = match (named("width"), named("height"), coordinates) {
        (Some(width), Some(height), _) => (width, height),
        (Some(width), None, Some((w, h))) => (width, width * h / w),
        (None, Some(height), Some((w, h))) => (height * w / h, height),
        (None, None, Some(size)) => size,
        // As browsers do.
        (width, height, None) => (width.unwrap_or(300.0), height.unwrap_or(150.0)),
    };
    let whole = |side: f64| side.round().clamp(1.0, 65_535.0) as u32;
    Header::upright(whole(width), whole(height))
}

/// A length in pixels. `None` for one that depends on the page, such as `100%`.
fn length(text: &str) -> Option<f64> {
    let text = text.trim();
    let end = text
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let pixels = match unit {
        "" | "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        _ => return None,
    };
    let number: f64 = number.trim().parse().ok()?;
    (number > 0.0).then_some(number * pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn picture(name: &str) -> Vec<u8> {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pictures/");
        std::fs::read(format!("{folder}{name}")).unwrap()
    }

    fn size(contents: &[u8]) -> Option<(u32, u32, u8)> {
        let format = Format::of(contents).unwrap();
        let header = read(format, &mut Cursor::new(contents))?;
        let (width, height) = header.shown();
        Some((width, height, header.orientation))
    }

    #[test]
    fn the_size_is_that_of_the_picture_as_it_is_shown() {
        for (name, expected) in [
            ("turned.jpg", (200, 300, 6)),
            ("cmyk.jpg", (96, 64, 1)),
            ("turned.png", (20, 40, 6)),
            ("deep.png", (96, 64, 1)),
            ("moving.gif", (48, 32, 1)),
            ("simple.webp", (40, 20, 1)),
            ("exact.webp", (40, 20, 1)),
            // The EXIF data asks for a quarter turn, which WebView2 does not make.
            ("turned.webp", (40, 20, 1)),
            ("turned.avif", (20, 40, 6)),
            ("simple.bmp", (40, 20, 1)),
            ("sizes.ico", (64, 64, 1)),
        ] {
            assert_eq!(size(&picture(name)), Some(expected), "{name}");
        }
    }

    #[test]
    fn the_largest_picture_of_an_icon_may_be_a_file_of_its_own() {
        let icon = picture("sizes.ico");
        let largest = png_in_icon(&icon).unwrap();
        assert_eq!(size(largest), Some((64, 64, 1)));
        // Its end lies outside.
        assert_eq!(png_in_icon(&icon[..icon.len() - 1]), None);
        assert_eq!(png_in_icon(b""), None);
    }

    #[test]
    fn the_first_picture_of_an_animation_has_a_place() {
        let gif = picture("moving.gif");
        assert_eq!(first_of_gif(&mut Cursor::new(&gif)), Some((24, 8)));
        for end in 0..gif.len() {
            let _ = first_of_gif(&mut Cursor::new(&gif[..end]));
        }
    }

    #[test]
    fn animations_are_told_from_pictures_that_stand_still() {
        for (name, expected) in [
            ("moving.gif", true),
            ("moving.png", true),
            ("moving.webp", true),
            ("clear.png", false),
            ("simple.webp", false),
            ("turned.webp", false),
            ("turned.avif", false),
            ("turned.jpg", false),
        ] {
            let contents = picture(name);
            let format = Format::of(&contents).unwrap();
            assert_eq!(
                moves(format, &mut Cursor::new(&contents)),
                expected,
                "{name}"
            );
            for end in 0..contents.len().min(600) {
                moves(format, &mut Cursor::new(&contents[..end]));
            }
        }
        let gif = picture("moving.gif");
        let second = gif.iter().rposition(|&byte| byte == 0x2C).unwrap();
        assert!(!moves(Format::Gif, &mut Cursor::new(&gif[..second - 8])));
    }

    #[test]
    fn drawings_name_their_size_in_many_ways() {
        for (attributes, expected) in [
            ("width='40' height='20px'", (40, 20)),
            ("width='1in' height='25.4mm'", (96, 96)),
            ("width='100%' height='100%' viewBox='0 0 24 12'", (24, 12)),
            ("width='48' viewBox='0,0,24,12'", (48, 24)),
            ("viewBox='0 0 0 0'", (300, 150)),
            ("", (300, 150)),
        ] {
            let text = format!("<?xml version='1.0'?><!-- x --><svg {attributes}><g/></svg>");
            let (width, height, _) = size(text.as_bytes()).unwrap();
            assert_eq!((width, height), expected, "{attributes}");
        }
    }

    #[test]
    fn damaged_files_have_no_size_and_never_cause_a_panic() {
        for name in [
            "turned.jpg",
            "turned.png",
            "moving.gif",
            "simple.webp",
            "exact.webp",
            "turned.avif",
            "simple.bmp",
            "sizes.ico",
        ] {
            let contents = picture(name);
            let format = Format::of(&contents).unwrap();
            for end in 0..contents.len().min(600) {
                let _ = read(format, &mut Cursor::new(&contents[..end]));
            }
            assert_eq!(read(format, &mut Cursor::new(&contents[..6])), None);
            for at in 0..contents.len().min(600) {
                for value in [0, 0x7F, 0xFF] {
                    let mut changed = contents.clone();
                    changed[at] = value;
                    let _ = read(format, &mut Cursor::new(&changed));
                }
            }
        }
    }
}
