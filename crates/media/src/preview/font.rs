//! Name and weights of a font.

use crate::source::{Source, whole};
use crate::text::Stop;
use brotli_decompressor::Decompressor;
use flate2::read::ZlibDecoder;
use gf_contracts::ErrorCode;
use gf_contracts::media::Preview;
use skrifa::raw::types::Tag;
use skrifa::raw::{FileRef, FontRef, TopLevelTable, tables};
use skrifa::string::StringId;
use skrifa::{MetadataProvider, attribute::Style};
use std::io::Read;

/// The largest fonts for Chinese have about 50 MB.
const LARGEST_FILE: u64 = 256 << 20;
/// Once unpacked. The tables that are read are small.
const LARGEST_TABLES: u64 = 256 << 20;

/// Whether the file begins like a font.
pub fn is_font(head: &[u8]) -> bool {
    const MARKS: [&[u8]; 6] = [&[0, 1, 0, 0], b"OTTO", b"true", b"ttcf", b"wOFF", b"wOF2"];
    MARKS.iter().any(|mark| head.starts_with(mark))
}

/// The address is left empty; the application knows it.
pub fn read(file: &mut Source) -> Result<Preview, Stop> {
    let mut bytes = whole(file, LARGEST_FILE)??;
    if bytes.starts_with(b"wOFF") {
        bytes = unpack(&bytes).ok_or(ErrorCode::Corrupt)?;
    } else if bytes.starts_with(b"wOF2") {
        bytes = unpack2(&bytes).ok_or(ErrorCode::Corrupt)?;
    }
    let font = match FileRef::new(&bytes).map_err(|_| ErrorCode::Corrupt)? {
        FileRef::Font(font) => font,
        // The browser shows the first one as well.
        FileRef::Collection(fonts) => fonts.get(0).map_err(|_| ErrorCode::Corrupt)?,
    };
    describe(&font).ok_or_else(|| ErrorCode::Corrupt.into())
}

fn describe(font: &FontRef) -> Option<Preview> {
    let name = |ids: [StringId; 2]| {
        let mut names = ids.into_iter().filter_map(|id| {
            let name = font.localized_strings(id).english_or_first()?;
            Some(name.chars().take(200).collect::<String>())
        });
        names.find(|name| !name.trim().is_empty())
    };
    // The names for programs that know more than four styles come first.
    let family = name([StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME])?;
    let style = name([
        StringId::TYPOGRAPHIC_SUBFAMILY_NAME,
        StringId::SUBFAMILY_NAME,
    ]);
    let attributes = font.attributes();
    let style = style.unwrap_or_else(|| match attributes.style {
        Style::Normal => "Regular".to_owned(),
        _ => "Italic".to_owned(),
    });
    let round = |weight: f32| weight.clamp(1.0, 1000.0).round() as u16;
    let weights = match font.axes().get_by_tag(Tag::new(b"wght")) {
        Some(axis) => vec![round(axis.min_value()), round(axis.max_value())],
        None => vec![round(attributes.weight.value())],
    };
    Some(Preview::Font {
        url: String::new(),
        family,
        style,
        weights,
    })
}

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(*bytes.get(at..)?.first_chunk()?).into())
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(*bytes.get(at..)?.first_chunk()?) as usize)
}

/// Only these are needed, and none of them is rewritten by the format, as `glyf` is.
fn is_needed(tag: [u8; 4]) -> bool {
    [
        tables::name::Name::TAG,
        tables::os2::Os2::TAG,
        tables::head::Head::TAG,
        tables::fvar::Fvar::TAG,
        tables::post::Post::TAG,
    ]
    .iter()
    .any(|needed| needed.to_be_bytes() == tag)
}

/// WOFF: every table is packed by itself.
fn unpack(bytes: &[u8]) -> Option<Vec<u8>> {
    let count = u16_at(bytes, 12)?;
    let mut tables = Vec::new();
    for index in 0..count {
        let entry = bytes.get(44 + index * 20..)?;
        let tag = *entry.first_chunk()?;
        if !is_needed(tag) {
            continue;
        }
        let (start, packed, length) = (u32_at(entry, 4)?, u32_at(entry, 8)?, u32_at(entry, 12)?);
        let contents = bytes.get(start..start.checked_add(packed)?)?;
        let contents = match packed < length {
            true => {
                let mut table = Vec::new();
                let unpacked = ZlibDecoder::new(contents).take(LARGEST_TABLES);
                unpacked.take(length as u64).read_to_end(&mut table).ok()?;
                table
            }
            false => contents.to_vec(),
        };
        tables.push((tag, contents));
    }
    font_of(&tables)
}

