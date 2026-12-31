//! WAV and AVI: chunks with a name, a length and contents.

use super::about::{About, Audio, OldTexts, Tag, Video};
use super::id3;
use super::reading::{Contents, MOST_PARTS, little, part};
use crate::playback::contents::Container;

#[derive(Clone, Copy)]
struct Chunk {
    name: [u8; 4],
    start: u64,
    /// As it is written, which may be more than there is.
    length: u64,
    end: u64,
}

const LONGEST: u64 = 64 << 10;

fn chunks(file: &mut impl Contents, start: u64, limit: u64) -> Vec<Chunk> {
    let mut all = Vec::new();
    let mut at = start;
    while all.len() < MOST_PARTS
        && at + 8 <= limit
        && let Some(head) = part(file, at, 8, 8)
        && let (Some(&name), Some(length)) = (head.first_chunk(), little::<u32>(&head, 4))
    {
        let length = u64::from(length);
        all.push(Chunk {
            name,
            start: at + 8,
            length,
            end: (at + 8 + length).min(limit),
        });
        // Every chunk begins at an even place.
        at += 8 + length + length % 2;
    }
    all
}

fn contents(file: &mut impl Contents, chunk: Chunk) -> Option<Vec<u8>> {
    part(file, chunk.start, chunk.end - chunk.start, LONGEST)
}

/// The name that a list has besides `LIST`.
fn list(file: &mut impl Contents, chunk: Chunk) -> Option<[u8; 4]> {
    if chunk.name != *b"LIST" {
        return None;
    }
    part(file, chunk.start, 4, 4)?.first_chunk().copied()
}

pub fn read(container: Container, file: &mut impl Contents, length: u64) -> Option<About> {
    let mut about = About::default();
    let all = chunks(file, 12, length);
    for &chunk in &all {
        match list(file, chunk) {
            Some(name) if name == *b"INFO" => {
                info(file, chunk, &mut about);
            }
            Some(name) if name == *b"hdrl" => {
                for chunk in chunks(file, chunk.start + 4, chunk.end) {
                    if list(file, chunk) == Some(*b"strl") {
                        stream(file, chunk, &mut about);
                    }
                }
            }
            _ => {}
        }
        if matches!(&chunk.name, b"id3 " | b"ID3 ") {
            id3::read(file, chunk.start, &mut about);
        }
    }
    if container == Container::Wave {
        sound(file, &all, &mut about)?;
    }
    Some(about)
}

fn sound(file: &mut impl Contents, all: &[Chunk], about: &mut About) -> Option<()> {
    let find = |name: &[u8; 4]| all.iter().find(|chunk| chunk.name == *name).copied();
    let format = contents(file, find(b"fmt ")?)?;
    about.audio = Some(audio(&format)?);
    let rate = f64::from(little::<u32>(&format, 8)?);
    let data = find(b"data")?;
    let long = find(b"ds64").and_then(|chunk| contents(file, chunk));
    let length = match long.and_then(|sizes| little::<u64>(&sizes, 8)) {
        Some(length) if data.length == u64::from(u32::MAX) => length,
        // A recording that was not finished.
        _ => data.end - data.start,
    };
    about.duration_ms = length as f64 * 1000.0 / rate;
    // Exact where the number of bytes in a second is not.
    if let Some(samples) = find(b"fact")
        .and_then(|chunk| contents(file, chunk))
        .and_then(|fact| little::<u32>(&fact, 0))
        && samples > 0
        && about.audio.as_ref()?.codec != Some("PCM")
    {
        let rate = f64::from(little::<u32>(&format, 4)?);
        about.duration_ms = f64::from(samples) * 1000.0 / rate;
    }
    about.bit_rate = length as f64 * 8000.0 / about.duration_ms;
    Some(())
}

/// A structure that AVI uses as well.
fn audio(format: &[u8]) -> Option<Audio> {
    let mut codec: u16 = little(format, 0)?;
    if codec == 0xFFFE {
        codec = little(format, 24)?;
    }
    Some(Audio {
        codec: audio_codec(codec),
        sample_rate: little(format, 4)?,
        channels: little::<u16>(format, 2)?.into(),
    })
}

