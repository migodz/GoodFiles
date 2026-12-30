//! MP4, M4A, 3GP and QuickTime. Everything about the contents stands in one part, `moov`, which
//! may lie at the end. Only its small pieces are read, not the tables for every picture.

use super::about::{About, Audio, Cover, Tag, Tags, Video, genre_of};
use super::reading::{Contents, MOST_PARTS, big, end, last_place, part, place};
use crate::playback::contents::RATES;

/// A box, as the format calls it, without its header.
#[derive(Debug, Clone, Copy)]
struct Piece {
    kind: [u8; 4],
    start: u64,
    end: u64,
}

#[derive(Default)]
struct Track {
    id: u32,
    kind: [u8; 4],
    /// Units of its time in a second.
    scale: u32,
    duration: u64,
    samples: u32,
    /// Of one sample, for a file in fragments.
    each: u32,
    video: Video,
    audio: Audio,
    codec: [u8; 4],
}

/// Longer pieces are not read; none that is needed here is.
const LONGEST: u64 = 1 << 20;
/// A fragment is seldom longer.
const TAIL: u64 = 4 << 20;

pub fn read(file: &mut impl Contents, length: u64) -> Option<About> {
    let mut about = About::default();
    let mut fragments = false;
    let mut at = 0;
    let moov = loop {
        let piece = piece(file, at, length)?;
        if piece.kind == *b"moov" {
            break piece;
        }
        at = piece.end;
    };
    let (mut scale, mut duration) = (0, 0);
    let mut tracks = Vec::new();
    for piece in pieces(file, moov.start, moov.end) {
        match &piece.kind {
            b"mvhd" => {
                let data = head(file, piece, 32)?;
                (scale, duration) = scale_and_duration(&data).unwrap_or_default();
            }
            b"trak" if tracks.len() < 64 => tracks.extend(track(file, piece)),
            b"udta" => drop(tags(file, piece, &mut about)),
            b"mvex" => fragments = true,
            _ => {}
        }
    }
    if fragments {
        if let Some(piece) = find(file, moov, &[b"mvex"]) {
            for piece in pieces(file, piece.start, piece.end) {
                match &piece.kind {
                    b"mehd" => {
                        let data = head(file, piece, 12)?;
                        duration = match data.first()? {
                            0 => big::<u32>(&data, 4).map(u64::from),
                            _ => big(&data, 4),
                        }
                        .unwrap_or(0);
                    }
                    b"trex" => {
                        let data = head(file, piece, 24)?;
                        let id: Option<u32> = big(&data, 4);
                        for track in tracks.iter_mut().filter(|track| Some(track.id) == id) {
                            track.each = big(&data, 12).unwrap_or(0);
                        }
                    }
                    _ => {}
                }
            }
        }
        if duration == 0 {
            about.duration_ms = last_fragment(file, length, &mut tracks).unwrap_or(0.0);
        }
    }
    let seconds = |duration: u64, scale: u32| match scale {
        0 => 0.0,
        scale => duration as f64 / f64::from(scale),
    };
    if duration > 0 {
        about.duration_ms = seconds(duration, scale) * 1000.0;
    }
    if about.duration_ms == 0.0 {
        let all = tracks.iter().map(|t| seconds(t.duration, t.scale) * 1000.0);
        about.duration_ms = all.fold(0.0, f64::max);
    }
    for track in tracks {
        match &track.kind {
            // Covers and the pictures of chapters are tracks, too.
            b"vide" if about.video.is_none() && !is_picture(track.codec) => {
                let time = seconds(track.duration, track.scale);
                about.video = Some(Video {
                    codec: video_codec(track.codec),
                    frames_per_second: if track.samples > 1 && time > 0.0 {
                        f64::from(track.samples) / time
                    } else {
                        seconds(track.scale.into(), track.each)
                    },
                    ..track.video
                });
            }
            b"soun" if about.audio.is_none() => about.audio = Some(track.audio),
            _ => {}
        }
    }
    Some(about)
}

fn piece(file: &mut impl Contents, at: u64, limit: u64) -> Option<Piece> {
    if limit.checked_sub(at)? < 8 {
        return None;
    }
    let head = part(file, at, 8, 8)?;
    let short: u32 = big(&head, 0)?;
    let kind = *head[4..].first_chunk()?;
    let (start, length) = match short {
        // Up to the end.
        0 => (at + 8, limit - at),
        1 => (at + 16, big(&part(file, at + 8, 8, 8)?, 0)?),
        length => (at + 8, length.into()),
    };
    // Broken off files are read as far as they go.
    let end = at.checked_add(length)?.min(limit);
    (start <= end && end > at).then_some(Piece { kind, start, end })
}

