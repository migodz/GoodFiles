//! Preview of sound and video: `Preview::Media`, `media.waveform` and `media.keyFrames`.
//!
//! Only `isolated` reads the contents. It runs in the separate process, and this side checks
//! what comes back. The addresses are answered by `pictures`, which knows the files behind them
//! and keeps their pictures.

mod contents;
pub mod isolated;
mod kept;

use crate::Media;
use crate::extract::of_file;
use crate::pictures::isolated::Encoding;
use crate::pictures::turns::{Flights, Turns};
use crate::pictures::{Key, Missing, Pictures, Stored, Version, key_of, may_read};
use crate::source::{PATIENCE, only_in_cloud};
pub use contents::{Container, media_type};
use gf_contracts::media::{
    GetKeyFrames, GetWaveform, KeyFrame, KeyFrames, Preview, Subtitles, VisualInfo, Waveform,
};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{Builder, CancelToken, Context, Result};
use gf_worker::{Failure, FilePath, Profile, Workers};
use isolated::{
    ConvertSubtitles, CoverOf, Describe, Described, FramesOf, MeasureSound, PARTS, SubtitlesOf,
    TakeCover, TakeFrames, TakenFrame,
};
use kept::Kept;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

/// Longer side of a frame. The panel shows them 60 pixels wide.
pub const FRAME: u32 = 320;
/// As promised in the contract.
const WAVEFORMS_AT_ONCE: usize = 4;
/// Everything else is asked for one file at a time.
const OTHERS_AT_ONCE: usize = 2;
/// Some screens of a gallery. Together 4 MB.
const MOST_WAVEFORMS: usize = 2000;
const MOST_FRAME_LISTS: usize = 500;
/// Between two looks at whether a request was cancelled.
const LOOK: Duration = Duration::from_millis(50);

pub struct Playback {
    measuring: Workers,
    others: Workers,
    turns: Turns,
    flights: Flights<Key, Peaks>,
    waveforms: Kept<Peaks>,
    /// When the frames of a video were taken.
    frames: Kept<Vec<u32>>,
    pub taking: Flights<(Key, u32), std::result::Result<Arc<Stored>, Missing>>,
}

/// Also remembers that a file has none.
type Peaks = std::result::Result<Arc<Vec<f32>>, ErrorCode>;

/// A picture that belongs to a sound or a video.
#[derive(Debug, Clone, Copy)]
pub enum Taken {
    Cover,
    /// Milliseconds from the beginning.
    Frame(u32),
}

pub fn register(media: &Arc<Media>, builder: &mut Builder) {
    let this = media.clone();
    builder.command::<GetWaveform>(move |context, params| {
        let path = context.path_of(&params.item)?;
        this.requests.run(context, params.request, |cancel| {
            this.playback.waveform(context, &path, cancel)
        })
    });
    let this = media.clone();
    builder.command::<GetKeyFrames>(move |context, params| {
        let path = context.path_of(&params.item)?;
        this.requests.run(context, params.request, |cancel| {
            let playback = &this.playback;
            playback.key_frames(context, &this.pictures, &path, cancel)
        })
    });
}

/// The version of a file, asked for on a thread that nobody has to wait for.
fn look(path: &Path, cancel: &CancelToken) -> Result<Version> {
    if !may_read(path) {
        return Err(ErrorCode::Unsupported.into());
    }
    let (send, answer) = sync_channel(1);
    let owned = path.to_owned();
    let ask = move || {
        let metadata = std::fs::metadata(&owned).map_err(|error| ErrorInfo::from_io(&error));
        let _ = send.send(metadata.and_then(|metadata| {
            if only_in_cloud(&metadata) {
                Err(ErrorCode::OnlyInCloud.into())
            } else if metadata.is_file() {
                Ok(Version::of(&metadata))
            } else {
                Err(ErrorCode::Unsupported.into())
            }
        }));
    };
    let started = std::thread::Builder::new().name("look".into()).spawn(ask);
    started.map_err(|error| ErrorInfo::from_io(&error))?;
    let begun = Instant::now();
    loop {
        cancel.check()?;
        match answer.recv_timeout(LOOK) {
            Ok(result) => return result,
            Err(RecvTimeoutError::Timeout) if begun.elapsed() < PATIENCE => {}
            Err(RecvTimeoutError::Timeout) => return Err(ErrorCode::Offline.into()),
            Err(RecvTimeoutError::Disconnected) => return Err(ErrorCode::Internal.into()),
        }
    }
}

