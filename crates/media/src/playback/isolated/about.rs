//! What the interface tells about sound and video.

use crate::text::plain::{decode, encoding_of};

/// What a file says about itself. A number that it does not tell is 0.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct About {
    pub video: Option<Video>,
    pub audio: Option<Audio>,
    pub duration_ms: f64,
    /// Of the whole file, in bits per second.
    pub bit_rate: f64,
    pub tags: Tags,
    pub cover: Option<Cover>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Video {
    pub codec: Option<&'static str>,
    /// As it is shown, after turning.
    pub width: u32,
    pub height: u32,
    pub frames_per_second: f64,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Audio {
    pub codec: Option<&'static str>,
    pub sample_rate: u32,
    pub channels: u32,
}

/// A picture inside the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cover {
    At {
        start: u64,
        length: u64,
    },
    /// Had to be put together.
    Bytes(Vec<u8>),
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub track: Option<u32>,
    pub year: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    Title,
    Artist,
    Album,
    Genre,
    Track,
    Year,
}

/// In characters. No column shows more.
const LONGEST: usize = 1000;

impl About {
    /// Fills in what follows from the rest. The numbers come from files that may claim
    /// anything, and JSON has no infinity.
    pub fn completed(mut self, length: u64) -> Self {
        let usable = |number: f64| number.is_finite() && number > 0.0 && number < 1e15;
        if !usable(self.duration_ms) {
            self.duration_ms = 0.0;
        }
        if !usable(self.bit_rate) {
            let rate = length as f64 * 8000.0 / self.duration_ms;
            self.bit_rate = if usable(rate) { rate.round() } else { 0.0 };
        }
        if let Some(video) = &mut self.video
            && !(video.frames_per_second < 1000.0 && usable(video.frames_per_second))
        {
            video.frames_per_second = 0.0;
        }
        self
    }

    /// Whether another reader has to be asked for what matters most.
    pub fn is_incomplete(&self) -> bool {
        let without_size = |video: &Video| video.width == 0 || video.height == 0;
        self.duration_ms <= 0.0
            || self.video.is_none() && self.audio.is_none()
            || self.video.as_ref().is_some_and(without_size)
    }

    /// Takes from another reader what is missing here.
    pub fn or(mut self, other: Self) -> Self {
        if self.duration_ms <= 0.0 {
            self.duration_ms = other.duration_ms;
        }
        if self.bit_rate <= 0.0 {
            self.bit_rate = other.bit_rate;
        }
        self.video = match (self.video, other.video) {
            (Some(one), Some(two)) if one.width == 0 || one.height == 0 => Some(Video {
                codec: one.codec.or(two.codec),
                ..two
            }),
            (one, two) => one.or(two),
        };
        self.audio = self.audio.or(other.audio);
        self.cover = self.cover.or(other.cover);
        let (mine, others) = (self.tags, other.tags);
        self.tags = Tags {
            title: mine.title.or(others.title),
            artist: mine.artist.or(others.artist),
            album: mine.album.or(others.album),
            genre: mine.genre.or(others.genre),
            track: mine.track.or(others.track),
            year: mine.year.or(others.year),
        };
        self
    }
}

impl Tags {
    /// The first value of each counts, because the better source is read first.
    pub fn set(&mut self, tag: Tag, value: &str) {
        let shown = |c: &char| !c.is_control();
        let value: String = value.trim().chars().filter(shown).take(LONGEST).collect();
        if value.is_empty() {
            return;
        }
        let number = |length| {
            let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
            let number = digits.get(..digits.len().min(length))?.parse().ok()?;
            (number > 0).then_some(number)
        };
        let text = match tag {
            // Such as `3/12`.
            Tag::Track => return self.track = self.track.or(number(6)),
            // Such as `2021-05-06`.
            Tag::Year => return self.year = self.year.or(number(4)),
            Tag::Title => &mut self.title,
            Tag::Artist => &mut self.artist,
            Tag::Album => &mut self.album,
            Tag::Genre => &mut self.genre,
        };
        text.get_or_insert_with(|| match tag {
            Tag::Genre => genre(&value),
            _ => value,
        });
    }

    /// Several values of the same tag, as Windows shows them. Some files repeat a value.
    pub fn set_all<'a>(&mut self, tag: Tag, values: impl IntoIterator<Item = &'a str>) {
        let mut different: Vec<&str> = vec![];
        for value in values {
            if !different.contains(&value) {
                different.push(value);
            }
        }
        self.set(tag, &different.join("; "));
    }
}

/// Text in an encoding that the file does not name. All of it together tells the encoding
/// better than a short name alone.
#[derive(Default)]
pub struct OldTexts(Vec<(Tag, Vec<u8>)>);

impl OldTexts {
    pub fn add(&mut self, tag: Tag, text: &[u8]) {
        let end = text.iter().position(|&byte| byte == 0);
        let text = &text[..end.unwrap_or(text.len())];
        self.0.push((tag, text.to_owned()));
    }

