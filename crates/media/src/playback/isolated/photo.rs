//! Finds in a picture what cameras and programs wrote into it, without reading its pixels.
//!
//! The parts are the same in every format: EXIF, XMP and the color profile.

use super::clock::Local;
use super::exif::{Exif, List};
use super::properties::Wanted;
use super::reading::{Contents, MOST_PARTS, beginning, big, go, part, place};
use super::xmp;
use crate::pictures::contents::{Format, HEAD};
use crate::pictures::isolated::headers::{self, Header, bytes};
use crate::pictures::isolated::raw;
use encoding_rs::UTF_16BE;
use flate2::read::ZlibDecoder;
use gf_contracts::media::{PropertyKey, PropertyValue};
use std::io::Cursor;

/// Programs write a few hundred KB at most, with a small picture in it.
const LONGEST_EXIF: u64 = 4 << 20;
const LONGEST_XMP: u64 = 1 << 20;
/// The name of a profile stands at its beginning.
const PROFILE: u64 = 64 << 10;
/// Boxes that describe the pictures of an AVIF or HEIF file.
const LONGEST_META: u64 = 4 << 20;

const EXIF: [PropertyKey; 11] = [
    PropertyKey::DateTaken,
    PropertyKey::CameraMaker,
    PropertyKey::CameraModel,
    PropertyKey::Lens,
    PropertyKey::Aperture,
    PropertyKey::ExposureTime,
    PropertyKey::Iso,
    PropertyKey::FocalLength,
    PropertyKey::Latitude,
    PropertyKey::Longitude,
    PropertyKey::Resolution,
];
/// EXIF and XMP may both have these.
const DESCRIPTION: [PropertyKey; 3] =
    [PropertyKey::Title, PropertyKey::Author, PropertyKey::Rating];

/// Everything that a picture says about itself, before the better source is chosen.
#[derive(Default)]
struct Found {
    exif: Option<Exif>,
    xmp: Option<Vec<u8>>,
    /// Name of the color space.
    space: Option<String>,
    /// In dots per inch.
    resolution: Option<f64>,
    title: Option<String>,
    author: Option<String>,
}

/// Which parts are worth reading.
struct Needs {
    exif: bool,
    xmp: bool,
    space: bool,
    resolution: bool,
}

impl Needs {
    fn of(wanted: &Wanted) -> Self {
        let xmp = wanted.has_any(&DESCRIPTION);
        let space = wanted.has(PropertyKey::ColorSpace);
        Self {
            exif: xmp || space || wanted.has_any(&EXIF),
            xmp,
            space,
            resolution: wanted.has(PropertyKey::Resolution),
        }
    }

    fn nothing(&self) -> bool {
        !(self.exif || self.xmp || self.space || self.resolution)
    }
}

/// What is damaged or missing is left out. `to_utc` is for cameras that do not tell their time
/// zone.
pub fn read(
    file: &mut impl Contents,
    extension: &str,
    to_utc: &dyn Fn(Local) -> Option<f64>,
    wanted: &mut Wanted,
) {
    let head = go(file, 0).and_then(|()| beginning(file, HEAD as u64));
    let head = head.unwrap_or_default();
    let canon = head.get(4..12) == Some(b"ftypcrx ");
    let format = Format::of(&head);
    let needs = Needs::of(wanted);
    let mut found = Found::default();
    if !needs.nothing() || canon {
        let _ = match format {
            Some(Format::Jpeg) => found.jpeg(file, 0, &needs),
            Some(Format::Png) => found.png(file, &needs),
            Some(Format::WebP) => found.webp(file, &needs),
            Some(Format::Avif | Format::Heif) => found.container(file, &needs),
            Some(Format::Tiff) => found.tiff(file, &needs),
            Some(Format::Raf) => {
                raw::read(file).and_then(|raw| found.jpeg(file, raw.embedded?.start, &needs))
            }
            _ if canon => found.canon(file),
            _ => None,
        };
    }
    if wanted.has(PropertyKey::Dimensions) {
        wanted.header(match format {
            Some(Format::Raf) => raw::read(file).and_then(|raw| raw.full),
            Some(Format::Tiff) if raw::is_plain(extension) => raw::plain(file),
            Some(Format::Tiff) => raw::read(file).and_then(|raw| raw.full),
            Some(format) => headers::read(format, file),
            None => found.exif.as_ref().and_then(size_in),
        });
    }
    if let Some(xmp) = found.xmp {
        xmp::read(xmp, wanted);
    }
    wanted.text(PropertyKey::Title, found.title.as_deref());
    wanted.text(PropertyKey::Author, found.author.as_deref());
    // A profile says more than the number in EXIF data.
    wanted.text(PropertyKey::ColorSpace, found.space.as_deref());
    if let Some(exif) = found.exif {
        exif.list_into(to_utc, wanted);
    }
    let resolution = found.resolution.unwrap_or(0.0);
    let resolution = (resolution * 100.0).round() / 100.0;
    if resolution.is_finite() && resolution > 0.0 {
        wanted.add(PropertyKey::Resolution, PropertyValue::Number(resolution));
    }
}

