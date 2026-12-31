//! What a file with sound or video really is. Names lie, so the first bytes decide.

use crate::pictures::contents::Format;

/// How a file is built, which says little about the codecs inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// Also QuickTime, M4A and 3GP.
    Mp4,
    /// Also WebM.
    Matroska,
    /// Frames of MPEG audio, mostly MP3, one after another.
    Mpeg,
    /// The same with AAC.
    Aac,
    Flac,
    Ogg,
    Wave,
    Avi,
    /// WMA and WMV.
    Asf,
}

/// The beginning of every ASF file.
const ASF: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];

impl Container {
    pub fn of(head: &[u8]) -> Option<Self> {
        let at = |place: usize, text: &[u8]| head.get(place..).is_some_and(|h| h.starts_with(text));
        if at(0, &[0x1A, 0x45, 0xDF, 0xA3]) {
            Some(Self::Matroska)
        } else if at(0, b"fLaC") {
            Some(Self::Flac)
        } else if at(0, b"OggS") {
            Some(Self::Ogg)
        } else if (at(0, b"RIFF") || at(0, b"RF64")) && at(8, b"WAVE") {
            Some(Self::Wave)
        } else if at(0, b"RIFF") && at(8, b"AVI ") {
            Some(Self::Avi)
        } else if at(0, &ASF) {
            Some(Self::Asf)
        } else if is_mp4(head) {
            Some(Self::Mp4)
        } else if at(0, b"ID3") {
            Some(Self::Mpeg)
        } else if Adts::first(head).is_some_and(|(at, _)| at == 0) {
            Some(Self::Aac)
        } else {
            Frame::first(head).map(|_| Self::Mpeg)
        }
    }
}

/// Old files of QuickTime begin with any of its parts. The length before the name has a byte
/// that no text contains.
fn is_mp4(head: &[u8]) -> bool {
    let Some((length, rest)) = head.split_first_chunk::<4>() else {
        return false;
    };
    match rest.first_chunk() {
        // The RAW files of Canon have the same structure.
        Some(b"ftyp") => Format::of(head).is_none() && !rest[4..].starts_with(b"crx "),
        Some(b"moov" | b"mdat" | b"free" | b"skip" | b"wide" | b"pnot") => {
            length.iter().any(|&byte| byte < 9)
        }
        _ => false,
    }
}

/// `None` for contents that WebView2 cannot play, whatever codec they use.
pub fn media_type(head: &[u8]) -> Option<&'static str> {
    let has = |text: &[u8]| {
        let part = &head[..head.len().min(256)];
        part.windows(text.len()).any(|found| found == text)
    };
    Some(match Container::of(head)? {
        Container::Mp4 => match head.get(8..12) {
            Some(b"M4A " | b"M4B ") => "audio/mp4",
            Some(b"qt  ") => "video/quicktime",
            _ => "video/mp4",
        },
        Container::Matroska if has(b"webm") => "video/webm",
        Container::Matroska => "video/x-matroska",
        Container::Mpeg => "audio/mpeg",
        Container::Aac => "audio/aac",
        Container::Flac => "audio/flac",
        Container::Ogg if has(b"\x80theora") => "video/ogg",
        Container::Ogg => "audio/ogg",
        Container::Wave => "audio/wav",
        Container::Avi | Container::Asf => return None,
    })
}

/// The header of a frame of MPEG audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    /// 1 for MPEG 1, otherwise 2, also for the later 2.5.
    pub version: u8,
    /// 1 to 3.
    pub layer: u8,
    /// Bits per second.
    pub bit_rate: u32,
    pub sample_rate: u32,
    pub channels: u32,
    /// In bytes, with this header.
    pub length: usize,
    /// Per channel.
    pub samples: u32,
}

impl Frame {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let &[0xFF, second, third, fourth, ..] = bytes else {
            return None;
        };
        if second & 0xE0 != 0xE0 {
            return None;
        }
        let (version, divisor) = match second >> 3 & 3 {
            0 => (2, 4),
            2 => (2, 2),
            3 => (1, 1),
            _ => return None,
        };
        let layer = match second >> 1 & 3 {
            0 => return None,
            code => 4 - code,
        };
        let rates: [u16; 14] = match (version, layer) {
            (1, 1) => [
                32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
            ],
            (1, 2) => [
                32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
            ],
            (1, _) => [
                32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ],
            (_, 1) => [
                32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
            ],
            _ => [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        };
        let rate = usize::from(third >> 4).checked_sub(1)?;
        let bit_rate = u32::from(*rates.get(rate)?) * 1000;
        let rates = [44_100_u32, 48_000, 32_000];
        let sample_rate = rates.get(usize::from(third >> 2 & 3))? / divisor;
        let padding = u32::from(third >> 1 & 1);
        let samples = match (version, layer) {
            (_, 1) => 384,
            (2, 3) => 576,
            _ => 1152,
        };
        let length = if layer == 1 {
            (12 * bit_rate / sample_rate + padding) * 4
        } else {
            samples / 8 * bit_rate / sample_rate + padding
        };
        Some(Self {
            version,
            layer,
            bit_rate,
            sample_rate,
            channels: if fourth >> 6 == 3 { 1 } else { 2 },
            length: length as usize,
            samples,
        })
    }

