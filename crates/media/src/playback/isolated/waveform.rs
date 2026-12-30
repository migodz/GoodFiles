//! How loud a sound is over its duration.
//!
//! Sounds of up to ten minutes are decoded completely. Of longer ones, and of large videos,
//! three pieces of every part are decoded, together ten minutes: 1.5 of the 9 seconds that a
//! part of an hour has. A peak is then the loudest value of these pieces and never too high.
//! Something like speech is then 0.04 too low on average, see the test
//! `the_pieces_of_a_long_sound_tell_its_shape`; a single short bang may be missed.

use super::reading::Contents;
use gf_contracts::{ErrorCode, ErrorInfo};
use std::io::{self, Read, Seek, SeekFrom};
use std::thread::ThreadId;
use std::time::{Duration, Instant};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::common::Limit;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};

/// As the contract promises.
pub const PARTS: usize = 400;

/// So much is decoded, and so much is read.
const MOST_MS: f64 = 600_000.0;
const MOST_BYTES: f64 = 200.0 * 1024.0 * 1024.0;
/// Of each part, when it is not decoded completely.
const PIECES: usize = 3;
const SHORTEST_PIECE_MS: f64 = 50.0;
/// A location that is slow gives fewer pieces, once there are enough for a shape.
const ENOUGH_TIME: Duration = Duration::from_secs(6);
const ENOUGH_PIECES: usize = 64;
/// Nobody waits longer.
const LONGEST_WORK: Duration = Duration::from_secs(120);
/// In a row, after which the rest is not worth trying.
const MOST_DAMAGED: usize = 200;

/// Some samples one after another, as a decoder returns them.
pub struct Heard {
    /// Where they begin, in milliseconds.
    pub time: f64,
    /// Of one channel, in a second.
    pub rate: f64,
    pub channels: usize,
    /// The channels take turns.
    pub samples: Vec<f32>,
}

/// Something that decodes sound.
pub trait Sound {
    /// `None` at the end.
    fn next(&mut self) -> Result<Option<Heard>, ErrorInfo>;
    /// Goes near this time, in milliseconds. `false` when that is not possible.
    fn seek(&mut self, time: f64) -> bool;
}

/// `duration` is what the file says, or 0, and `length` the bytes that it has.
pub fn measure(
    sound: &mut dyn Sound,
    duration: f64,
    length: u64,
    alive: &dyn Fn(),
) -> Result<Vec<f32>, ErrorInfo> {
    let share = (MOST_MS / duration).min(MOST_BYTES / length.max(1) as f64);
    let peaks = if duration > 0.0 && share < 1.0 {
        in_pieces(sound, duration, share, alive)?
    } else {
        completely(sound, alive)?
    };
    // More decimals only make the answer longer.
    let shown = |peak: f32| (peak.clamp(0.0, 1.0) * 1000.0).round() / 1000.0;
    Ok(peaks.into_iter().map(shown).collect())
}

/// Loudest values of short and equal lengths of time. The length is doubled when there are
/// too many, so that nothing has to be known about the duration.
struct Steps {
    each: f64,
    peaks: Vec<f32>,
}

const MOST_STEPS: usize = 1 << 16;

impl Steps {
    fn add(&mut self, heard: &Heard) {
        let frames = heard.samples.chunks_exact(heard.channels.max(1));
        for (at, frame) in frames.enumerate() {
            let time = heard.time + at as f64 * 1000.0 / heard.rate;
            // Encoders put silence before the beginning.
            if !(0.0..1e12).contains(&time) {
                continue;
            }
            while time / self.each >= MOST_STEPS as f64 {
                self.each *= 2.0;
                let pairs = self.peaks.chunks(2);
                self.peaks = pairs.map(loudest).collect();
            }
            let step = (time / self.each) as usize;
            if step >= self.peaks.len() {
                self.peaks.resize(step + 1, 0.0);
            }
            self.peaks[step] = self.peaks[step].max(loudest(frame));
        }
    }

    fn parts(&self) -> Vec<f32> {
        let count = self.peaks.len();
        let part = |part: usize| {
            let first = part * count / PARTS;
            let end = ((part + 1) * count).div_ceil(PARTS);
            loudest(self.peaks.get(first..end).unwrap_or_default())
        };
        (0..PARTS).map(part).collect()
    }
}

/// What is not a number never wins.
fn loudest(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |peak: f32, s| peak.max(s.abs()))
}

fn completely(sound: &mut dyn Sound, alive: &dyn Fn()) -> Result<Vec<f32>, ErrorInfo> {
    let began = Instant::now();
    let mut steps = Steps {
        each: 1.0,
        peaks: Vec::new(),
    };
    while let Some(heard) = sound.next()? {
        alive();
        steps.add(&heard);
        if began.elapsed() > LONGEST_WORK {
            return Err(ErrorCode::TooLarge.into());
        }
    }
    if steps.peaks.is_empty() {
        return Err(ErrorCode::Corrupt.into());
    }
    Ok(steps.parts())
}

