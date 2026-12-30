//! Properties of sound, video and pictures. The command `media.properties` chooses the reader
//! by the kind of a file.

use super::about::About;
use super::{photo, with_file};
use crate::pictures::isolated::headers::Header;
use gf_contracts::ErrorInfo;
use gf_contracts::media::{Property, PropertyKey, PropertyValue};
use std::path::Path;

/// Collects what was asked for.
pub struct Wanted<'a> {
    keys: &'a [PropertyKey],
    pub found: Vec<Property>,
}

impl<'a> Wanted<'a> {
    /// No keys stand for all of them.
    pub fn new(keys: &'a [PropertyKey]) -> Self {
        Self {
            keys,
            found: Vec::new(),
        }
    }

    pub fn has(&self, key: PropertyKey) -> bool {
        self.keys.is_empty() || self.keys.contains(&key)
    }

    pub fn has_any(&self, keys: &[PropertyKey]) -> bool {
        keys.iter().any(|&key| self.has(key))
    }

    /// The first value of a key counts.
    pub fn add(&mut self, key: PropertyKey, value: PropertyValue) {
        if self.has(key) && self.found.iter().all(|property| property.key != key) {
            self.found.push(Property { key, value });
        }
    }

    pub fn text(&mut self, key: PropertyKey, value: Option<&str>) {
        let value = value.map(str::trim).filter(|value| !value.is_empty());
        if let Some(value) = value {
            self.add(key, PropertyValue::Text(value.to_owned()));
        }
    }

    /// Zero stands for a number that is not known.
    pub fn number(&mut self, key: PropertyKey, value: f64) {
        if value.is_finite() && value > 0.0 {
            self.add(key, PropertyValue::Number(value));
        }
    }

    pub fn size(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            let size = PropertyValue::Dimensions { width, height };
            self.add(PropertyKey::Dimensions, size);
        }
    }

    pub fn header(&mut self, header: Option<Header>) {
        if let Some((width, height)) = header.map(Header::shown) {
            self.size(width, height);
        }
    }
}

/// For `FileKind::Audio` and `FileKind::Video`.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the table of readers of `media.properties` needs it"
    )
)]
pub fn of_playable(
    path: &Path,
    keys: &[PropertyKey],
    alive: &dyn Fn(),
) -> Result<Vec<Property>, ErrorInfo> {
    let about = with_file(path, alive, |file| file.about())?;
    let mut wanted = Wanted::new(keys);
    list(&about, &mut wanted);
    Ok(wanted.found)
}

fn list(about: &About, wanted: &mut Wanted) {
    let tags = &about.tags;
    wanted.text(PropertyKey::Title, tags.title.as_deref());
    wanted.text(PropertyKey::Artist, tags.artist.as_deref());
    wanted.text(PropertyKey::Album, tags.album.as_deref());
    wanted.number(PropertyKey::Track, tags.track.unwrap_or(0).into());
    wanted.number(PropertyKey::Year, tags.year.unwrap_or(0).into());
    wanted.text(PropertyKey::Genre, tags.genre.as_deref());
    if about.duration_ms > 0.0 {
        let duration = PropertyValue::DurationMs(about.duration_ms);
        wanted.add(PropertyKey::Duration, duration);
    }
    if let Some(video) = &about.video {
        wanted.size(video.width, video.height);
        wanted.text(PropertyKey::VideoCodec, video.codec);
        // Such as 29.97.
        let rate = (video.frames_per_second * 1000.0).round() / 1000.0;
        wanted.number(PropertyKey::FramesPerSecond, rate);
    }
    if let Some(audio) = &about.audio {
        wanted.text(PropertyKey::AudioCodec, audio.codec);
        wanted.number(PropertyKey::SampleRate, audio.sample_rate.into());
        wanted.number(PropertyKey::Channels, audio.channels.into());
    }
    wanted.number(PropertyKey::BitRate, about.bit_rate.round());
}

/// For `FileKind::Image`. Reads only the beginning of most files.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the table of readers of `media.properties` needs it"
    )
)]
pub fn of_picture(
    path: &Path,
    keys: &[PropertyKey],
    alive: &dyn Fn(),
) -> Result<Vec<Property>, ErrorInfo> {
    with_file(path, alive, |file| {
        let mut wanted = Wanted::new(keys);
        let extension = path.extension().and_then(|text| text.to_str());
        let extension = extension.unwrap_or_default().to_ascii_lowercase();
        photo::read(
            &mut file.source,
            &extension,
            &super::clock::to_utc,
            &mut wanted,
        );
        Ok(wanted.found)
    })
}
