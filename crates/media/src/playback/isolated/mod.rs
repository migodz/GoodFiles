//! The side of the separate process: everything that reads the contents of sound and video.
//!
//! The parsers here tell in a few milliseconds what the interface shows. Only for what they do
//! not know Media Foundation is asked, which takes a hundred times as long.

mod about;
mod clock;
mod exif;
mod flac;
mod id3;
mod matroska;
mod mp4;
mod mpeg;
mod ogg;
mod photo;
#[cfg(not(windows))]
#[path = "other.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
mod properties;
mod reading;
mod riff;
pub mod subtitles;
#[cfg(test)]
mod tests;
mod waveform;
mod xmp;

use super::contents::Container;
use crate::pictures::contents::{Format, HEAD};
use crate::pictures::isolated::{Encoded, Encoding, from_memory, headers};
use crate::properties::Readers;
use crate::source::{PATIENCE, Source, Trouble, wait};
use about::{About, Cover};
use gf_contracts::{ErrorCode, ErrorInfo, FileKind};
use gf_worker::{Answer, Call, FilePath, Services};
use reading::Contents;
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::mpsc::sync_channel;
use waveform::Decoded;
pub use waveform::PARTS;

/// Pictures inside of music are seldom longer than 5 MB.
const LONGEST_COVER: u64 = 32 << 20;
/// Times at which frames are taken in one call.
const MOST_FRAMES: usize = 16;

/// What `Preview::Media` says about a file.
pub enum Describe {}