/// For a file whose own structure tells no size.
fn size_in(exif: &Exif) -> Option<Header> {
    let [width, height, orientation] = exif.stored;
    let orientation = orientation.and_then(|number| u8::try_from(number).ok());
    Some(Header {
        width: width?,
        height: height?,
        orientation: orientation.unwrap_or(1),
    })
}

impl Found {
    fn exif_in(&mut self, exif: &[u8]) {
        // WebP and HEIF may keep the mark of JPEG.
        let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
        let mut read = Exif::default();
        if read.read(&mut Cursor::new(exif), List::Main).is_some() {
            self.exif = Some(read);
        }
    }

    fn jpeg(&mut self, file: &mut impl Contents, start: u64, needs: &Needs) -> Option<()> {
        go(file, start)?;
        let [0xFF, 0xD8] = bytes(file)? else {
            return None;
        };
        let mut at = start + 2;
        for _ in 0..MOST_PARTS {
            // Everything stands before the pixels, and mostly at the beginning.
            let done = (self.exif.is_some() || !needs.exif)
                && (self.xmp.is_some() || !needs.xmp)
                && (self.space.is_some() || !needs.space);
            if done {
                return Some(());
            }
            go(file, at)?;
            let [0xFF, marker] = bytes(file)? else {
                return None;
            };
            if matches!(marker, 0x01 | 0xD0..=0xD7 | 0xFF) {
                at += if marker == 0xFF { 1 } else { 2 };
                continue;
            }
            let length = u16::from_be_bytes(bytes(file)?).checked_sub(2)?;
            let useful = match marker {
                0xDA | 0xD9 => return Some(()),
                0xE0 => needs.resolution,
                0xE1 => needs.exif || needs.xmp,
                0xE2 => needs.space,
                _ => false,
            };
            at += 4;
            if useful {
                let segment = beginning(file, length.into())?;
                self.segment(marker, &segment);
            }
            at += u64::from(length);
        }
        None
    }

    fn segment(&mut self, marker: u8, data: &[u8]) {
        if let Some(exif) = data.strip_prefix(b"Exif\0\0")
            && self.exif.is_none()
        {
            self.exif_in(exif);
        } else if let Some(xmp) = data.strip_prefix(b"http://ns.adobe.com/xap/1.0/\0") {
            self.xmp.get_or_insert_with(|| xmp.to_owned());
        } else if let Some([1, _, profile @ ..]) = data.strip_prefix(b"ICC_PROFILE\0") {
            // The first of several parts.
            self.space = name_of(profile);
        } else if marker == 0xE0
            && let Some([_, _, unit, x1, x2, ..]) = data.strip_prefix(b"JFIF\0")
        {
            let density = f64::from(u16::from_be_bytes([*x1, *x2]));
            self.resolution = match unit {
                1 => Some(density),
                2 => Some(density * 2.54),
                _ => None,
            };
        }
    }