fn pieces(file: &mut impl Contents, start: u64, end: u64) -> Vec<Piece> {
    let mut all = Vec::new();
    let mut at = start;
    while all.len() < MOST_PARTS
        && let Some(piece) = piece(file, at, end)
    {
        at = piece.end;
        all.push(piece);
    }
    all
}

/// The first piece along a path of names, if it is there.
fn find(file: &mut impl Contents, mut inside: Piece, path: &[&[u8; 4]]) -> Option<Piece> {
    for name in path {
        let all = pieces(file, inside.start, inside.end);
        inside = all.into_iter().find(|piece| piece.kind == **name)?;
    }
    Some(inside)
}

/// The first bytes of a piece.
fn head(file: &mut impl Contents, piece: Piece, most: u64) -> Option<Vec<u8>> {
    part(file, piece.start, (piece.end - piece.start).min(most), most)
}

/// `mvhd` and `mdhd` begin alike.
fn scale_and_duration(data: &[u8]) -> Option<(u32, u64)> {
    let (scale, duration) = match data.first()? {
        0 => (big(data, 12)?, big::<u32>(data, 16)?.into()),
        _ => (big(data, 20)?, big(data, 24)?),
    };
    // All bits stand for "unknown".
    let unknown = duration == u64::from(u32::MAX) || duration == u64::MAX;
    Some((scale, if unknown { 0 } else { duration }))
}

fn track(file: &mut impl Contents, trak: Piece) -> Option<Track> {
    let mut track = Track::default();
    let media = find(file, trak, &[b"mdia"])?;
    let mut table = None;
    for piece in pieces(file, media.start, media.end) {
        match &piece.kind {
            b"mdhd" => {
                let data = head(file, piece, 32)?;
                (track.scale, track.duration) = scale_and_duration(&data)?;
            }
            b"hdlr" => track.kind = *head(file, piece, 12)?.get(8..)?.first_chunk()?,
            b"minf" => table = find(file, piece, &[b"stbl"]),
            _ => {}
        }
    }
    let table = table?;
    for piece in pieces(file, table.start, table.end) {
        match &piece.kind {
            b"stsd" => {
                let data = head(file, piece, 16 << 10)?;
                description(data.get(8..)?, &mut track);
            }
            b"stsz" | b"stz2" => track.samples = big(&head(file, piece, 12)?, 8).unwrap_or(0),
            _ => {}
        }
    }
    let shown = find(file, trak, &[b"tkhd"])?;
    let shown = head(file, shown, 96)?;
    let (id, rest) = if shown.first() == Some(&0) {
        (12, 40)
    } else {
        (20, 52)
    };
    track.id = big(&shown, id)?;
    // The size on the screen, for pixels that are not square.
    let whole = |at| big::<u32>(&shown, at).map(|number| (number >> 16) + (number >> 15 & 1));
    if let (Some(width @ 1..), Some(height @ 1..)) = (whole(rest + 36), whole(rest + 40)) {
        (track.video.width, track.video.height) = (width, height);
    }
    // A quarter turn has no part of the width in the width.
    let turned = |at| big::<i32>(&shown, at).is_some_and(|number| number != 0);
    if turned(rest + 4) && turned(rest + 12) && !turned(rest) {
        let video = &mut track.video;
        (video.width, video.height) = (video.height, video.width);
    }
    Some(track)
}

/// The first description of the samples.
fn description(entry: &[u8], track: &mut Track) -> Option<()> {
    let length = big::<u32>(entry, 0)? as usize;
    let entry = &entry[..entry.len().min(length)];
    track.codec = *entry.get(4..)?.first_chunk()?;
    match &track.kind {
        b"vide" => {
            track.video.width = big::<u16>(entry, 32)?.into();
            track.video.height = big::<u16>(entry, 34)?.into();
            // The codec of an encrypted track.
            if track.codec == *b"encv" {
                track.codec = original(entry)?;
            }
        }
        b"soun" => {
            let second = big::<u16>(entry, 16)? == 2;
            track.audio.sample_rate = match second {
                true => big::<f64>(entry, 40)? as u32,
                false => big::<u16>(entry, 32)?.into(),
            };
            track.audio.channels = match second {
                true => big(entry, 48)?,
                false => big::<u16>(entry, 24)?.into(),
            };
            if track.codec == *b"enca" {
                track.codec = original(entry)?;
            }
            track.audio.codec = audio_codec(track.codec);
            if let Some(at) = place(entry, b"esds") {
                streams(entry.get(at + 8..)?, &mut track.audio);
            }
        }
        _ => {}
    }
    Some(())
}