    /// Whether the frames can belong to the same sound.
    fn goes_with(&self, next: &Self) -> bool {
        (self.version, self.layer, self.sample_rate) == (next.version, next.layer, next.sample_rate)
    }

    /// The first frame that another one follows, and its place. Two bytes alone can be anything.
    pub fn first(data: &[u8]) -> Option<(usize, Self)> {
        let mut places = data.iter().enumerate().filter(|(_, byte)| **byte == 0xFF);
        places.find_map(|(at, _)| {
            let frame = Self::read(&data[at..])?;
            let next = Self::read(data.get(at + frame.length..)?)?;
            frame.goes_with(&next).then_some((at, frame))
        })
    }
}

/// The header of a frame of AAC in a file of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Adts {
    pub sample_rate: u32,
    pub channels: u32,
    pub length: usize,
}

/// By the number that stands for it in AAC.
pub const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

impl Adts {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let &[0xFF, second, third, fourth, fifth, sixth, _, ..] = bytes else {
            return None;
        };
        if second & 0xF6 != 0xF0 {
            return None;
        }
        let length = usize::from(fourth & 3) << 11 | usize::from(fifth) << 3;
        let length = length | usize::from(sixth >> 5);
        let channels = u32::from(third & 1) << 2 | u32::from(fourth >> 6);
        Some(Self {
            sample_rate: *RATES.get(usize::from(third >> 2 & 15))?,
            channels: if channels == 7 { 8 } else { channels },
            length: Some(length).filter(|&length| length > 7)?,
        })
    }

    pub fn first(data: &[u8]) -> Option<(usize, Self)> {
        let mut places = data.iter().enumerate().filter(|(_, byte)| **byte == 0xFF);
        places.find_map(|(at, _)| {
            let frame = Self::read(&data[at..])?;
            let next = Self::read(data.get(at + frame.length..)?)?;
            (frame.sample_rate == next.sample_rate).then_some((at, frame))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_bytes_tell_what_can_be_played() {
        for (name, container, kind) in [
            ("upright.mp4", Container::Mp4, Some("video/mp4")),
            ("tagged.m4a", Container::Mp4, Some("audio/mp4")),
            ("tagged.mkv", Container::Matroska, Some("video/x-matroska")),
            ("recorded.webm", Container::Matroska, Some("video/webm")),
            ("tagged.mp3", Container::Mpeg, Some("audio/mpeg")),
            ("old.mp3", Container::Mpeg, Some("audio/mpeg")),
            ("plain.aac", Container::Aac, Some("audio/aac")),
            ("tagged.flac", Container::Flac, Some("audio/flac")),
            ("tagged.ogg", Container::Ogg, Some("audio/ogg")),
            ("tagged.opus", Container::Ogg, Some("audio/ogg")),
            ("plain.wav", Container::Wave, Some("audio/wav")),
            ("old.avi", Container::Avi, None),
            ("old.wmv", Container::Asf, None),
        ] {
            let head = crate::playback::sample(name);
            let head = &head[..head.len().min(4096)];
            assert_eq!(Container::of(head), Some(container), "{name}");
            assert_eq!(media_type(head), kind, "{name}");
        }
        for head in [
            &b""[..],
            b"\0\0\0\x14ftypheic\0\0\0\0mif1",
            b"\0\0\0\x18ftypcrx \0\0\0\x01crx isom",
            b"Buy free tickets",
            b"\xFF\xD8\xFF\xE0",
            b"\xFF\xFB\x90\x00 alone",
        ] {
            assert_eq!(Container::of(head), None, "{:?}", head.escape_ascii());
        }
        let quicktime = b"\0\0\0\x08wide\0\0\x10\0mdat";
        assert_eq!(media_type(quicktime), Some("video/mp4"));
    }
}
