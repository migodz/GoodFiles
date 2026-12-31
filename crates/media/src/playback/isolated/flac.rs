//! FLAC, and the way of naming title and artist that it shares with Ogg.

use super::about::{About, Audio, Cover, Tag};
use super::reading::{Contents, big, little, part};

/// Text and, in Ogg, a picture that is written as text.
const LONGEST_COMMENTS: u64 = 16 << 20;
const MOST_COMMENTS: usize = 4096;

/// The mark `fLaC` begins at `start`.
pub fn read(file: &mut impl Contents, start: u64) -> Option<About> {
    let mut about = About::default();
    let mut at = start + 4;
    for _ in 0..256 {
        let Some(head) = part(file, at, 4, 4) else {
            break;
        };
        let length = u64::from(big::<u32>(&head, 0)? & 0xFF_FFFF);
        let start = at + 4;
        match head[0] & 0x7F {
            0 => stream(&part(file, start, length, 256)?, &mut about)?,
            4 => {
                if let Some(data) = part(file, start, length, LONGEST_COMMENTS) {
                    comments(&data, &mut about);
                }
            }
            6 if about.cover.is_none() => {
                about.cover =
                    picture(file, start, length).map(|(start, length)| Cover::At { start, length });
            }
            _ => {}
        }
        if head[0] & 0x80 != 0 {
            break;
        }
        at = start + length;
    }
    about.audio.is_some().then_some(about)
}

/// What the first block says about the sound.
pub fn stream(data: &[u8], about: &mut About) -> Option<()> {
    let packed: u64 = big(data, 10)?;
    let sample_rate = (packed >> 44) as u32;
    let samples = packed & 0xF_FFFF_FFFF;
    if sample_rate == 0 {
        return None;
    }
    about.audio = Some(Audio {
        codec: Some("FLAC"),
        sample_rate,
        channels: (packed >> 41 & 7) as u32 + 1,
    });
    about.duration_ms = samples as f64 * 1000.0 / f64::from(sample_rate);
    Some(())
}

/// Where the contents of a picture are, after its type and descriptions.
fn picture(file: &mut impl Contents, start: u64, length: u64) -> Option<(u64, u64)> {
    let mut at = start.checked_add(4)?;
    for _ in 0..2 {
        at = at.checked_add(4 + u64::from(big::<u32>(&part(file, at, 4, 4)?, 0)?))?;
    }
    // Size and colors.
    at += 16;
    let own = u64::from(big::<u32>(&part(file, at, 4, 4)?, 0)?);
    let left = (start + length).checked_sub(at + 4)?;
    (own > 0 && own <= left).then_some((at + 4, own))
}

/// Lines such as `ARTIST=...`; the same name may come again.
pub fn comments(data: &[u8], about: &mut About) -> Option<()> {
    let mut at = 4 + little::<u32>(data, 0)? as usize;
    let count = little::<u32>(data, at)? as usize;
    at += 4;
    let mut artists = Vec::new();
    for _ in 0..count.min(MOST_COMMENTS) {
        let Some(length) = little::<u32>(data, at) else {
            break;
        };
        let line = data.get(at + 4..).unwrap_or_default();
        let line = &line[..line.len().min(length as usize)];
        at = at.saturating_add(4 + length as usize);
        let Some(middle) = line.iter().position(|&byte| byte == b'=') else {
            continue;
        };
        let (name, value) = (&line[..middle], &line[middle + 1..]);
        let name = name.to_ascii_uppercase();
        if name == b"METADATA_BLOCK_PICTURE" && about.cover.is_none() {
            about.cover = from_base64(value).and_then(|block| {
                let length = block.len() as u64;
                let mut file = std::io::Cursor::new(block);
                let (start, length) = picture(&mut file, 0, length)?;
                part(&mut file, start, length, LONGEST_COMMENTS).map(Cover::Bytes)
            });
            continue;
        }
        let value = String::from_utf8_lossy(&value[..value.len().min(4096)]);
        let tag = match name.as_slice() {
            b"TITLE" => Tag::Title,
            b"ARTIST" => {
                artists.push(value.into_owned());
                continue;
            }
            b"ALBUM" => Tag::Album,
            b"GENRE" => Tag::Genre,
            b"TRACKNUMBER" => Tag::Track,
            b"DATE" | b"YEAR" => Tag::Year,
            _ => continue,
        };
        about.tags.set(tag, &value);
    }
    about
        .tags
        .set_all(Tag::Artist, artists.iter().map(String::as_str));
    Some(())
}

fn from_base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut found = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0);
    for &byte in text {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            byte if byte.is_ascii_whitespace() => continue,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            found.push((bits >> count) as u8);
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_may_be_written_as_text() {
        assert_eq!(from_base64(b"R29v\nZA==").unwrap(), b"Good");
        assert_eq!(from_base64(b"R29*"), None);
    }

    #[test]
    fn several_artists_are_shown_together() {
        let mut data = vec![0, 0, 0, 0, 4, 0, 0, 0];
        for line in ["ARTIST=One", "title=Song", "Artist=Two", "ARTIST=One"] {
            data.extend((line.len() as u32).to_le_bytes());
            data.extend(line.as_bytes());
        }
        let mut about = About::default();
        comments(&data, &mut about).unwrap();
        assert_eq!(about.tags.artist.as_deref(), Some("One; Two"));
        assert_eq!(about.tags.title.as_deref(), Some("Song"));
    }
}