    fn png(&mut self, file: &mut impl Contents, needs: &Needs) -> Option<()> {
        let mut at = 8;
        for _ in 0..MOST_PARTS {
            go(file, at)?;
            let length = u64::from(u32::from_be_bytes(bytes(file)?));
            let kind: [u8; 4] = bytes(file)?;
            let most = match &kind {
                b"eXIf" if needs.exif => LONGEST_EXIF,
                b"iCCP" | b"sRGB" if needs.space => PROFILE,
                b"pHYs" if needs.resolution => 9,
                b"iTXt" | b"tEXt" if needs.xmp => LONGEST_XMP,
                b"IDAT" | b"IEND" => return Some(()),
                _ => 0,
            };
            if most > 0 {
                let data = beginning(file, length.min(most))?;
                self.chunk(&kind, &data);
            }
            at += 12 + length;
        }
        None
    }

    fn chunk(&mut self, kind: &[u8; 4], data: &[u8]) -> Option<()> {
        match kind {
            b"eXIf" => self.exif_in(data),
            b"sRGB" => {
                self.space.get_or_insert("sRGB".into());
            }
            b"iCCP" => {
                // A name that programs choose freely, and how it is compressed.
                let compressed = data.get(place(data, b"\0")? + 2..)?;
                let profile = beginning(&mut ZlibDecoder::new(compressed), PROFILE);
                self.space = name_of(&profile?).or(self.space.take());
            }
            b"pHYs" => {
                if let (Some(across), Some(1)) = (big::<u32>(data, 0), data.get(8)) {
                    self.resolution = Some(f64::from(across) * 0.0254);
                }
            }
            b"tEXt" => {
                let end = place(data, b"\0")?;
                let (name, text) = (&data[..end], &data[end + 1..]);
                let text: String = text.iter().copied().map(char::from).collect();
                self.note(name, text);
            }
            b"iTXt" => {
                let end = place(data, b"\0")?;
                let name = &data[..end];
                let [compressed, _, rest @ ..] = data.get(end + 1..)? else {
                    return None;
                };
                // Language and translated name.
                let rest = rest.get(place(rest, b"\0")? + 1..)?;
                let text = rest.get(place(rest, b"\0")? + 1..)?;
                let text = match compressed {
                    0 => text.to_vec(),
                    _ => beginning(&mut ZlibDecoder::new(text), LONGEST_XMP)?,
                };
                if name == b"XML:com.adobe.xmp" {
                    self.xmp = Some(text);
                } else {
                    self.note(name, String::from_utf8(text).ok()?);
                }
            }
            _ => {}
        }
        Some(())
    }

    fn note(&mut self, name: &[u8], text: String) {
        match name {
            b"Title" => self.title = Some(text),
            b"Author" => self.author = Some(text),
            _ => {}
        }
    }

    fn webp(&mut self, file: &mut impl Contents, needs: &Needs) -> Option<()> {
        let mut at = 12;
        for _ in 0..MOST_PARTS {
            go(file, at)?;
            let kind: [u8; 4] = bytes(file)?;
            let length = u64::from(u32::from_le_bytes(bytes(file)?));
            match &kind {
                // Only the extended format has anything else.
                b"VP8 " | b"VP8L" if at == 12 => return Some(()),
                b"ICCP" if needs.space => {
                    self.space = name_of(&beginning(file, length.min(PROFILE))?);
                }
                b"EXIF" if needs.exif => {
                    self.exif_in(&beginning(file, length.min(LONGEST_EXIF))?);
                }
                b"XMP " if needs.xmp => {
                    self.xmp = Some(beginning(file, length.min(LONGEST_XMP))?);
                }
                _ => {}
            }
            at += 8 + length + length % 2;
        }
        None
    }

    /// TIFF, and the RAW files that are built on it.
    fn tiff(&mut self, file: &mut impl Contents, needs: &Needs) -> Option<()> {
        let mut exif = Exif::default();
        exif.read(file, List::Main)?;
        if let Some((start, length)) = exif.xmp.filter(|_| needs.xmp) {
            self.xmp = part(file, start, length, LONGEST_XMP);
        }
        if let Some((start, length)) = exif.profile.filter(|_| needs.space) {
            let profile = part(file, start, length.min(PROFILE), PROFILE);
            self.space = profile.and_then(|profile| name_of(&profile));
        }
        self.exif = Some(exif);
        Some(())
    }