impl Playback {
    pub fn new(program: Option<PathBuf>) -> Self {
        let workers = |most| {
            let workers = Workers::new(Profile::Files, most);
            match &program {
                Some(program) => workers.program(program.clone()),
                None => workers,
            }
        };
        Self {
            measuring: workers(WAVEFORMS_AT_ONCE),
            others: workers(OTHERS_AT_ONCE),
            turns: Turns::new(WAVEFORMS_AT_ONCE),
            flights: Flights::default(),
            waveforms: Kept::with_room(MOST_WAVEFORMS),
            frames: Kept::with_room(MOST_FRAME_LISTS),
            taking: Flights::default(),
        }
    }

    pub fn preview(
        &self,
        pictures: &Pictures,
        path: &Path,
        cancel: &CancelToken,
    ) -> Result<Preview> {
        let version = look(path, cancel)?;
        let file = FilePath::from(path);
        let answer = self.others.call::<Describe>(&file, cancel);
        let described = answer
            .map_err(|failure| of_file(failure).at(path.to_string_lossy()))?
            .result;
        let described = described.checked().ok_or(ErrorCode::Corrupt)?;
        let addresses = pictures
            .address(path, version, None)
            .ok_or(ErrorCode::Internal)?;
        let size = match described.video {
            true => Some((described.width, described.height)),
            false => described.cover,
        };
        let cover = size.map(|(width, height)| VisualInfo {
            url: Some(addresses.cover()),
            width,
            height,
            duration_ms: None,
            approximate: false,
        });
        let subtitles = described.subtitles.into_iter().map(|found| Subtitles {
            url: addresses.subtitles(found.id),
            name: found.name,
            language: found.language,
            cues: found.cues,
        });
        Ok(Preview::Media {
            url: addresses.file(),
            video: described.video,
            width: described.width,
            height: described.height,
            duration_ms: described.duration_ms,
            cover,
            subtitles: subtitles.collect(),
        })
    }

    fn waveform(&self, context: &Context, path: &Path, cancel: &CancelToken) -> Result<Waveform> {
        let version = look(path, cancel)?;
        let peaks = match self.waveforms.get(path, version) {
            Some(known) => known,
            None => self.measure(context, path, version, cancel)?,
        };
        let peaks = peaks.map_err(|code| ErrorInfo::from(code).at(path.to_string_lossy()))?;
        Ok(Waveform {
            peaks: peaks.to_vec(),
        })
    }

    fn measure(
        &self,
        context: &Context,
        path: &Path,
        version: Version,
        cancel: &CancelToken,
    ) -> Result<Peaks> {
        let gone = || cancel.is_cancelled();
        // Of this request alone; whoever waits for the same file tries again.
        let failed = Cell::new(None);
        let measured = self.flights.share(key_of(path), &gone, &|| {
            let _turn = self.turns.take(context.arrived_ms(), &gone)?;
            let file = FilePath::from(path);
            let peaks = match self.measuring.call::<MeasureSound>(&file, cancel) {
                Ok(answer) => peaks_of(answer.result),
                Err(Failure::Cancelled) => return None,
                Err(failure) => {
                    let error = of_file(failure);
                    // Others may pass.
                    if !matches!(error.code, ErrorCode::Corrupt | ErrorCode::Unsupported) {
                        failed.set(Some(error));
                        return None;
                    }
                    Err(error.code)
                }
            };
            self.waveforms.keep(path, version, peaks.clone());
            Some(peaks)
        });
        match (measured, failed.take()) {
            (Some(measured), _) => Ok(measured),
            (None, Some(error)) => Err(error.at(path.to_string_lossy())),
            (None, None) => Err(ErrorCode::Cancelled.into()),
        }
    }

    fn key_frames(
        &self,
        context: &Context,
        pictures: &Pictures,
        path: &Path,
        cancel: &CancelToken,
    ) -> Result<KeyFrames> {
        let version = look(path, cancel)?;
        let times = match self.frames.get(path, version) {
            Some(known) => known,
            None => {
                let params = FramesOf {
                    file: path.into(),
                    times: vec![],
                    step: FRAME,
                };
                let answer = self.others.call::<TakeFrames>(&params, cancel);
                let answer =
                    answer.map_err(|failure| of_file(failure).at(path.to_string_lossy()))?;
                let frames = split(&answer.result, &answer.bytes).ok_or(ErrorCode::Corrupt)?;
                let mut times = Vec::with_capacity(frames.len());
                for (time, bytes) in frames {
                    pictures.keep_frame(context, (path, version), time, bytes.to_owned());
                    times.push(time);
                }
                self.frames.keep(path, version, times.clone());
                times
            }
        };
        let addresses = pictures
            .address(path, version, None)
            .ok_or(ErrorCode::Internal)?;
        let item = |time| KeyFrame {
            time_ms: f64::from(time),
            url: addresses.frame(time),
        };
        Ok(KeyFrames {
            items: times.into_iter().map(item).collect(),
        })
    }

