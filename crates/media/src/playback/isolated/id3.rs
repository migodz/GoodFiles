//! The tags of MP3: ID3v2 before the sound, ID3v1 after it.

use super::about::{About, Cover, OldTexts, Tag, Tags, genre_of};
use super::reading::{Contents, MOST_PARTS, big, end, part};
use crate::text::plain::decode;
use encoding_rs::{UTF_16BE, UTF_16LE};
use std::io::Cursor;

/// A tag whose bytes were changed as a whole has to be read as a whole.
const LONGEST_TAG: u64 = 16 << 20;
const LONGEST_TEXT: u64 = 64 << 10;

/// Reads the tag that begins here, if there is one, and returns where it ends.
pub fn read(file: &mut impl Contents, start: u64, about: &mut About) -> u64 {
    read_tag(file, start, about).unwrap_or(start)
}

fn read_tag(file: &mut impl Contents, start: u64, about: &mut About) -> Option<u64> {
    let head = part(file, start, 10, 10)?;
    let [b'I', b'D', b'3', version, _, flags, ..] = head[..] else {
        return None;
    };
    let first = start + 10;
    let end = first + u64::from(seven_bits(&head, 6)?);
    let mut old = OldTexts::default();
    if flags & 0x80 != 0 && version < 4 {
        let mut plain = Cursor::new(restored(part(file, first, end - first, LONGEST_TAG)?));
        let length = plain.get_ref().len() as u64;
        let before = about.cover.take();
        frames(&mut plain, 0..length, (version, flags), about, &mut old);
        if let Some(Cover::At { start, length }) = about.cover {
            about.cover = part(&mut plain, start, length, LONGEST_TAG).map(Cover::Bytes);
        }
        about.cover = before.or(about.cover.take());
    } else {
        frames(file, first..end, (version, flags), about, &mut old);
    }
    old.decode_into(&mut about.tags);
    // A copy of the header may follow.
    Some(end + if flags & 0x10 != 0 { 10 } else { 0 })
}

/// Four bytes, of which the highest bit is not used.
fn seven_bits(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at + 4)?;
    Some(
        bytes
            .iter()
            .fold(0, |all, &b| all << 7 | u32::from(b & 0x7F)),
    )
}

/// A zero was put after every 255, so that no player takes the tag for sound.
fn restored(mut data: Vec<u8>) -> Vec<u8> {
    let mut before = 0;
    data.retain(|&byte| {
        let keep = !(before == 0xFF && byte == 0);
        before = byte;
        keep
    });
    data
}

fn frames(
    file: &mut impl Contents,
    range: std::ops::Range<u64>,
    (version, flags): (u8, u8),
    about: &mut About,
    old: &mut OldTexts,
) -> Option<()> {
    let mut at = range.start;
    if flags & 0x40 != 0 && version > 2 {
        let head = part(file, at, 4, 4)?;
        // The later version counts these four bytes.
        at += match version {
            3 => u64::from(big::<u32>(&head, 0)?) + 4,
            _ => seven_bits(&head, 0)?.into(),
        };
    }
    let mut front = false;
    for _ in 0..MOST_PARTS {
        let header = if version == 2 { 6 } else { 10 };
        if at + header >= range.end {
            break;
        }
        let head = part(file, at, header, 10)?;
        if !head[0].is_ascii_uppercase() {
            break;
        }
        let length = match version {
            2 => big::<u32>(&head, 2)? & 0xFF_FFFF,
            3 => big(&head, 4)?,
            _ => {
                // Some programs write the length as in the version before.
                let (right, wrong) = (seven_bits(&head, 4)?, big::<u32>(&head, 4)?);
                let fits = |length: u32| {
                    let next = at + header + u64::from(length);
                    next >= range.end
                        || part(file, next, 1, 1)
                            .is_some_and(|next| next[0] == 0 || next[0].is_ascii_uppercase())
                };
                let mut fits = fits;
                if right != wrong && !fits(right) && fits(wrong) {
                    wrong
                } else {
                    right
                }
            }
        };
        let mut start = at + header;
        let end = (start + u64::from(length)).min(range.end);
        at = start + u64::from(length);
        let details = head.get(9).copied().unwrap_or(0);
        let mut changed = false;
        match version {
            // Compressed or encrypted.
            3 if details & 0xC0 != 0 => continue,
            3 if details & 0x20 != 0 => start += 1,
            4 if details & 0x0C != 0 => continue,
            4 => {
                changed = details & 2 != 0;
                start += u64::from(details >> 6 & 1) + u64::from(details & 1) * 4;
            }
            _ => {}
        }
        if start >= end {
            continue;
        }
        let name = &head[..if version == 2 { 3 } else { 4 }];
        if matches!(name, b"APIC" | b"PIC") {
            if let Some((picture, is_front)) = picture(file, start, end, version, changed)
                && (about.cover.is_none() || is_front && !front)
            {
                (about.cover, front) = (Some(picture), is_front);
            }
            continue;
        }
        let tag = match name {
            b"TIT2" | b"TT2" => Tag::Title,
            b"TPE1" | b"TP1" => Tag::Artist,
            b"TALB" | b"TAL" => Tag::Album,
            b"TCON" | b"TCO" => Tag::Genre,
            b"TRCK" | b"TRK" => Tag::Track,
            b"TYER" | b"TYE" | b"TDRC" | b"TDRL" => Tag::Year,
            _ => continue,
        };
        let Some(text) = part(file, start, end - start, LONGEST_TEXT) else {
            continue;
        };
        let text = if changed { restored(text) } else { text };
        words(tag, &text, &mut about.tags, old);
    }
    Some(())
}