    pub fn decode_into(self, tags: &mut Tags) {
        let all: Vec<_> = self.0.iter().map(|(_, text)| text.as_slice()).collect();
        let encoding = encoding_of(&all.join(&b'\n'), true);
        for (tag, text) in self.0 {
            tags.set(tag, &decode(&text, Some(encoding)));
        }
    }
}

/// Old tags name a genre by its number, alone or as `(17)`.
fn genre(value: &str) -> String {
    let inside = value
        .strip_prefix('(')
        .and_then(|rest| rest.split_once(')'));
    let (number, rest) = inside.unwrap_or((value, ""));
    let known = number.parse().ok().and_then(genre_of);
    match known {
        Some(known) if rest.is_empty() => known.to_owned(),
        Some(_) => rest.to_owned(),
        None => value.to_owned(),
    }
}

pub fn genre_of(number: usize) -> Option<&'static str> {
    GENRES.get(number).copied()
}

/// In the order of the first tags of MP3, with the additions that every player knows.
const GENRES: [&str; 126] = [
    "Blues",
    "Classic Rock",
    "Country",
    "Dance",
    "Disco",
    "Funk",
    "Grunge",
    "Hip-Hop",
    "Jazz",
    "Metal",
    "New Age",
    "Oldies",
    "Other",
    "Pop",
    "R&B",
    "Rap",
    "Reggae",
    "Rock",
    "Techno",
    "Industrial",
    "Alternative",
    "Ska",
    "Death Metal",
    "Pranks",
    "Soundtrack",
    "Euro-Techno",
    "Ambient",
    "Trip-Hop",
    "Vocal",
    "Jazz+Funk",
    "Fusion",
    "Trance",
    "Classical",
    "Instrumental",
    "Acid",
    "House",
    "Game",
    "Sound Clip",
    "Gospel",
    "Noise",
    "Alternative Rock",
    "Bass",
    "Soul",
    "Punk",
    "Space",
    "Meditative",
    "Instrumental Pop",
    "Instrumental Rock",
    "Ethnic",
    "Gothic",
    "Darkwave",
    "Techno-Industrial",
    "Electronic",
    "Pop-Folk",
    "Eurodance",
    "Dream",
    "Southern Rock",
    "Comedy",
    "Cult",
    "Gangsta",
    "Top 40",
    "Christian Rap",
    "Pop/Funk",
    "Jungle",
    "Native American",
    "Cabaret",
    "New Wave",
    "Psychedelic",
    "Rave",
    "Showtunes",
    "Trailer",
    "Lo-Fi",
    "Tribal",
    "Acid Punk",
    "Acid Jazz",
    "Polka",
    "Retro",
    "Musical",
    "Rock & Roll",
    "Hard Rock",
    "Folk",
    "Folk-Rock",
    "National Folk",
    "Swing",
    "Fast Fusion",
    "Bebop",
    "Latin",
    "Revival",
    "Celtic",
    "Bluegrass",
    "Avantgarde",
    "Gothic Rock",
    "Progressive Rock",
    "Psychedelic Rock",
    "Symphonic Rock",
    "Slow Rock",
    "Big Band",
    "Chorus",
    "Easy Listening",
    "Acoustic",
    "Humour",
    "Speech",
    "Chanson",
    "Opera",
    "Chamber Music",
    "Sonata",
    "Symphony",
    "Booty Bass",
    "Primus",
    "Porn Groove",
    "Satire",
    "Slow Jam",
    "Club",
    "Tango",
    "Samba",
    "Folklore",
    "Ballad",
    "Power Ballad",
    "Rhythmic Soul",
    "Freestyle",
    "Duet",
    "Punk Rock",
    "Drum Solo",
    "A Cappella",
    "Euro-House",
    "Dance Hall",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_cleaned_and_the_first_one_counts() {
        let mut tags = Tags::default();
        for (tag, value) in [
            (Tag::Title, " \0"),
            (Tag::Title, "One\n"),
            (Tag::Title, "Two"),
            (Tag::Track, "0"),
            (Tag::Track, "03/12"),
            (Tag::Year, "2021-05-06T10:00"),
            (Tag::Genre, "(17)"),
        ] {
            tags.set(tag, value);
        }
        assert_eq!(tags.title.as_deref(), Some("One"));
        assert_eq!((tags.track, tags.year), (Some(3), Some(2021)));
        assert_eq!(tags.genre.as_deref(), Some("Rock"));
        assert_eq!(genre("(9)Doom"), "Doom");
        assert_eq!(genre("(live)"), "(live)");
        assert_eq!(genre("999"), "999");
    }

    #[test]
    fn numbers_that_make_no_sense_are_left_out() {
        for wrong in [f64::NAN, f64::INFINITY, -1.0, 1e300] {
            let about = About {
                duration_ms: wrong,
                video: Some(Video {
                    frames_per_second: wrong,
                    ..Video::default()
                }),
                ..About::default()
            };
            let about = about.completed(100);
            assert_eq!((about.duration_ms, about.bit_rate), (0.0, 0.0));
            assert_eq!(about.video.unwrap().frames_per_second, 0.0);
        }
        let about = About {
            duration_ms: 2000.0,
            ..About::default()
        };
        assert_eq!(about.completed(1000).bit_rate, 4000.0);
    }
}