pub fn audio_codec(number: u16) -> Option<&'static str> {
    Some(match number {
        1 | 3 => "PCM",
        2 | 0x11 => "ADPCM",
        6 => "A-law",
        7 => "µ-law",
        0x50 => "MP2",
        0x55 => "MP3",
        0xFF | 0x1610 => "AAC",
        0x160 | 0x161 => "WMA",
        0x162 => "WMA Pro",
        0x163 => "WMA Lossless",
        0x2000 => "AC-3",
        0x2001 => "DTS",
        0xF1AC => "FLAC",
        0x674F..=0x6751 => "Vorbis",
        _ => return None,
    })
}

pub fn video_codec(name: [u8; 4]) -> Option<&'static str> {
    Some(match &name.map(|byte| byte.to_ascii_uppercase()) {
        b"H264" | b"X264" | b"AVC1" | b"DAVC" | b"VSSH" => "H.264",
        b"HEVC" | b"H265" | b"X265" | b"HVC1" => "H.265",
        b"XVID" | b"DIVX" | b"DX50" | b"FMP4" | b"MP4V" | b"M4S2" | b"MP4S" => "MPEG-4",
        b"DIV3" | b"DIV4" | b"MP43" | b"MP42" => "MPEG-4",
        b"MJPG" => "Motion JPEG",
        b"MPG1" => "MPEG-1",
        b"MPG2" | b"MPEG" => "MPEG-2",
        b"WMV1" | b"WMV2" | b"WMV3" | b"WMVA" => "WMV",
        b"WVC1" => "VC-1",
        b"VP80" => "VP8",
        b"VP90" => "VP9",
        b"AV01" => "AV1",
        b"H263" => "H.263",
        b"DVSD" | b"DVHD" | b"DVSL" | b"DVCP" => "DV",
        _ => return None,
    })
}

fn stream(file: &mut impl Contents, list: Chunk, about: &mut About) -> Option<()> {
    let all = chunks(file, list.start + 4, list.end);
    let find = |name: &[u8; 4]| all.iter().find(|chunk| chunk.name == *name).copied();
    let head = contents(file, find(b"strh")?)?;
    let format = contents(file, find(b"strf")?)?;
    let number = |at| little::<u32>(&head, at).map(f64::from);
    let (scale, rate, length) = (number(20)?, number(24)?, number(32)?);
    let duration = length * scale / rate * 1000.0;
    if duration.is_finite() {
        about.duration_ms = about.duration_ms.max(duration);
    }
    match head.first_chunk()? {
        b"vids" if about.video.is_none() => {
            let inside = *format.get(16..)?.first_chunk()?;
            let named = *head.get(4..)?.first_chunk()?;
            about.video = Some(Video {
                codec: video_codec(inside).or_else(|| video_codec(named)),
                width: little::<i32>(&format, 4)?.unsigned_abs(),
                // Lines from top to bottom have a negative height.
                height: little::<i32>(&format, 8)?.unsigned_abs(),
                frames_per_second: rate / scale,
            });
        }
        b"auds" if about.audio.is_none() => about.audio = Some(audio(&format)?),
        _ => {}
    }
    Some(())
}

fn info(file: &mut impl Contents, list: Chunk, about: &mut About) {
    let mut old = OldTexts::default();
    for chunk in chunks(file, list.start + 4, list.end) {
        let tag = match &chunk.name {
            b"INAM" => Tag::Title,
            b"IART" => Tag::Artist,
            b"IPRD" => Tag::Album,
            b"IGNR" => Tag::Genre,
            b"ICRD" => Tag::Year,
            b"ITRK" | b"IPRT" => Tag::Track,
            _ => continue,
        };
        if let Some(text) = contents(file, chunk) {
            old.add(tag, &text);
        }
    }
    old.decode_into(&mut about.tags);
}