fn in_pieces(
    sound: &mut dyn Sound,
    duration: f64,
    share: f64,
    alive: &dyn Fn(),
) -> Result<Vec<f32>, ErrorInfo> {
    let began = Instant::now();
    let part = duration / PARTS as f64;
    let piece = (part * share / PIECES as f64).max(SHORTEST_PIECE_MS);
    let mut peaks = vec![None::<f32>; PARTS];
    // In an order in which every beginning is spread over the whole duration.
    let mut order: Vec<_> = (0..PARTS).collect();
    order.sort_by_key(|&part| (part as u16).reverse_bits());
    let all = (0..PIECES).flat_map(|piece| order.iter().map(move |&part| (piece, part)));
    for (count, (number, place)) in all.enumerate() {
        alive();
        let work = began.elapsed();
        if work > ENOUGH_TIME && count >= ENOUGH_PIECES || work > LONGEST_WORK {
            break;
        }
        let middle = (number as f64 + 0.5) / PIECES as f64;
        let start = ((place as f64 + middle) * part - piece / 2.0).max(0.0);
        if !sound.seek(start) {
            continue;
        }
        // A piece has at most a few hundred packets, unless something is wrong.
        for _ in 0..2000 {
            let Some(heard) = sound.next()? else {
                break;
            };
            alive();
            // A jump may miss its aim; what is heard counts where it belongs.
            let belongs = heard.time / part;
            if belongs >= 0.0
                && let Some(peak) = peaks.get_mut(belongs as usize)
            {
                *peak = Some(peak.unwrap_or(0.0).max(loudest(&heard.samples)));
            }
            if heard.time >= start + piece {
                break;
            }
        }
    }
    let known: Vec<_> = (0..PARTS).filter(|&part| peaks[part].is_some()).collect();
    if known.is_empty() {
        return Err(ErrorCode::Corrupt.into());
    }
    let nearest = |part: usize| {
        let near = known.iter().min_by_key(|known| known.abs_diff(part));
        near.and_then(|&near| peaks[near]).unwrap_or(0.0)
    };
    Ok((0..PARTS).map(nearest).collect())
}

/// Symphonia wants a source that could go to another thread. This one never does: it is used
/// inside of one call, on the thread that made it.
struct Here<'a, F> {
    file: &'a mut F,
    length: u64,
    thread: ThreadId,
}

// SAFETY: The file is only reached through `file`, which refuses every other thread. Dropping
// a reference does nothing, on whatever thread.
unsafe impl<F> Send for Here<'_, F> {}
// SAFETY: What a shared reference offers are the length and constants.
unsafe impl<F> Sync for Here<'_, F> {}

impl<F> Here<'_, F> {
    fn file(&mut self) -> io::Result<&mut F> {
        if std::thread::current().id() == self.thread {
            Ok(self.file)
        } else {
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}

impl<F: Contents> Read for Here<'_, F> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        self.file()?.read(into)
    }
}

impl<F: Contents> Seek for Here<'_, F> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file()?.seek(to)
    }
}

impl<F: Contents> MediaSource for Here<'_, F> {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.length)
    }
}

/// The first sound of a file whose codec Symphonia knows.
pub struct Decoded<'a> {
    format: Box<dyn FormatReader + 'a>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    unit: TimeBase,
    damaged: usize,
}

fn refused(error: &Error) -> ErrorInfo {
    match error {
        Error::Unsupported(_) => ErrorCode::Unsupported.into(),
        _ => ErrorCode::Corrupt.into(),
    }
}

impl<'a> Decoded<'a> {
    /// Fails with `unsupported` when another decoder may do better.
    pub fn open(file: &'a mut impl Contents, length: u64) -> Result<Self, ErrorInfo> {
        file.rewind().map_err(|error| ErrorInfo::from_io(&error))?;
        let here = Here {
            file,
            length,
            thread: std::thread::current().id(),
        };
        let stream = MediaSourceStream::new(Box::new(here), Default::default());
        // Covers are of no use here.
        let tags = MetadataOptions::default()
            .limit_tag_bytes(Limit::Maximum(1 << 16))
            .limit_visual_bytes(Limit::Maximum(1 << 16));
        let probe = symphonia::default::get_probe();
        let format = probe
            .probe(&Hint::new(), stream, FormatOptions::default(), tags)
            .map_err(|error| refused(&error))?;
        let unsupported = || ErrorInfo::from(ErrorCode::Unsupported);
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(unsupported)?;
        let codec = track.codec_params.as_ref().and_then(|codec| codec.audio());
        let codecs = symphonia::default::get_codecs();
        let decoder = codecs
            .make_audio_decoder(
                codec.ok_or_else(unsupported)?,
                &AudioDecoderOptions::default(),
            )
            .map_err(|error| refused(&error))?;
        Ok(Self {
            track: track.id,
            unit: track.time_base.ok_or_else(unsupported)?,
            decoder,
            format,
            damaged: 0,
        })
    }
}