impl Call for Describe {
    const NAME: &'static str = "media.describePlayable";
    type Params = FilePath;
    type Result = Described;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Described {
    pub video: bool,
    pub width: u32,
    pub height: u32,
    pub duration_ms: f64,
    /// Size of the picture inside the file.
    pub cover: Option<(u32, u32)>,
    pub subtitles: Vec<subtitles::Found>,
}

/// The peaks of `Waveform`.
pub enum MeasureSound {}

impl Call for MeasureSound {
    const NAME: &'static str = "media.measureSound";
    type Params = FilePath;
    type Result = Vec<f32>;
}

/// Pictures from a video, or none for a sound.
pub enum TakeFrames {}

impl Call for TakeFrames {
    const NAME: &'static str = "media.takeFrames";
    type Params = FramesOf;
    /// The binary contents are the pictures, one after another.
    type Result = Vec<TakenFrame>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FramesOf {
    pub file: FilePath,
    /// In milliseconds. Without them, the ones for `KeyFrames`.
    pub times: Vec<f64>,
    /// The longer side has at most this many pixels.
    pub step: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakenFrame {
    /// Of the picture that was found, which may be later or earlier than the one asked for.
    pub time: f64,
    pub length: u32,
}

/// The cover of an album, or a picture from a video.
pub enum TakeCover {}

impl Call for TakeCover {
    const NAME: &'static str = "media.takeCover";
    type Params = CoverOf;
    /// The binary contents are the picture.
    type Result = Encoding;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverOf {
    pub file: FilePath,
    pub step: u32,
}

/// A file beside a video as WebVTT, which is in the binary contents.
pub enum ConvertSubtitles {}

impl Call for ConvertSubtitles {
    const NAME: &'static str = "media.convertSubtitles";
    type Params = SubtitlesOf;
    type Result = ();
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitlesOf {
    pub video: FilePath,
    /// See [`subtitles::Found::id`].
    pub id: u64,
}

pub fn register(services: &mut Services) {
    services.add::<Describe>(|task, file| {
        let alive = || task.alive();
        describe(&file.0, &alive).map(Answer::from)
    });
    services.add::<MeasureSound>(|task, file| {
        let alive = || task.alive();
        peaks(&file.0, &alive).map(Answer::from)
    });
    services.add::<TakeFrames>(|task, params| {
        let alive = || task.alive();
        let taken = frames(&params.file.0, &params.times, params.step, &alive)?;
        let mut bytes = Vec::new();
        let mut result = Vec::new();
        for frame in taken {
            bytes.extend_from_slice(&frame.picture.bytes);
            result.push(TakenFrame {
                time: frame.time,
                length: u32::try_from(frame.picture.bytes.len()).unwrap_or(0),
            });
        }
        Ok(Answer { result, bytes })
    });
    services.add::<TakeCover>(|task, params| {
        let alive = || task.alive();
        let picture = cover(&params.file.0, params.step, &alive)?;
        Ok(Answer {
            result: picture.encoding,
            bytes: picture.bytes,
        })
    });
    services.add::<ConvertSubtitles>(|task, params| {
        let text = subtitles::convert(&params.video.0, params.id, &|| task.alive())?;
        Ok(Answer {
            result: (),
            bytes: text.into_bytes(),
        })
    });
}

/// Size, codec, camera and the like, for `media.properties`.
pub fn add_properties(readers: &mut Readers) {
    readers.add(&[FileKind::Audio, FileKind::Video], properties::of_playable);
    readers.add(&[FileKind::Image], properties::of_picture);
}

/// A picture from a video.
pub struct Frame {
    pub time: f64,
    pub picture: Encoded,
}

/// Does what cannot be interrupted, such as asking for a folder, on a thread of its own.
/// Meanwhile the process says that it is alive. Fails with `offline` when it takes too long.
fn apart<T: Send + 'static>(
    alive: &dyn Fn(),
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ErrorInfo> {
    let (send, answer) = sync_channel(1);
    let thread = std::thread::Builder::new().name("apart".into());
    // Nobody listens any more when the answer comes too late.
    let started = thread.spawn(move || drop(send.send(work())));
    started.map_err(|error| ErrorInfo::from_io(&error))?;
    wait(&answer, PATIENCE, alive).map_err(|error| ErrorInfo::from_io(&error))
}

/// A file that has begun to answer.
struct Opened<'a> {
    path: &'a Path,
    alive: &'a dyn Fn(),
    source: Source<'a>,
    container: Option<Container>,
    /// The first bytes.
    head: Vec<u8>,
}

fn with_file<T>(
    path: &Path,
    alive: &dyn Fn(),
    work: impl FnOnce(&mut Opened) -> Result<T, ErrorInfo>,
) -> Result<T, ErrorInfo> {
    let trouble = Trouble::default();
    let source = Source::open(path, alive, trouble.clone())?;
    with_source((path, alive), source, &trouble, work)
}

/// A location that does not answer must not make a file count as damaged, whatever the
/// readers make of it.
fn with_source<T>(
    (path, alive): (&Path, &dyn Fn()),
    mut source: Source,
    trouble: &Trouble,
    work: impl FnOnce(&mut Opened) -> Result<T, ErrorInfo>,
) -> Result<T, ErrorInfo> {
    let mut head = Vec::with_capacity(HEAD);
    let read = source.by_ref().take(HEAD as u64).read_to_end(&mut head);
    let result = match read {
        Err(error) => Err(ErrorInfo::from_io(&error)),
        Ok(_) => work(&mut Opened {
            path,
            alive,
            container: Container::of(&head),
            head,
            source,
        }),
    };
    match trouble.take() {
        Some(trouble) => Err(trouble),
        None => result,
    }
}

/// What the parsers know. `None` for contents that belong to none of them.
fn parse(container: Container, file: &mut impl Contents, length: u64) -> Option<About> {
    let about = match container {
        Container::Mp4 => mp4::read(file, length),
        Container::Matroska => matroska::read(file, length),
        Container::Mpeg | Container::Aac => mpeg::read(file, length),
        Container::Flac => flac::read(file, 0),
        Container::Ogg => ogg::read(file, length),
        Container::Wave | Container::Avi => riff::read(container, file, length),
        Container::Asf => None,
    };
    about.map(|about| about.completed(length))
}

impl Opened<'_> {
    /// Fails with `unsupported` when nobody knows the format.
    fn about(&mut self) -> Result<About, ErrorInfo> {
        let length = self.source.len();
        let known = self
            .container
            .and_then(|container| parse(container, &mut self.source, length));
        match known {
            Some(about) if !about.is_incomplete() => Ok(about),
            None if self.is_text() => Err(ErrorCode::Unsupported.into()),
            known => match platform::describe(self.path, self.alive) {
                Ok(more) => Ok(known.unwrap_or_default().or(more).completed(length)),
                Err(error) => match known {
                    Some(about) if about.video.is_some() || about.audio.is_some() => Ok(about),
                    _ => Err(match self.container {
                        Some(Container::Asf) => error,
                        Some(_) => ErrorCode::Corrupt.into(),
                        // Nothing says that this is sound or video at all.
                        None if error.code == ErrorCode::Corrupt => ErrorCode::Unsupported.into(),
                        None => error,
                    }),
                },
            },
        }
    }

    /// A playlist may name addresses in a network, which Media Foundation would load.
    fn is_text(&self) -> bool {
        self.container.is_none() && crate::text::plain::sample(&self.head, false).is_some()
    }

    fn cover(&mut self, cover: Cover) -> Option<Vec<u8>> {
        match cover {
            Cover::At { start, length } => {
                reading::part(&mut self.source, start, length, LONGEST_COVER)
            }
            Cover::Bytes(bytes) => Some(bytes),
        }
    }
}

/// Size of a picture as it is shown.
fn size_of(picture: &[u8]) -> Option<(u32, u32)> {
    let format = Format::of(&picture[..picture.len().min(HEAD)])?;
    let header = headers::read(format, &mut Cursor::new(picture))?;
    Some(header.shown())
}

fn describe(path: &Path, alive: &dyn Fn()) -> Result<Described, ErrorInfo> {
    let mut described = with_file(path, alive, |file| {
        let about = file.about()?;
        let cover = about.cover.and_then(|cover| file.cover(cover));
        let (width, height) = about.video.as_ref().map_or((0, 0), |v| (v.width, v.height));
        Ok(Described {
            video: about.video.is_some(),
            width,
            height,
            duration_ms: about.duration_ms,
            cover: cover.and_then(|picture| size_of(&picture)),
            subtitles: vec![],
        })
    })?;
    if described.video {
        // The video can be played without them.
        described.subtitles = subtitles::list(path, alive).unwrap_or_default();
    }
    Ok(described)
}

fn peaks(path: &Path, alive: &dyn Fn()) -> Result<Vec<f32>, ErrorInfo> {
    let (duration, length, known) = with_file(path, alive, |file| {
        let about = file.about()?;
        if about.audio.is_none() {
            return Err(ErrorCode::Unsupported.into());
        }
        let duration = about.duration_ms;
        let length = file.source.len();
        let known = match file.container {
            // Symphonia would search them for anything that looks like MP3.
            None | Some(Container::Avi | Container::Asf) => Err(ErrorCode::Unsupported.into()),
            Some(_) => Decoded::open(&mut file.source, length)
                .and_then(|mut sound| waveform::measure(&mut sound, duration, length, alive)),
        };
        Ok((duration, length, known))
    })?;
    // Whoever knows the codec knows best what is wrong.
    known.or_else(|error| match error.code {
        ErrorCode::Unsupported => platform::peaks(path, (duration, length), alive),
        _ => platform::peaks(path, (duration, length), alive).map_err(|_| error),
    })
}

/// Equally far from each other. The first one lies at a tenth of the video, as the cover does.
fn times_of_key_frames(duration: f64) -> Vec<f64> {
    let count = (duration / 1000.0).floor().clamp(1.0, 5.0);
    let at = |number: u32| duration * (f64::from(number) + 0.5) / count;
    (0..count as u32).map(at).collect()
}

fn frames(
    path: &Path,
    times: &[f64],
    step: u32,
    alive: &dyn Fn(),
) -> Result<Vec<Frame>, ErrorInfo> {
    let about = with_file(path, alive, |file| file.about())?;
    if about.video.is_none() {
        return Ok(vec![]);
    }
    let usual = times_of_key_frames(about.duration_ms);
    let times = if times.is_empty() { &usual } else { times };
    let times = &times[..times.len().min(MOST_FRAMES)];
    let mut frames = platform::frames(path, times, step, alive)?;
    // Two times may lead to the same picture.
    frames.dedup_by(|a, b| a.time == b.time);
    Ok(frames)
}

fn cover(path: &Path, step: u32, alive: &dyn Fn()) -> Result<Encoded, ErrorInfo> {
    let (inside, time) = with_file(path, alive, |file| {
        let about = file.about()?;
        let inside = about.cover.and_then(|cover| file.cover(cover));
        let time = about.video.map(|_| about.duration_ms / 10.0);
        Ok((inside, time))
    })?;
    if let Some(time) = time {
        let frame = platform::frames(path, &[time], step, alive);
        match (frame.map(|mut frames| frames.pop()), &inside) {
            (Ok(Some(frame)), _) => return Ok(frame.picture),
            // A codec is missing; the file may have a picture for this.
            (_, Some(_)) => {}
            (Err(error), None) => return Err(error),
            (Ok(None), None) => {}
        }
    }
    from_memory(&inside.ok_or(ErrorCode::Unsupported)?, step)
}
