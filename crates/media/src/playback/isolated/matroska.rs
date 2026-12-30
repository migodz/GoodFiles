//! Matroska and WebM. Elements have a number, a length and contents, which may be elements.

use super::about::{About, Audio, Cover, Tag, Video};
use super::reading::{Contents, MOST_PARTS, big, end, last_place, part};

#[derive(Debug, Clone, Copy)]
struct Element {
    id: u32,
    start: u64,
    end: u64,
    /// A recording that was not finished does not tell how long its parts are.
    endless: bool,
}

const SEGMENT: u32 = 0x1853_8067;
const CLUSTER: u32 = 0x1F43_B675;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const TAGS: u32 = 0x1254_C367;
const ATTACHMENTS: u32 = 0x1941_A469;
const SEEK_HEAD: u32 = 0x114D_9B74;

/// No text or number that is needed here is longer.
const LONGEST: u64 = 4096;
/// A cluster is seldom longer.
const TAIL: u64 = 4 << 20;

pub fn read(file: &mut impl Contents, length: u64) -> Option<About> {
    let mut at = 0;
    let segment = loop {
        let element = element(file, at, length)?;
        if element.id == SEGMENT {
            break element;
        }
        at = element.end;
    };
    let mut about = About::default();
    let mut elsewhere = Vec::new();
    let mut seen = Vec::new();
    let mut at = segment.start;
    for _ in 0..MOST_PARTS {
        let Some(element) = element(file, at, segment.end) else {
            break;
        };
        match element.id {
            // Everything that is needed and comes later is named in the list.
            CLUSTER => break,
            SEEK_HEAD => elsewhere.extend(places(file, element)),
            _ => {
                seen.push(element.start);
                top(file, element, &mut about);
            }
        }
        if element.endless {
            break;
        }
        at = element.end;
    }
    for place in elsewhere.into_iter().take(64) {
        let found = segment
            .start
            .checked_add(place)
            .and_then(|at| element(file, at, segment.end));
        if let Some(element) = found.filter(|element| !seen.contains(&element.start)) {
            seen.push(element.start);
            top(file, element, &mut about);
        }
    }
    if about.duration_ms <= 0.0 {
        about.duration_ms = last_time(file, length).unwrap_or(0.0);
    }
    Some(about)
}

/// A number of variable length: the zeros at the beginning tell how many bytes follow.
fn number(data: &[u8], keep_mark: bool) -> Option<(u64, usize)> {
    let first = *data.first()?;
    let length = first.leading_zeros() as usize + 1;
    if length > 8 {
        return None;
    }
    let mark = 0x80_u64 >> (length - 1);
    let first = u64::from(first) & if keep_mark { 0xFF } else { mark - 1 };
    let rest = data.get(1..length)?;
    let value = rest.iter().fold(first, |all, &b| all << 8 | u64::from(b));
    Some((value, length))
}

fn element(file: &mut impl Contents, at: u64, limit: u64) -> Option<Element> {
    let left = limit.checked_sub(at)?;
    let head = part(file, at, left.min(12), 12)?;
    let (id, one) = number(&head, true)?;
    let (length, two) = number(head.get(one..)?, false)?;
    let endless = length == (1 << (7 * two)) - 1;
    let start = at + (one + two) as u64;
    let end = if endless {
        limit
    } else {
        start.checked_add(length)?.min(limit)
    };
    Some(Element {
        id: u32::try_from(id).ok()?,
        start,
        end,
        endless,
    })
}

fn elements(file: &mut impl Contents, inside: Element) -> Vec<Element> {
    let mut all = Vec::new();
    let mut at = inside.start;
    while all.len() < MOST_PARTS
        && at < inside.end
        && let Some(element) = element(file, at, inside.end)
    {
        at = element.end;
        all.push(element);
    }
    all
}

fn contents(file: &mut impl Contents, element: Element) -> Option<Vec<u8>> {
    part(file, element.start, element.end - element.start, LONGEST)
}

fn whole(file: &mut impl Contents, element: Element) -> Option<u64> {
    let bytes = contents(file, element).filter(|bytes| bytes.len() <= 8)?;
    Some(bytes.iter().fold(0, |all, &b| all << 8 | u64::from(b)))
}

fn small(file: &mut impl Contents, element: Element) -> u32 {
    let number = whole(file, element).and_then(|number| u32::try_from(number).ok());
    number.unwrap_or(0)
}

fn real(file: &mut impl Contents, element: Element) -> Option<f64> {
    let bytes = contents(file, element)?;
    match bytes.len() {
        4 => big::<f32>(&bytes, 0).map(f64::from),
        8 => big(&bytes, 0),
        _ => None,
    }
}