/// The first byte names the encoding. The oldest one is meant to be Latin, but programs wrote
/// what the computer used.
fn words(tag: Tag, text: &[u8], tags: &mut Tags, old: &mut OldTexts) -> Option<()> {
    let (&encoding, text) = text.split_first()?;
    let text = match encoding {
        1 => decode(text, Some(UTF_16LE)),
        2 => decode(text, Some(UTF_16BE)),
        3 => String::from_utf8_lossy(text).into_owned(),
        _ => {
            old.add(tag, text);
            return None;
        }
    };
    let values = text
        .split('\0')
        .map(|part| part.trim_start_matches('\u{FEFF}'));
    let values: Vec<_> = values
        .filter(|part| !part.is_empty())
        .map(Into::into)
        .collect();
    tags.set_all(tag, &values);
    Some(())
}

/// Also tells whether the picture is the front of the album.
fn picture(
    file: &mut impl Contents,
    start: u64,
    end: u64,
    version: u8,
    changed: bool,
) -> Option<(Cover, bool)> {
    let head = part(file, start, (end - start).min(1024), 1024)?;
    let zero = |from: usize| Some(from + head.get(from..)?.iter().position(|&byte| byte == 0)?);
    let kind = if version == 2 { 4 } else { zero(1)? + 1 };
    let front = *head.get(kind)? == 3;
    let description = kind + 1;
    let data = if matches!(head[0], 1 | 2) {
        let (pairs, _) = head.get(description..)?.as_chunks::<2>();
        description + pairs.iter().position(|pair| *pair == [0, 0])? * 2 + 2
    } else {
        zero(description)? + 1
    };
    let (start, length) = (start + data as u64, (end - start).checked_sub(data as u64)?);
    let cover = if changed {
        Cover::Bytes(restored(part(file, start, length, LONGEST_TAG)?))
    } else {
        Cover::At { start, length }
    };
    Some((cover, front))
}

/// The tag of 128 bytes at the end.
pub fn read_old(file: &mut impl Contents, length: u64, tags: &mut Tags) -> Option<()> {
    let (_, tail) = end(file, length, 128)?;
    let tail = tail.strip_prefix(b"TAG").filter(|tail| tail.len() == 125)?;
    let mut old = OldTexts::default();
    for (tag, range) in [
        (Tag::Title, 0..30),
        (Tag::Artist, 30..60),
        (Tag::Album, 60..90),
        (Tag::Year, 90..94),
    ] {
        old.add(tag, &tail[range]);
    }
    old.decode_into(tags);
    // Later the end of the comment was given to the number of the track.
    if tail[122] == 0 {
        tags.set(Tag::Track, &tail[123].to_string());
    }
    tags.set(Tag::Genre, genre_of(tail[124].into())?);
    Some(())
}
