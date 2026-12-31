//! MP3, its older relatives, and AAC in a file of its own.

use super::about::{About, Audio};
use super::reading::{Contents, beginning, big, go};
use super::{flac, id3};
use crate::playback::contents::{Adts, Frame};

/// Enough frames to tell the average of those that are not alike.
const SAMPLE: u64 = 64 << 10;

pub fn read(file: &mut impl Contents, length: u64) -> Option<About> {
    let mut about = About::default();
    let mut start = 0;
    // Programs that do not know a tag write another one before it.
    for _ in 0..8 {
        let end = id3::read(file, start, &mut about);
        if end == start {
            break;
        }
        start = end;
    }
    go(file, start)?;
    let data = beginning(file, SAMPLE)?;
    if data.starts_with(b"fLaC") {
        return Some(flac::read(file, start)?.or(about));
    }
    let left = length.saturating_sub(start);
    if let Some((0, first)) = Adts::first(&data) {
        aac(&data, first, left, &mut about);
    } else {
        let (at, first) = Frame::first(&data)?;
        sound(
            &data[at..],
            first,
            left.saturating_sub(at as u64),
            &mut about,
        );
    }
    if about.tags.title.is_none() || about.tags.artist.is_none() {
        id3::read_old(file, length, &mut about.tags);
    }
    Some(about)
}

fn sound(data: &[u8], first: Frame, left: u64, about: &mut About) {
    about.audio = Some(Audio {
        codec: Some(match first.layer {
            1 => "MP1",
            2 => "MP2",
            _ => "MP3",
        }),
        sample_rate: first.sample_rate,
        channels: first.channels,
    });
    let rate = f64::from(first.sample_rate);
    if let Some((samples, bytes)) = counted(data, first) {
        about.duration_ms = samples / rate * 1000.0;
        about.bit_rate = bytes.unwrap_or(left as f64) * 8.0 * rate / samples;
        return;
    }
    // Without a count: as many frames as the rest has room for, if it goes on like this.
    let (mut at, mut samples) = (0, 0.0);
    while let Some(frame) = data.get(at..).and_then(Frame::read) {
        at += frame.length;
        samples += f64::from(frame.samples);
    }
    about.bit_rate = at as f64 * 8.0 * rate / samples;
    about.duration_ms = left as f64 * 8000.0 / about.bit_rate;
}

/// Number of samples and bytes, which most programs write into a first frame without sound.
fn counted(data: &[u8], first: Frame) -> Option<(f64, Option<f64>)> {
    let side = match (first.version, first.channels) {
        (1, 2) => 32,
        (1, _) | (_, 2) => 17,
        _ => 9,
    };
    let (frames, bytes, without) = if data.get(36..40) == Some(b"VBRI") {
        (big::<u32>(data, 50)?, big::<u32>(data, 46), 0)
    } else {
        let info = data.get(4 + side..)?;
        if !info.starts_with(b"Xing") && !info.starts_with(b"Info") {
            return None;
        }
        let flags: u32 = big(info, 4)?;
        if flags & 1 == 0 {
            return None;
        }
        let bytes = if flags & 2 != 0 { big(info, 12) } else { None };
        // Silence that the encoder added at both ends, when all parts before it are there.
        let silence = match flags & 15 {
            15 if info.get(120).is_some_and(u8::is_ascii_uppercase) => {
                let both = big::<u32>(info, 140)? & 0xFF_FFFF;
                (both >> 12) + (both & 0xFFF)
            }
            _ => 0,
        };
        (big(info, 8)?, bytes, silence)
    };
    let samples = f64::from(frames) * f64::from(first.samples);
    let samples = if f64::from(without) < samples / 2.0 {
        samples - f64::from(without)
    } else {
        samples
    };
    let bytes = bytes.filter(|&bytes| bytes > 0).map(f64::from);
    (frames > 0).then_some((samples, bytes))
}

fn aac(data: &[u8], first: Adts, left: u64, about: &mut About) {
    let (mut at, mut frames) = (0, 0.0);
    while let Some(frame) = data.get(at..).and_then(Adts::read) {
        at += frame.length;
        frames += 1.0;
    }
    let seconds = frames * 1024.0 / f64::from(first.sample_rate);
    about.duration_ms = left as f64 / at as f64 * seconds * 1000.0;
    about.audio = Some(Audio {
        codec: Some("AAC"),
        sample_rate: first.sample_rate,
        channels: first.channels,
    });
}