fn original(entry: &[u8]) -> Option<[u8; 4]> {
    let at = place(entry, b"frma")?;
    entry.get(at + 4..)?.first_chunk().copied()
}

/// The part that says which of several codecs `mp4a` is, and more about AAC.
fn streams(mut data: &[u8], audio: &mut Audio) -> Option<()> {
    // Every descriptor has a tag and a length of up to four bytes.
    let mut open = |skip: usize| {
        let (&tag, mut rest) = data.split_first()?;
        for _ in 0..4 {
            let (&byte, after) = rest.split_first()?;
            rest = after;
            if byte & 0x80 == 0 {
                break;
            }
        }
        data = rest.get(skip..)?;
        Some((tag, rest))
    };
    let (3, _) = open(3)? else { return None };
    let (4, decoder) = open(13)? else { return None };
    audio.codec = Some(match decoder.first()? {
        0x40 | 0x66..=0x68 => "AAC",
        0x69 | 0x6B => "MP3",
        0xA5 => "AC-3",
        0xA6 => "E-AC-3",
        0xA9 => "DTS",
        0xAD => "Opus",
        0xDD => "Vorbis",
        _ => return None,
    });
    let (5, config) = open(0)? else { return None };
    if audio.codec == Some("AAC") {
        let bits: u16 = big(config, 0)?;
        // The kind of AAC has five bits, then come four and four.
        if bits >> 11 != 31 {
            if let Some(&rate) = RATES.get(usize::from(bits >> 7 & 15)) {
                audio.sample_rate = audio.sample_rate.max(rate);
            }
            match bits >> 3 & 15 {
                0 => {}
                7 => audio.channels = 8,
                channels => audio.channels = channels.into(),
            }
        }
    }
    Some(())
}

fn is_picture(codec: [u8; 4]) -> bool {
    matches!(&codec, b"jpeg" | b"png " | b"tiff")
}

fn video_codec(codec: [u8; 4]) -> Option<&'static str> {
    Some(match &codec {
        b"avc1" | b"avc2" | b"avc3" | b"avc4" | b"dva1" | b"dvav" => "H.264",
        b"hvc1" | b"hev1" | b"hvc2" | b"hev2" | b"dvh1" | b"dvhe" => "H.265",
        b"vvc1" | b"vvi1" => "H.266",
        b"av01" | b"dav1" => "AV1",
        b"vp08" => "VP8",
        b"vp09" => "VP9",
        b"mp4v" => "MPEG-4",
        b"s263" | b"h263" | b"H263" => "H.263",
        b"m2v1" | b"mpg2" => "MPEG-2",
        b"apch" | b"apcn" | b"apcs" | b"apco" | b"ap4h" | b"ap4x" | b"aprn" | b"aprh" => "ProRes",
        b"mjpa" | b"mjpb" | b"mjpg" => "Motion JPEG",
        b"AVdn" | b"AVdh" => "DNxHD",
        _ => return None,
    })
}

fn audio_codec(codec: [u8; 4]) -> Option<&'static str> {
    Some(match &codec {
        b"mp4a" => "AAC",
        b"alac" => "ALAC",
        b"ac-3" => "AC-3",
        b"ec-3" => "E-AC-3",
        b"ac-4" => "AC-4",
        b"Opus" => "Opus",
        b"fLaC" => "FLAC",
        b".mp3" => "MP3",
        b"samr" | b"sawb" => "AMR",
        b"dtsc" | b"dtse" | b"dtsh" | b"dtsl" => "DTS",
        b"mlpa" => "TrueHD",
        b"sowt" | b"twos" | b"lpcm" | b"ipcm" | b"fpcm" | b"in24" | b"in32" | b"fl32" | b"raw " => {
            "PCM"
        }
        _ => return None,
    })
}

/// The time at which the last fragment ends. A file that was recorded in fragments says
/// nowhere how long it is.
fn last_fragment(file: &mut impl Contents, length: u64, tracks: &mut [Track]) -> Option<f64> {
    let (start, tail) = end(file, length, TAIL)?;
    let mut data = tail.as_slice();
    let mut longest = 0.0_f64;
    for _ in 0..16 {
        let place = last_place(data, b"moof").and_then(|place| place.checked_sub(4));
        let Some(at) = place else { break };
        let Some(moof) = piece(file, start + at as u64, length) else {
            data = &data[..at];
            continue;
        };
        for traf in pieces(file, moof.start, moof.end) {
            if traf.kind == *b"traf" {
                longest = longest.max(end_of(file, traf, tracks).unwrap_or(0.0));
            }
        }
        // The last one of each track counts, and they may take turns.
        data = &data[..at];
        if longest > 0.0 && tracks.len() < 2 {
            break;
        }
    }
    Some(longest).filter(|&time| time > 0.0)
}