    /// Not cancelled: a process that is ended costs more than the rest of the work, and the
    /// result is kept.
    pub fn take(
        &self,
        path: &Path,
        what: Taken,
        step: u32,
    ) -> std::result::Result<Stored, Failure> {
        let cancel = CancelToken::new();
        let file = FilePath::from(path);
        let (encoding, bytes) = match what {
            Taken::Cover => {
                let cover = CoverOf { file, step };
                let answer = self.others.call::<TakeCover>(&cover, &cancel)?;
                (answer.result, answer.bytes)
            }
            Taken::Frame(time) => {
                let times = vec![f64::from(time)];
                let frame = FramesOf { file, times, step };
                let answer = self.others.call::<TakeFrames>(&frame, &cancel)?;
                if answer.result.is_empty() {
                    return Err(Failure::Refused(ErrorCode::NotFound.into()));
                }
                (Encoding::Jpeg, answer.bytes)
            }
        };
        let begins_well = match encoding {
            Encoding::Jpeg => is_jpeg(&bytes),
            Encoding::Png => bytes.starts_with(b"\x89PNG"),
        };
        if !begins_well {
            return Err(Failure::Crashed);
        }
        Ok(Stored { encoding, bytes })
    }

    pub fn subtitles(
        &self,
        video: &Path,
        id: u64,
        cancel: &CancelToken,
    ) -> std::result::Result<Vec<u8>, Failure> {
        let video = FilePath::from(video);
        let answer = self
            .others
            .call::<ConvertSubtitles>(&SubtitlesOf { video, id }, cancel)?;
        Ok(answer.bytes)
    }
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF])
}

impl Described {
    /// `None` for an answer that makes no sense.
    fn checked(self) -> Option<Self> {
        let has_size = |(width, height): (u32, u32)| width > 0 && height > 0;
        let sound = self.duration_ms.is_finite()
            && self.duration_ms >= 0.0
            && self.cover.is_none_or(has_size);
        sound.then_some(self)
    }
}

fn peaks_of(peaks: Vec<f32>) -> Peaks {
    let sound = peaks.len() == PARTS && peaks.iter().all(|peak| (0.0..=1.0).contains(peak));
    if sound {
        Ok(Arc::new(peaks))
    } else {
        Err(ErrorCode::Corrupt)
    }
}

/// Time and contents of each picture. `None` for an answer that makes no sense.
fn split<'a>(frames: &[TakenFrame], bytes: &'a [u8]) -> Option<Vec<(u32, &'a [u8])>> {
    let mut rest = bytes;
    let mut all = Vec::with_capacity(frames.len());
    for frame in frames {
        let (picture, next) = rest.split_at_checked(frame.length as usize)?;
        rest = next;
        let fits = (0.0..=f64::from(u32::MAX)).contains(&frame.time);
        if !fits || !is_jpeg(picture) {
            return None;
        }
        all.push((frame.time.round() as u32, picture));
    }
    Some(all)
}

/// Files that `tests/playback/make.py` makes.
#[cfg(test)]
pub fn folder() -> PathBuf {
    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/playback").into()
}

#[cfg(test)]
pub fn sample(name: &str) -> Vec<u8> {
    std::fs::read(folder().join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_that_make_no_sense_are_refused() {
        assert!(peaks_of(vec![0.5; PARTS]).is_ok());
        assert!(peaks_of(vec![0.5; PARTS - 1]).is_err());
        for wrong in [f32::NAN, -0.1, 1.1, f32::INFINITY] {
            let mut peaks = vec![0.5; PARTS];
            peaks[7] = wrong;
            assert!(peaks_of(peaks).is_err(), "{wrong}");
        }
        let jpeg = [0xFF, 0xD8, 0xFF, 0];
        let both = [jpeg, jpeg].concat();
        let frame = |time, length| TakenFrame { time, length };
        let found = split(&[frame(499.6, 4), frame(1500.0, 4)], &both).unwrap();
        assert_eq!(found, [(500, &jpeg[..]), (1500, &jpeg[..])]);
        assert!(split(&[frame(0.0, 5)], &jpeg).is_none());
        assert!(split(&[frame(0.0, 4), frame(1.0, 2)], &both).is_none());
        assert!(split(&[frame(f64::NAN, 4)], &jpeg).is_none());
        assert!(split(&[frame(-1.0, 4)], &jpeg).is_none());
        assert!(split(&[frame(0.0, 4)], b"text").is_none());
    }
}