    /// The newer RAW files of Canon keep each list of EXIF data in a box of its own.
    fn canon(&mut self, file: &mut impl Contents) -> Option<()> {
        const OWN: [u8; 16] = [
            0x85, 0xC0, 0xB6, 0x87, 0x82, 0x0F, 0x11, 0xE0, 0x81, 0x11, 0xF4, 0xCE, 0x46, 0x2B,
            0x6A, 0x48,
        ];
        let moov = find_box(file, 0, b"moov", LONGEST_META)?;
        let own = boxes(&moov).find(|(kind, data)| *kind == *b"uuid" && data.starts_with(&OWN))?;
        let mut exif = Exif::default();
        for (kind, data) in boxes(&own.1[OWN.len()..]) {
            let list = match &kind {
                b"CMT1" => List::Main,
                b"CMT2" => List::Details,
                b"CMT4" => List::Place,
                _ => continue,
            };
            exif.read(&mut Cursor::new(data), list);
        }
        self.exif = Some(exif);
        Some(())
    }

    /// AVIF and HEIF.
    fn container(&mut self, file: &mut impl Contents, needs: &Needs) -> Option<()> {
        let meta = find_box(file, 0, b"meta", LONGEST_META)?;
        // Version and flags come first.
        let inside = |kind: &[u8; 4]| {
            let mut all = boxes(meta.get(4..).unwrap_or_default());
            all.find(|(found, _)| found == kind).map(|(_, data)| data)
        };
        if needs.space
            && let Some(properties) = inside(b"iprp")
            && let Some((_, all)) = boxes(properties).find(|(kind, _)| kind == b"ipco")
        {
            let colors = boxes(all).filter(|(kind, _)| kind == b"colr");
            self.space = colors
                .map(|(_, data)| space_of(data))
                .fold(None, Option::or);
        }
        let places = inside(b"iloc")?;
        for (number, kind) in items(inside(b"iinf")?) {
            let is_exif = kind == Item::Exif;
            let most = match kind {
                Item::Exif if needs.exif && self.exif.is_none() => LONGEST_EXIF,
                Item::Xmp if needs.xmp && self.xmp.is_none() => LONGEST_XMP,
                _ => continue,
            };
            let Some((in_meta, start, length)) = place_of(places, number) else {
                continue;
            };
            let data = if in_meta {
                let data =
                    inside(b"idat").and_then(|data| data.get(usize::try_from(start).ok()?..));
                data.and_then(|data| data.get(..usize::try_from(length).ok()?))
                    .map(<[u8]>::to_vec)
            } else {
                part(file, start, length, most)
            };
            let Some(data) = data else { continue };
            if is_exif {
                // First comes the number of bytes to pass over.
                let skip = big::<u32>(&data, 0)? as usize;
                self.exif_in(data.get(skip.checked_add(4)?..).unwrap_or_default());
            } else {
                self.xmp = Some(data);
            }
        }
        Some(())
    }
}

/// Contents of the first box of this kind at the outer level.
fn find_box(file: &mut impl Contents, mut at: u64, wanted: &[u8; 4], most: u64) -> Option<Vec<u8>> {
    for _ in 0..64 {
        go(file, at)?;
        let short = u32::from_be_bytes(bytes(file)?);
        let kind: [u8; 4] = bytes(file)?;
        let (length, head) = match short {
            1 => (u64::from_be_bytes(bytes(file)?), 16),
            length => (length.into(), 8),
        };
        if kind == *wanted {
            return part(file, at + head, length.checked_sub(head)?, most);
        }
        at = at.checked_add(length.max(head))?;
    }
    None
}

fn boxes(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let length = usize::try_from(big::<u32>(data, 0)?).ok()?;
        let kind = *data.get(4..)?.first_chunk()?;
        let contents = data.get(8..length)?;
        data = &data[length..];
        Some((kind, contents))
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Exif,
    Xmp,
}