/// WOFF 2: the tables lie one after the other in one Brotli stream.
fn unpack2(bytes: &[u8]) -> Option<Vec<u8>> {
    // Order of `Known Table Tags` in the standard, as far as the needed ones go.
    const KNOWN: [(u8, [u8; 4]); 5] = [
        (1, *b"head"),
        (5, *b"name"),
        (6, *b"OS/2"),
        (7, *b"post"),
        (47, *b"fvar"),
    ];
    const COLLECTION: &[u8] = b"ttcf";
    const TRANSFORMED: [u8; 2] = [10, 11];
    let flavor = bytes.get(4..8)?;
    let count = u16_at(bytes, 12)?;
    let packed = u32_at(bytes, 20)?;
    let mut rest = bytes.get(48..)?;
    let mut wanted = Vec::new();
    let mut place = 0_usize;
    for _ in 0..count {
        let flags = *rest.first()?;
        rest = &rest[1..];
        let known = flags & 0x3F;
        let tag = match known {
            0x3F => {
                let tag = *rest.first_chunk()?;
                rest = &rest[4..];
                Some(tag)
            }
            known => KNOWN
                .iter()
                .find(|(number, _)| *number == known)
                .map(|found| found.1),
        };
        let mut length = variable(&mut rest)?;
        // `glyf` and `loca` are rewritten unless marked, the others only when marked.
        let version = flags >> 6;
        let plain = if TRANSFORMED.contains(&known) { 3 } else { 0 };
        if version != plain {
            length = variable(&mut rest)?;
        }
        if let Some(tag) = tag.filter(|tag| is_needed(*tag) && version == 0) {
            wanted.push((tag, place, length));
        }
        place = place.checked_add(length)?;
    }
    if flavor == COLLECTION {
        // Which tables belong to each font. The first of each kind are those of the first font.
        rest = rest.get(4..)?;
        for _ in 0..short_number(&mut rest)? {
            let tables = short_number(&mut rest)?;
            rest = rest.get(4..)?;
            for _ in 0..tables {
                short_number(&mut rest)?;
            }
        }
        let mut seen = Vec::new();
        wanted.retain(|(tag, ..)| {
            !seen.contains(tag) && {
                seen.push(*tag);
                true
            }
        });
    }
    let start = bytes.len() - rest.len();
    let stream = bytes.get(start..start.checked_add(packed)?)?;
    font_of(&tables_in(stream, &wanted)?)
}

fn tables_in(stream: &[u8], wanted: &[([u8; 4], usize, usize)]) -> Option<Vec<([u8; 4], Vec<u8>)>> {
    let end = wanted
        .iter()
        .map(|(_, start, length)| start.saturating_add(*length))
        .max()?;
    let mut contents = Vec::new();
    let unpacked = Decompressor::new(stream, 64 << 10);
    unpacked
        .take((end as u64).min(LARGEST_TABLES))
        .read_to_end(&mut contents)
        .ok()?;
    let table = |&(tag, start, length): &([u8; 4], usize, usize)| {
        Some((
            tag,
            contents.get(start..start.checked_add(length)?)?.to_vec(),
        ))
    };
    wanted.iter().map(table).collect()
}