fn text(file: &mut impl Contents, element: Element) -> Option<String> {
    let bytes = contents(file, element)?;
    let text = String::from_utf8_lossy(&bytes);
    Some(text.trim_end_matches('\0').to_owned())
}

/// Places of other parts, from the beginning of the segment.
fn places(file: &mut impl Contents, list: Element) -> Vec<u64> {
    let mut found = Vec::new();
    for entry in elements(file, list) {
        let (mut wanted, mut place) = (false, None);
        for field in elements(file, entry) {
            match field.id {
                0x53AB => {
                    let id = small(file, field);
                    wanted = matches!(id, INFO | TRACKS | TAGS | ATTACHMENTS);
                }
                0x53AC => place = whole(file, field),
                _ => {}
            }
        }
        found.extend(place.filter(|_| wanted));
    }
    found
}

fn top(file: &mut impl Contents, element: Element, about: &mut About) {
    match element.id {
        INFO => info(file, element, about),
        TRACKS => {
            for entry in elements(file, element).into_iter().take(64) {
                track(file, entry, about);
            }
        }
        TAGS => tags(file, element, about),
        ATTACHMENTS => attachments(file, element, about),
        _ => {}
    }
}

fn info(file: &mut impl Contents, info: Element, about: &mut About) {
    let (mut scale, mut duration) = (1_000_000, 0.0);
    for field in elements(file, info) {
        match field.id {
            // Nanoseconds in a unit of time.
            0x2A_D7B1 => scale = whole(file, field).unwrap_or(scale),
            0x4489 => duration = real(file, field).unwrap_or(0.0),
            0x7BA9 => {
                let title = text(file, field).unwrap_or_default();
                about.tags.set(Tag::Title, &title);
            }
            _ => {}
        }
    }
    about.duration_ms = duration * scale as f64 / 1e6;
}

