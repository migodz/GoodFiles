//! What stands before the picture in a JPEG file.

use super::{Density, Metadata, exif, xmp_length};
use std::io::Write;

const EXIF: &[u8] = b"Exif\0\0";
const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const PROFILE: &[u8] = b"ICC_PROFILE\0";
const PHOTOSHOP: &[u8] = b"Photoshop 3.0\0";
/// Of the contents of a segment.
const LONGEST: usize = 65_533;
/// Number of the resource of Photoshop that holds IPTC.
const IPTC: u16 = 0x404;

/// Kind and contents of the segments up to the data of the picture.
fn segments(file: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut rest = file.strip_prefix(b"\xFF\xD8").unwrap_or_default();
    std::iter::from_fn(move || {
        while let [0xFF, 0xFF, ..] = rest {
            rest = &rest[1..];
        }
        let [0xFF, kind, high, low, ..] = *rest else {
            return None;
        };
        if matches!(kind, 0xD0..=0xDA) {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([high, low]));
        let contents = rest.get(4..2 + length)?;
        rest = &rest[2 + length..];
        Some((kind, contents))
    })
}

pub fn read(file: &[u8]) -> Metadata {
    let mut found = Metadata::default();
    let mut profile: Vec<(u8, &[u8])> = vec![];
    for (kind, contents) in segments(file) {
        match kind {
            0xE0 if contents.starts_with(b"JFIF\0") => {
                found.density = found.density.or_else(|| density(contents));
            }
            0xE1 => {
                if let Some(exif) = contents.strip_prefix(EXIF) {
                    found.exif.get_or_insert_with(|| exif.to_vec());
                } else if let Some(xmp) = contents.strip_prefix(XMP) {
                    found.xmp.get_or_insert_with(|| xmp.to_vec());
                }
            }
            0xE2 => {
                if let Some([number, _, part @ ..]) = contents.strip_prefix(PROFILE) {
                    profile.push((*number, part));
                }
            }
            0xED => {
                if let Some(resources) = contents.strip_prefix(PHOTOSHOP) {
                    let iptc = resource(resources, IPTC);
                    found.iptc = found.iptc.or(iptc.map(<[u8]>::to_vec));
                }
            }
            0xFE => found.comments.push(contents.to_vec()),
            _ => {}
        }
    }
    profile.sort_by_key(|(number, _)| *number);
    let profile: Vec<u8> = profile
        .into_iter()
        .flat_map(|(_, part)| part)
        .copied()
        .collect();
    found.profile = Some(profile).filter(|profile| !profile.is_empty());
    found
}

fn density(jfif: &[u8]) -> Option<Density> {
    let [_, _, _, _, _, _, _, unit, x1, x2, y1, y2, ..] = *jfif else {
        return None;
    };
    let per_metre = match unit {
        1 => 1.0 / 0.0254,
        2 => 100.0,
        _ => return None,
    };
    let side = |a, b| f64::from(u16::from_be_bytes([a, b])) * per_metre;
    Some(Density {
        across: side(x1, x2),
        down: side(y1, y2),
    })
}

/// A part of what Photoshop writes, by its number.
fn resource(mut resources: &[u8], wanted: u16) -> Option<&[u8]> {
    while let Some(rest) = resources.strip_prefix(b"8BIM") {
        let [n1, n2, name, ..] = *rest else {
            return None;
        };
        // The name with its length, and later the contents, fill whole pairs of bytes.
        let start = 2 + (usize::from(name) + 2) / 2 * 2;
        let length = u32::from_be_bytes(*rest.get(start..)?.first_chunk()?) as usize;
        let end = (start + 4).checked_add(length)?;
        let contents = rest.get(start + 4..end)?;
        if u16::from_be_bytes([n1, n2]) == wanted {
            return Some(contents);
        }
        resources = rest.get(end.next_multiple_of(2)..)?;
    }
    None
}

/// Puts the descriptions into a file that an encoder has made, in the place of its own.
/// `None` when the file is not what an encoder makes.
pub fn write(file: &[u8], metadata: &Metadata) -> Option<Vec<u8>> {
    let mut result = Vec::with_capacity(file.len() + metadata.length() + 1024);
    result.extend(b"\xFF\xD8");
    let mut add = |kind: u8, parts: &[&[u8]]| {
        let length: usize = parts.iter().map(|part| part.len()).sum();
        if length <= LONGEST {
            result.extend([0xFF, kind]);
            result.extend((length as u16 + 2).to_be_bytes());
            parts.iter().for_each(|part| result.extend(*part));
        }
    };
    let dots = |per_metre: f64| ((per_metre * 0.0254).round() as u16).to_be_bytes();
    let ([x1, x2], [y1, y2], unit) = match &metadata.density {
        Some(density) => (dots(density.across), dots(density.down), 1),
        None => ([0, 1], [0, 1], 0),
    };
    add(0xE0, &[b"JFIF\0\x01\x01", &[unit, x1, x2, y1, y2, 0, 0]]);
    if let Some(exif) = &metadata.exif {
        let short = short(exif);
        add(0xE1, &[EXIF, short.as_deref().unwrap_or(exif)]);
    }
    if let Some(xmp) = &metadata.xmp {
        let length = xmp_length(xmp, LONGEST - XMP.len());
        add(0xE1, &[XMP, &xmp[..length]]);
    }
    if let Some(iptc) = &metadata.iptc
        && let Ok(length) = u32::try_from(iptc.len())
    {
        let head = [&b"8BIM\x04\x04\0\0"[..], &length.to_be_bytes()].concat();
        let end: &[u8] = if iptc.len().is_multiple_of(2) {
            b""
        } else {
            b"\0"
        };
        add(0xED, &[PHOTOSHOP, &head, iptc, end]);
    }
    if let Some(profile) = &metadata.profile {
        let parts = profile.chunks(LONGEST - PROFILE.len() - 2);
        let count = u8::try_from(parts.len()).ok()?;
        for (number, part) in (1..=count).zip(parts) {
            add(0xE2, &[PROFILE, &[number, count], part]);
        }
    }
    for comment in &metadata.comments {
        add(0xFE, &[comment]);
    }
    let mut rest = file.strip_prefix(b"\xFF\xD8")?;
    while let [0xFF, 0xE0..=0xEF | 0xFE, high, low, ..] = *rest {
        rest = rest.get(2 + usize::from(u16::from_be_bytes([high, low]))..)?;
    }
    result.write_all(rest).ok()?;
    Some(result)
}

/// EXIF data that comes from another format may be longer than a segment. The notes of the
/// camera are the only long part.
fn short(exif: &[u8]) -> Option<Vec<u8>> {
    if exif.len() <= LONGEST - EXIF.len() {
        return None;
    }
    let mut facts = exif::Tiff::read(exif)?.facts()?;
    facts.without_maker_note();
    facts.alone()
}