/// `UIntBase128`: seven bits in each byte, the highest first.
fn variable(rest: &mut &[u8]) -> Option<usize> {
    let mut value = 0_usize;
    for _ in 0..5 {
        let byte = *rest.first()?;
        *rest = &rest[1..];
        value = value << 7 | usize::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// `255UInt16`: one to three bytes.
fn short_number(rest: &mut &[u8]) -> Option<usize> {
    let (&first, after) = rest.split_first()?;
    let (value, length) = match first {
        253 => (u16_at(after, 0)?, 2),
        254 => (usize::from(*after.first()?) + 506, 1),
        255 => (usize::from(*after.first()?) + 253, 1),
        small => (small.into(), 0),
    };
    *rest = &after[length..];
    Some(value)
}

/// Puts tables together so that the font reader finds them.
fn font_of(tables: &[([u8; 4], Vec<u8>)]) -> Option<Vec<u8>> {
    let mut sorted: Vec<_> = tables.iter().collect();
    sorted.sort_by_key(|(tag, _)| *tag);
    let mut font = vec![0, 1, 0, 0];
    font.extend(u16::try_from(sorted.len()).ok()?.to_be_bytes());
    font.extend([0; 6]);
    let mut place = 12 + sorted.len() * 16;
    for (tag, contents) in &sorted {
        font.extend(tag);
        font.extend([0; 4]);
        font.extend(u32::try_from(place).ok()?.to_be_bytes());
        font.extend(u32::try_from(contents.len()).ok()?.to_be_bytes());
        place += contents.len();
    }
    for (_, contents) in sorted {
        font.extend(contents);
    }
    Some(font)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name_table(records: &[(u16, u16, &str)]) -> Vec<u8> {
        let mut strings = Vec::new();
        let mut table = vec![0, 0];
        table.extend((records.len() as u16).to_be_bytes());
        table.extend((6 + records.len() as u16 * 12).to_be_bytes());
        for (language, id, text) in records {
            let start = strings.len() as u16;
            strings.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
            let length = strings.len() as u16 - start;
            for value in [3, 1, *language, *id, length, start] {
                table.extend(value.to_be_bytes());
            }
        }
        table.extend(strings);
        table
    }

    /// Without glyphs, which are not read.
    fn font(records: &[(u16, u16, &str)], range: Option<(i32, i32)>) -> Vec<([u8; 4], Vec<u8>)> {
        let mut os2 = vec![0; 78];
        os2[4..6].copy_from_slice(&600_u16.to_be_bytes());
        let mut tables = vec![(*b"name", name_table(records)), (*b"OS/2", os2)];
        if let Some((from, to)) = range {
            let head = [1_u16, 0, 16, 2, 1, 20, 0, 8];
            let mut fvar: Vec<u8> = head.into_iter().flat_map(u16::to_be_bytes).collect();
            fvar.extend(b"wght");
            for value in [from, from, to] {
                fvar.extend((value << 16).to_be_bytes());
            }
            fvar.extend([0, 0, 1, 0]);
            tables.push((*b"fvar", fvar));
        }
        tables
    }

    fn described(bytes: &[u8]) -> (String, String, Vec<u16>) {
        let file = FileRef::new(bytes).unwrap();
        let font = file.fonts().next().unwrap().unwrap();
        let Some(Preview::Font {
            family,
            style,
            weights,
            ..
        }) = describe(&font)
        else {
            panic!("no names");
        };
        (family, style, weights)
    }

    const ENGLISH: u16 = 0x409;
    const CHINESE: u16 = 0x804;

    #[test]
    fn the_english_name_of_the_whole_family_is_preferred() {
        let names = [
            (CHINESE, 1, "示例黑体"),
            (ENGLISH, 1, "Example Semibold"),
            (ENGLISH, 2, "Regular"),
            (ENGLISH, 16, "Example"),
            (ENGLISH, 17, "Semibold"),
        ];
        let found = described(&font_of(&font(&names, None)).unwrap());
        assert_eq!(found, ("Example".into(), "Semibold".into(), vec![600]));
        let found = described(&font_of(&font(&names[..1], Some((100, 900)))).unwrap());
        assert_eq!(found, ("示例黑体".into(), "Regular".into(), vec![100, 900]));
    }

    #[test]
    fn web_fonts_are_unpacked() {
        let tables = font(&[(ENGLISH, 1, &"Web ".repeat(50))], None);
        let expected = described(&font_of(&tables).unwrap());

        let mut woff = b"wOFF\0\x01\0\0\0\0\0\0\0\x02".to_vec();
        woff.resize(44, 0);
        let mut contents = Vec::new();
        for (tag, table) in &tables {
            use std::io::Write;
            let level = flate2::Compression::default();
            let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), level);
            packed.write_all(table).unwrap();
            let packed = packed.finish().unwrap();
            woff.extend(tag);
            for value in [84 + contents.len(), packed.len(), table.len(), 0] {
                woff.extend((value as u32).to_be_bytes());
            }
            contents.extend(packed);
        }
        woff.extend(contents);
        assert_eq!(described(&unpack(&woff).unwrap()), expected);

        // One Brotli block that is stored as it is.
        let all: Vec<u8> = tables.iter().flat_map(|(_, table)| table.clone()).collect();
        let head = (all.len() as u32 - 1) << 4 | 1 << 20;
        let mut stream = vec![head as u8, (head >> 8) as u8, (head >> 16) as u8];
        stream.extend(&all);
        stream.push(3);
        let mut woff2 = b"wOF2\0\x01\0\0\0\0\0\0\0\x02".to_vec();
        woff2.resize(20, 0);
        woff2.extend((stream.len() as u32).to_be_bytes());
        woff2.resize(48, 0);
        for (number, (_, table)) in [5, 6].into_iter().zip(&tables) {
            woff2.push(number);
            if table.len() > 127 {
                woff2.push((table.len() >> 7) as u8 | 0x80);
            }
            woff2.push((table.len() & 0x7F) as u8);
        }
        woff2.extend(stream);
        assert_eq!(described(&unpack2(&woff2).unwrap()), expected);

        for length in 0..woff.len() {
            let _ = unpack(&woff[..length]);
        }
        for length in 0..woff2.len() {
            let _ = unpack2(&woff2[..length]);
        }
    }
}