/// Numbers of the items with EXIF and XMP.
fn items(list: &[u8]) -> Vec<(u32, Item)> {
    let entries = match list.first() {
        Some(0) => list.get(6..),
        _ => list.get(8..),
    };
    let entry = |(kind, data): ([u8; 4], &[u8])| {
        let (number, rest) = match (kind == *b"infe", data.first()?) {
            (true, 2) => (big::<u16>(data, 4)?.into(), data.get(8..)?),
            (true, 3) => (big::<u32>(data, 4)?, data.get(10..)?),
            _ => return None,
        };
        let item = match rest.first_chunk()? {
            b"Exif" => Item::Exif,
            b"mime" if place(rest, b"application/rdf+xml").is_some() => Item::Xmp,
            _ => return None,
        };
        Some((number, item))
    };
    let entries = boxes(entries.unwrap_or_default()).take(MOST_PARTS);
    entries.filter_map(entry).collect()
}

/// Whether an item lies in the box `idat`, where it begins and how long it is.
fn place_of(list: &[u8], wanted: u32) -> Option<(bool, u64, u64)> {
    let version = *list.first()?;
    let mut rest = list.get(4..)?;
    let mut take = |length: u8| {
        let (bytes, after) = rest.split_at_checked(length.into())?;
        rest = after;
        Some(bytes.iter().fold(0_u64, |all, &b| all << 8 | u64::from(b)))
    };
    let sizes = [take(1)?, take(1)?].map(|both| [(both >> 4) as u8, (both & 15) as u8]);
    let [[offset, length], [base, index]] = sizes;
    if sizes.iter().flatten().any(|&size| size > 8) {
        return None;
    }
    let wide = if version < 2 { 2 } else { 4 };
    for _ in 0..take(wide)?.min(MOST_PARTS as u64) {
        let number = take(wide)?;
        let method = if version > 0 { take(2)? & 15 } else { 0 };
        take(2)?;
        let start = take(base)?;
        let parts = take(2)?;
        for part in 0..parts {
            if version > 0 {
                take(index)?;
            }
            let place = (take(offset)?, take(length)?);
            // Descriptions are never divided.
            if number == u64::from(wanted) && part == 0 && parts == 1 && method < 2 {
                return Some((method == 1, start.checked_add(place.0)?, place.1));
            }
        }
    }
    None
}

/// The color space in a box `colr`.
fn space_of(data: &[u8]) -> Option<String> {
    match data.first_chunk()? {
        b"prof" | b"rICC" => name_of(&data[4..]),
        // Numbers of the colors and of the curve.
        b"nclx" => {
            let name = match (big::<u16>(data, 4)?, big::<u16>(data, 6)?) {
                (1, 13) => "sRGB",
                (12, _) => "Display P3",
                (9, 16) => "Rec. 2100 PQ",
                (9, 18) => "Rec. 2100 HLG",
                (9, _) => "Rec. 2020",
                (1, _) => "Rec. 709",
                _ => return None,
            };
            Some(name.into())
        }
        _ => None,
    }
}

/// The name that a color profile gives itself.
fn name_of(profile: &[u8]) -> Option<String> {
    if profile.get(36..40)? != b"acsp" {
        return None;
    }
    let count = big::<u32>(profile, 128)?.min(100) as usize;
    let mut tags = (0..count).filter_map(|number| profile.get(132 + number * 12..));
    let tag = tags.find(|tag| tag.starts_with(b"desc"))?;
    let start = usize::try_from(big::<u32>(tag, 4)?).ok()?;
    let text = profile.get(start..)?;
    let name = match text.first_chunk()? {
        b"desc" => {
            let length = usize::try_from(big::<u32>(text, 8)?).ok()?;
            let name = text.get(12..)?;
            String::from_utf8_lossy(&name[..length.min(name.len()).min(200)]).into_owned()
        }
        // One text for each language, of which the first is that of the maker.
        b"mluc" => {
            let length = usize::try_from(big::<u32>(text, 20)?).ok()?;
            let start = usize::try_from(big::<u32>(text, 24)?).ok()?;
            let name = text.get(start..)?;
            let name = &name[..length.min(name.len()).min(400)];
            UTF_16BE.decode_without_bom_handling(name).0.into_owned()
        }
        _ => return None,
    };
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}
