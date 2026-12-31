//! Ogg with Vorbis, Opus, FLAC, Speex or Theora.

use super::about::{About, Audio, Video};
use super::flac;
use super::reading::{Contents, big, end, last_place, little, part};

/// Comments may contain a cover that is written as text.
const LONGEST_COMMENTS: usize = 16 << 20;
const MOST_PAGES: usize = 4096;
/// The longest page has 65,307 bytes.
const TAIL: u64 = 256 << 10;

struct Page {
    /// It continues a packet of the page before.
    continued: bool,
    /// Position in the sound at the end of the page.
    time: u64,
    stream: u32,
    lengths: Vec<u8>,
    start: u64,
    end: u64,
}

/// A stream whose comments are still to come.
struct Stream {
    number: u32,
    kind: Kind,
    /// Of the second packet, which holds the comments.
    packet: Vec<u8>,
    done: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Vorbis,
    Opus,
    Flac,
    Speex,
    Theora,
}

fn page(file: &mut impl Contents, at: u64) -> Option<Page> {
    let head = part(file, at, 27, 27)?;
    if !head.starts_with(b"OggS\0") {
        return None;
    }
    let lengths = part(file, at + 27, head[26].into(), 255)?;
    let start = at + 27 + lengths.len() as u64;
    let length: u64 = lengths.iter().map(|&length| u64::from(length)).sum();
    Some(Page {
        continued: head[5] & 1 != 0,
        time: little(&head, 6)?,
        stream: little(&head, 14)?,
        lengths,
        start,
        end: start + length,
    })
}

pub fn read(file: &mut impl Contents, length: u64) -> Option<About> {
    let mut about = About::default();
    let mut streams: Vec<Stream> = Vec::new();
    let mut at = 0;
    // Of the sound: its number, samples in a second and samples that are not played.
    let mut sound = None;
    for _ in 0..MOST_PAGES {
        let Some(page) = page(file, at) else {
            break;
        };
        at = page.end;
        let data = part(file, page.start, page.end - page.start, 256 * 255)?;
        if let Some(stream) = streams.iter_mut().find(|s| s.number == page.stream) {
            follow(stream, &page, &data, &mut about);
        } else if streams.len() < 16 {
            let Some(kind) = first(&data, &mut about, page.stream, &mut sound) else {
                continue;
            };
            streams.push(Stream {
                number: page.stream,
                kind,
                packet: Vec::new(),
                done: kind == Kind::Speex,
            });
            continue;
        }
        // All first packets come before the second one of any stream.
        if streams.iter().all(|stream| stream.done) {
            break;
        }
    }
    if let Some((number, rate, before)) = sound
        && let Some(samples) = last_time(file, length, number)
    {
        about.duration_ms = samples.saturating_sub(before) as f64 * 1000.0 / rate;
    }
    (!streams.is_empty()).then_some(about)
}

/// What the first packet of a stream says.
fn first(
    data: &[u8],
    about: &mut About,
    number: u32,
    sound: &mut Option<(u32, f64, u64)>,
) -> Option<Kind> {
    let audio = |codec, sample_rate, channels| Audio {
        codec: Some(codec),
        sample_rate,
        channels,
    };
    let (kind, audio, before) = if data.starts_with(b"\x01vorbis") {
        let rate = little(data, 12)?;
        let channels = (*data.get(11)?).into();
        (Kind::Vorbis, audio("Vorbis", rate, channels), 0)
    } else if data.starts_with(b"OpusHead") {
        let channels = (*data.get(9)?).into();
        let before = little::<u16>(data, 10)?.into();
        (Kind::Opus, audio("Opus", 48_000, channels), before)
    } else if data.starts_with(b"\x7FFLAC") {
        let mut own = About::default();
        flac::stream(data.get(17..)?, &mut own)?;
        (Kind::Flac, own.audio?, 0)
    } else if data.starts_with(b"Speex   ") {
        let audio = audio("Speex", little(data, 36)?, little(data, 48)?);
        (Kind::Speex, audio, 0)
    } else if data.starts_with(b"\x80theora") {
        let three = |at| Some(big::<u32>(data, at)? >> 8);
        if about.video.is_none() {
            about.video = Some(Video {
                codec: Some("Theora"),
                width: three(14)?,
                height: three(17)?,
                frames_per_second: f64::from(big::<u32>(data, 22)?)
                    / f64::from(big::<u32>(data, 26)?),
            });
        }
        return Some(Kind::Theora);
    } else {
        return None;
    };
    if about.audio.is_none() && audio.sample_rate > 0 {
        *sound = Some((number, audio.sample_rate.into(), before));
        about.audio = Some(audio);
    }
    Some(kind)
}

/// Collects the second packet, which may cover many pages.
fn follow(stream: &mut Stream, page: &Page, data: &[u8], about: &mut About) {
    if stream.done {
        return;
    }
    if !page.continued {
        stream.packet.clear();
    }
    let mut length = 0;
    let mut finished = false;
    for &part in &page.lengths {
        length += usize::from(part);
        // A shorter part is the last one of its packet.
        if part < 255 {
            finished = true;
            break;
        }
    }
    stream.packet.extend(&data[..length.min(data.len())]);
    if finished || stream.packet.len() > LONGEST_COMMENTS {
        stream.done = true;
        let mark = match stream.kind {
            Kind::Vorbis | Kind::Theora => 7,
            Kind::Opus => 8,
            Kind::Flac => 4,
            Kind::Speex => 0,
        };
        flac::comments(stream.packet.get(mark..).unwrap_or_default(), about);
        stream.packet = Vec::new();
    }
}

/// The position at the end of a stream.
fn last_time(file: &mut impl Contents, length: u64, stream: u32) -> Option<u64> {
    let (start, tail) = end(file, length, TAIL)?;
    let mut data = tail.as_slice();
    for _ in 0..256 {
        let at = last_place(data, b"OggS")?;
        data = &data[..at];
        let page = page(file, start + at as u64);
        // All bits mean that no packet ends on the page.
        if let Some(page) = page
            && page.stream == stream
            && page.time != u64::MAX
        {
            return Some(page.time);
        }
    }
    None
}