impl Sound for Decoded<'_> {
    fn next(&mut self) -> Result<Option<Heard>, ErrorInfo> {
        while self.damaged < MOST_DAMAGED {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                // A file that breaks off is heard up to there. A location that does not
                // answer is noticed by the source.
                Ok(None) | Err(Error::IoError(_) | Error::ResetRequired) => return Ok(None),
                Err(_) => {
                    self.damaged += 1;
                    continue;
                }
            };
            if packet.track_id != self.track {
                continue;
            }
            let Ok(decoded) = self.decoder.decode(&packet) else {
                self.damaged += 1;
                continue;
            };
            self.damaged = 0;
            let time = self.unit.calc_time_saturating(packet.pts);
            let mut samples = Vec::new();
            decoded.copy_to_vec_interleaved::<f32>(&mut samples);
            return Ok(Some(Heard {
                time: time.as_secs_f64() * 1000.0,
                rate: f64::from(decoded.spec().rate().max(1)),
                channels: decoded.num_planes(),
                samples,
            }));
        }
        Ok(None)
    }

    fn seek(&mut self, time: f64) -> bool {
        let Some(time) = Time::try_from_secs_f64(time / 1000.0) else {
            return false;
        };
        let to = SeekTo::Time {
            time,
            track_id: Some(self.track),
        };
        self.decoder.reset();
        self.damaged = 0;
        self.format.seek(SeekMode::Coarse, to).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 1000.0;
    /// Milliseconds, and samples, of one packet.
    const PACKET: usize = 26;

    /// Somebody who speaks: syllables of different loudness, with pauses, and a voice that
    /// rises and falls over minutes.
    struct Speech {
        at: usize,
        end: usize,
        decoded: usize,
    }

    impl Speech {
        fn of(minutes: usize) -> Self {
            Self {
                at: 0,
                end: minutes * 60_000,
                decoded: 0,
            }
        }

        fn sample(time: usize) -> f32 {
            let random = |number: usize| {
                let number = (number as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                ((number ^ number >> 31).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 40) as f32
                    / (1 << 24) as f32
            };
            let pause = random(time / 1500 + 1_000_000) < 0.2;
            let syllable = if pause {
                0.02
            } else {
                0.4 + 0.6 * random(time / 200)
            };
            let voice = 0.6 + 0.4 * (time as f32 / 400_000.0).sin();
            let wave = if time.is_multiple_of(2) { 1.0 } else { -1.0 };
            syllable * voice * wave
        }
    }

    impl Sound for Speech {
        fn next(&mut self) -> Result<Option<Heard>, ErrorInfo> {
            if self.at >= self.end {
                return Ok(None);
            }
            let start = self.at;
            self.at = (start + PACKET).min(self.end);
            self.decoded += self.at - start;
            Ok(Some(Heard {
                time: start as f64,
                rate: RATE,
                channels: 1,
                samples: (start..self.at).map(Self::sample).collect(),
            }))
        }

        /// Hits the beginning of a packet.
        fn seek(&mut self, time: f64) -> bool {
            self.at = time as usize / PACKET * PACKET;
            true
        }
    }

    #[test]
    fn the_pieces_of_a_long_sound_tell_its_shape() {
        for minutes in [20, 60, 240] {
            let duration = (minutes * 60_000) as f64;
            let whole = completely(&mut Speech::of(minutes), &|| {}).unwrap();
            let mut speech = Speech::of(minutes);
            let pieces = measure(&mut speech, duration, 1, &|| {}).unwrap();
            // Little more than ten minutes.
            assert!(speech.decoded < 800_000, "{}", speech.decoded);
            let below: Vec<_> = whole.iter().zip(&pieces).map(|(a, b)| a - b).collect();
            assert!(below.iter().all(|&below| below > -0.01));
            let average = below.iter().sum::<f32>() / PARTS as f32;
            let most = below.iter().copied().fold(0.0, f32::max);
            println!("{minutes} minutes: {average:.3} too low, at most {most:.3}");
            assert!(average < 0.05, "{minutes}: {average}");
        }
    }

    #[test]
    fn a_short_sound_is_heard_completely() {
        let mut speech = Speech::of(3);
        measure(&mut speech, 180_000.0, 1, &|| {}).unwrap();
        assert_eq!(speech.decoded, 180_000);
        // Also without knowing how long it is.
        let peaks = measure(&mut Speech::of(3), 0.0, 1, &|| {}).unwrap();
        assert_eq!(peaks.len(), PARTS);
        assert!(peaks.iter().all(|&peak| peak > 0.0));
        let nothing = measure(&mut Speech::of(0), 0.0, 1, &|| {});
        assert_eq!(nothing.err().unwrap().code, ErrorCode::Corrupt);
    }
}