fn end_of(file: &mut impl Contents, traf: Piece, tracks: &mut [Track]) -> Option<f64> {
    let (mut time, mut each, mut track) = (0_u64, 0_u32, None);
    for piece in pieces(file, traf.start, traf.end) {
        let data = head(file, piece, LONGEST)?;
        let flags: u32 = big(&data, 0)?;
        match &piece.kind {
            b"tfhd" => {
                let id: u32 = big(&data, 4)?;
                track = tracks.iter_mut().find(|track| track.id == id);
                let before =
                    if flags & 1 != 0 { 8 } else { 0 } + if flags & 2 != 0 { 4 } else { 0 };
                each = match flags & 8 {
                    0 => track.as_ref()?.each,
                    _ => big(&data, 8 + before)?,
                };
            }
            b"tfdt" => {
                time = match data.first()? {
                    0 => big::<u32>(&data, 4)?.into(),
                    _ => big(&data, 4)?,
                };
            }
            b"trun" => {
                let count: u32 = big(&data, 4)?;
                if flags & 0x100 == 0 {
                    time = time.checked_add(u64::from(count) * u64::from(each))?;
                    continue;
                }
                let present = |flag: u32| if flags & flag != 0 { 4 } else { 0 };
                let first = 8 + present(1) + present(4);
                let step = 4 + present(0x200) + present(0x400) + present(0x800);
                for sample in data.get(first..)?.chunks_exact(step).take(count as usize) {
                    time = time.checked_add(big::<u32>(sample, 0)?.into())?;
                }
            }
            _ => {}
        }
    }
    let track = track?;
    // The movie itself may leave it to the fragments.
    track.each = if track.each == 0 { each } else { track.each };
    let scale = track.scale;
    (scale > 0).then(|| time as f64 * 1000.0 / f64::from(scale))
}

fn tags(file: &mut impl Contents, udta: Piece, about: &mut About) -> Option<()> {
    let all = pieces(file, udta.start, udta.end);
    if let Some(meta) = all.iter().find(|piece| piece.kind == *b"meta") {
        let mut meta = *meta;
        // QuickTime leaves out the version.
        if head(file, meta, 8)?.get(4..8) != Some(b"hdlr") {
            meta.start = (meta.start + 4).min(meta.end);
        }
        if let Some(list) = find(file, meta, &[b"ilst"]) {
            for item in pieces(file, list.start, list.end) {
                if let Some(value) = find(file, item, &[b"data"]) {
                    tag(file, item.kind, value, about);
                }
            }
        }
    }
    // The older way of QuickTime: a length and a language before each text.
    for piece in all {
        if let Some(kind) = kind_of(piece.kind) {
            let data = head(file, piece, 4096)?;
            let length = usize::from(big::<u16>(&data, 0)?);
            let text = data.get(4..).unwrap_or_default();
            let text = &text[..text.len().min(length)];
            about.tags.set(kind, &String::from_utf8_lossy(text));
        }
    }
    Some(())
}

fn kind_of(name: [u8; 4]) -> Option<Tag> {
    Some(match &name {
        b"\xA9nam" => Tag::Title,
        b"\xA9ART" => Tag::Artist,
        b"\xA9alb" => Tag::Album,
        b"\xA9gen" => Tag::Genre,
        b"\xA9day" => Tag::Year,
        _ => return None,
    })
}

fn tag(file: &mut impl Contents, name: [u8; 4], value: Piece, about: &mut About) -> Option<()> {
    // Its type and a country come before the value.
    let start = value.start + 8;
    let tags: &mut Tags = &mut about.tags;
    match &name {
        b"covr" if about.cover.is_none() && value.end > start => {
            let length = value.end - start;
            about.cover = Some(Cover::At { start, length });
        }
        b"trkn" => tags.set(
            Tag::Track,
            &big::<u16>(&head(file, value, 12)?, 10)?.to_string(),
        ),
        b"gnre" => {
            let number: u16 = big(&head(file, value, 10)?, 8)?;
            tags.set(Tag::Genre, genre_of(usize::from(number).checked_sub(1)?)?);
        }
        _ => {
            let kind = kind_of(name)?;
            let data = head(file, value, 8 + 4096)?;
            tags.set(kind, &String::from_utf8_lossy(data.get(8..)?));
        }
    }
    Some(())
}