fn track(file: &mut impl Contents, entry: Element, about: &mut About) {
    let (mut kind, mut codec, mut private) = (0, String::new(), None);
    let (mut video, mut audio) = (Video::default(), Audio::default());
    for field in elements(file, entry) {
        match field.id {
            0x83 => kind = small(file, field),
            0x86 => codec = text(file, field).unwrap_or_default(),
            0x63A2 => private = Some(field),
            0x23_E383 => {
                // Nanoseconds of one picture.
                let each = whole(file, field).unwrap_or(0);
                video.frames_per_second = 1e9 / each as f64;
            }
            0xE0 => size(file, field, &mut video),
            0xE1 => {
                // Unless the file says something else.
                (audio.sample_rate, audio.channels) = (8000, 1);
                for field in elements(file, field) {
                    match field.id {
                        0xB5 | 0x78B5 => {
                            let rate = real(file, field).unwrap_or(0.0) as u32;
                            audio.sample_rate = audio.sample_rate.max(rate);
                        }
                        0x9F => audio.channels = small(file, field),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    match kind {
        1 if about.video.is_none() => {
            video.codec = video_codec(&codec).or_else(|| {
                // The way of Windows, with a header as in AVI.
                let header = part(file, private?.start, 20, 20)?;
                super::riff::video_codec(*header.get(16..)?.first_chunk()?)
            });
            about.video = Some(video);
        }
        2 if about.audio.is_none() => {
            audio.codec = audio_codec(&codec);
            if audio.codec == Some("Opus") {
                // Whatever went in, this comes out.
                audio.sample_rate = 48_000;
            }
            about.audio = Some(audio);
        }
        _ => {}
    }
}

fn size(file: &mut impl Contents, element: Element, video: &mut Video) {
    let (mut shown, mut unit, mut turned) = ((0, 0), 0, false);
    for field in elements(file, element) {
        match field.id {
            0xB0 => video.width = small(file, field),
            0xBA => video.height = small(file, field),
            0x54B0 => shown.0 = small(file, field),
            0x54BA => shown.1 = small(file, field),
            0x54B2 => unit = small(file, field),
            0x7670 => {
                for field in elements(file, field) {
                    if field.id == 0x7675 {
                        let roll = real(file, field).unwrap_or(0.0).abs();
                        turned = (45.0..135.0).contains(&roll);
                    }
                }
            }
            _ => {}
        }
    }
    // Other units only tell the proportions.
    if unit == 0 && shown.0 > 0 && shown.1 > 0 {
        (video.width, video.height) = shown;
    }
    if turned {
        (video.width, video.height) = (video.height, video.width);
    }
}

fn video_codec(name: &str) -> Option<&'static str> {
    Some(match name {
        "V_MPEG4/ISO/AVC" => "H.264",
        "V_MPEGH/ISO/HEVC" => "H.265",
        "V_MPEGI/ISO/VVC" => "H.266",
        "V_AV1" => "AV1",
        "V_VP8" => "VP8",
        "V_VP9" => "VP9",
        "V_MPEG1" => "MPEG-1",
        "V_MPEG2" => "MPEG-2",
        "V_THEORA" => "Theora",
        "V_PRORES" => "ProRes",
        "V_MJPEG" => "Motion JPEG",
        "V_FFV1" => "FFV1",
        _ if name.starts_with("V_MPEG4/") => "MPEG-4",
        _ => return None,
    })
}

fn audio_codec(name: &str) -> Option<&'static str> {
    // Variants of a codec follow its name.
    let known = [
        ("A_AAC", "AAC"),
        ("A_OPUS", "Opus"),
        ("A_VORBIS", "Vorbis"),
        ("A_FLAC", "FLAC"),
        ("A_ALAC", "ALAC"),
        ("A_MPEG/L3", "MP3"),
        ("A_MPEG/L2", "MP2"),
        ("A_AC3", "AC-3"),
        ("A_EAC3", "E-AC-3"),
        ("A_DTS", "DTS"),
        ("A_TRUEHD", "TrueHD"),
        ("A_PCM", "PCM"),
    ];
    let mut known = known.into_iter();
    known.find_map(|(start, codec)| name.starts_with(start).then_some(codec))
}

fn tags(file: &mut impl Contents, list: Element, about: &mut About) {
    for tag in elements(file, list).into_iter().take(256) {
        let fields = elements(file, tag);
        let mut target = 50;
        for field in fields.iter().filter(|field| field.id == 0x63C0) {
            for field in elements(file, *field) {
                match field.id {
                    0x68CA => target = small(file, field),
                    // Of a single track, such as the duration.
                    0x63C5 if small(file, field) != 0 => target = 0,
                    _ => {}
                }
            }
        }
        for field in fields.iter().filter(|field| field.id == 0x67C8) {
            let (mut name, mut value) = (String::new(), String::new());
            for field in elements(file, *field) {
                match field.id {
                    0x45A3 => name = text(file, field).unwrap_or_default(),
                    0x4487 => value = text(file, field).unwrap_or_default(),
                    _ => {}
                }
            }
            let kind = match name.to_ascii_uppercase().as_str() {
                _ if target == 0 => continue,
                "TITLE" => Tag::Title,
                "ARTIST" => Tag::Artist,
                "ALBUM" => Tag::Album,
                "GENRE" => Tag::Genre,
                "PART_NUMBER" | "TRACK" => Tag::Track,
                "DATE_RELEASED" | "DATE_RECORDED" | "DATE" => Tag::Year,
                _ => continue,
            };
            about.tags.set(kind, &value);
        }
    }
}

fn attachments(file: &mut impl Contents, list: Element, about: &mut About) {
    for attached in elements(file, list).into_iter().take(256) {
        let (mut picture, mut data) = (false, None);
        for field in elements(file, attached) {
            match field.id {
                0x4660 => {
                    let kind = text(file, field).unwrap_or_default();
                    picture = kind.starts_with("image/");
                }
                0x465C => data = Some(field),
                _ => {}
            }
        }
        if let Some(data) = data.filter(|_| picture && about.cover.is_none()) {
            about.cover = Some(Cover::At {
                start: data.start,
                length: data.end - data.start,
            });
        }
    }
}

/// The time of the last picture or sound, for a recording that says nowhere how long it is.
/// Such a file counts in milliseconds.
fn last_time(file: &mut impl Contents, length: u64) -> Option<f64> {
    let (start, tail) = end(file, length, TAIL)?;
    let mut data = tail.as_slice();
    for _ in 0..16 {
        let at = last_place(data, &CLUSTER.to_be_bytes())?;
        let cluster = element(file, start + at as u64, length);
        if let Some(time) = cluster.and_then(|cluster| time_of(file, cluster)) {
            return Some(time);
        }
        data = &data[..at];
    }
    None
}

fn time_of(file: &mut impl Contents, cluster: Element) -> Option<f64> {
    let (mut begin, mut last) = (None, 0);
    for mut field in elements(file, cluster) {
        if field.id == 0xE7 {
            begin = whole(file, field);
        }
        if field.id == 0xA0 {
            let blocks = elements(file, field);
            field = blocks.into_iter().find(|block| block.id == 0xA1)?;
        }
        if matches!(field.id, 0xA1 | 0xA3) {
            // The number of the track, then the time.
            let head = part(file, field.start, (field.end - field.start).min(12), 12)?;
            let (_, at) = number(&head, false)?;
            last = last.max(big::<u16>(&head, at)?.cast_signed());
        }
    }
    Some((begin? + u64::from(last.unsigned_abs())) as f64)
}
