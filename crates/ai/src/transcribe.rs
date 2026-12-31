//! Writes down what is said in a recording, part by part.
//!
//! Services tell wrong times, write text where nobody speaks and sometimes repeat a sentence
//! without end. So the times are put in order here, silence is neither sent nor believed, and
//! repetitions are cut.

use crate::asking::line;
use crate::job::{Item, Job};
use crate::model::{Heard, Sound};
use crate::transcripts::{Recording, Transcripts};
use gf_contracts::ai::{AiUpdate, ModelPlace, SpokenText, Transcript};
use gf_contracts::{ErrorCode, FileKind, ItemRef};
use gf_runtime::{Context, Result};
use std::sync::Arc;

/// Short, so that the first text is there soon and a slow connection sends it in time. Longer
/// parts would hardly help, because models listen to half a minute at a time.
const PART_MS: f64 = 60_000.0;
/// Longer than meetings and lectures. A recording of a whole day is mostly there by mistake, and
/// would cost much money and hours of time.
const LONGEST_MS: f64 = 3.0 * 3_600_000.0;
/// Shorter sounds hold no word, and services refuse them.
const SHORTEST: usize = SECOND / 5;

/// Samples.
const SECOND: usize = 16_000;
const WINDOW: usize = SECOND / 10;
const WINDOW_MS: f64 = 100.0;
/// Loudness, as a root mean square, up to which nothing can be heard: about -60 dB.
const SILENT: u64 = 30;
/// Times of services are wrong by this much.
const MARGIN_MS: f64 = 500.0;

/// Nobody speaks more characters in a second.
const FASTEST: f64 = 40.0;
/// How often in a row the same can be said.
const REPEATED: usize = 3;

/// Returns whether the recording is longer than what was written down.
pub fn transcribe(
    job: &Job,
    item: &ItemRef,
    place: ModelPlace,
    kept: &Arc<Transcripts>,
) -> Result<bool> {
    let item = job.item(item)?;
    if item.kind == FileKind::Folder {
        return Err(ErrorCode::Unsupported.into());
    }
    let look = || {
        let (path, closed) = (item.path.clone(), job.closed.clone());
        job.wait(move |_: &Context| Recording::at(&path, &closed), || {})
    };
    let recording = look()?;
    // What an attempt that failed has paid for already.
    let mut begun = kept.begun(&recording, place).unwrap_or_default();
    if !begun.segments.is_empty() {
        let segments = begun.segments.clone();
        (job.report)(AiUpdate::Transcript { segments });
    }
    let unchanged = || {
        let same = look()? == recording;
        if same {
            Ok(())
        } else {
            Err(ErrorCode::Changed.into())
        }
    };
    let done = go_on(job, &item, &unchanged, &mut begun).and_then(|truncated| {
        let transcript = Transcript {
            place,
            segments: begun.segments.clone(),
            until_ms: truncated.then_some(begun.start),
        };
        let (kept, recording) = (kept.clone(), recording.clone());
        job.wait(move |_| kept.keep(&recording, &transcript), || {})?;
        Ok(truncated)
    });
    if let Err(error) = &done {
        use ErrorCode::{Cancelled, Changed, Excluded};
        // One that did not get anywhere must not take the place of another.
        if begun.start > 0.0 && ![Cancelled, Changed, Excluded].contains(&error.code) {
            kept.remember(recording, place, begun);
        }
    }
    done
}

/// What is written down of a recording, up to `start`.
#[derive(Default)]
pub struct Begun {
    segments: Vec<SpokenText>,
    start: f64,
    /// Nothing is left to hear. Then this is what `go_on` returned.
    ended: Option<bool>,
}

/// Returns whether the recording is longer than what was written down.
fn go_on(
    job: &Job,
    item: &Item,
    unchanged: &dyn Fn() -> Result<()>,
    begun: &mut Begun,
) -> Result<bool> {
    loop {
        if let Some(truncated) = begun.ended {
            unchanged()?;
            return Ok(truncated);
        }
        let start = begun.start;
        let sound = job.sound(item, start, PART_MS)?;
        unchanged()?;
        let end = sound.end_ms;
        // `>` is false for what is no number.
        if !(end > start && end <= start + PART_MS + 1.0) {
            return Err(ErrorCode::Internal.into());
        }
        let wav = decode(&sound.data).ok_or(ErrorCode::Internal)?;
        let loud = Loudness::of(&wav).ok_or(ErrorCode::Internal)?;
        if loud.between(0.0, end - start) {
            let heard = job.hear(&Sound {
                wav: &wav,
                base64: &sound.data,
            })?;
            let new = arrange(heard, start, end, &loud, &begun.segments);
            if !new.is_empty() {
                begun.segments.extend_from_slice(&new);
                (job.report)(AiUpdate::Transcript { segments: new });
            }
        }
        begun.start = end;
        if sound.last {
            begun.ended = Some(false);
        } else if end >= LONGEST_MS {
            begun.ended = Some(true);
        }
    }
}

/// Puts what was heard between `start` and `end` in order, so that nothing overlaps. `before` is
/// what was said until then.
fn arrange(
    heard: Vec<Heard>,
    start: f64,
    end: f64,
    loud: &Loudness,
    before: &[SpokenText],
) -> Vec<SpokenText> {
    let length = end - start;
    let begins = |heard: &Heard| heard.start_ms.filter(|at| (0.0..length).contains(at));
    let starts: Vec<_> = heard.iter().map(begins).collect();
    let mut all: Vec<SpokenText> = vec![];
    let mut now = 0.0;
    let mut room = (length / 1_000.0 * FASTEST) as usize + 100;
    for (index, heard) in heard.into_iter().enumerate() {
        let from = starts[index].map_or(now, |at| at.max(now));
        let next = starts.get(index + 1).copied().flatten();
        let next = next.filter(|next| *next > from).unwrap_or(length);
        let told = heard.end_ms.filter(|to| *to > from);
        let to = told.map_or(next, |to| to.min(next));
        let certain = starts[index].is_some() && told.is_some();
        if certain && !loud.between(from - MARGIN_MS, to + MARGIN_MS) {
            continue;
        }
        if room == 0 {
            break;
        }
        let text = line(&without_loops(&heard.text), room);
        // Many tiny segments are no speech either.
        room = room.saturating_sub(text.chars().count() + 10);
        let last = before.iter().chain(&all).rev().take(REPEATED);
        if text.is_empty() || last.filter(|last| last.text == text).count() == REPEATED {
            continue;
        }
        match all.last_mut().filter(|_| to - from < 1.0) {
            // There is no time left for it.
            Some(last) => {
                last.text.push(' ');
                last.text.push_str(&text);
            }
            None => all.push(SpokenText {
                start_ms: start + from,
                end_ms: (start + to).min(end),
                text,
            }),
        }
        now = to;
    }
    all
}

/// Shortens what is repeated many times without anything in between.
fn without_loops(text: &str) -> String {
    const LONGEST_UNIT: usize = 60;
    // More cannot be said in one part.
    let text: Vec<char> = text.chars().take(5_000).collect();
    let mut short = String::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let repeated = (1..=LONGEST_UNIT.min(rest.len())).find_map(|unit| {
            let first = &rest[..unit];
            // Numbers can have many equal digits.
            if !first.iter().any(|c| c.is_alphabetic()) {
                return None;
            }
            let count = rest.chunks(unit).take_while(|next| *next == first).count();
            (count > REPEATED && count * unit >= 24).then_some((unit, count))
        });
        let (unit, count) = repeated.unwrap_or((1, 1));
        short.extend(&rest[..unit * count.min(REPEATED)]);
        at += unit * count;
    }
    short
}

/// Where something can be heard, by tenths of a second.
struct Loudness(Vec<bool>);

impl Loudness {
    /// `None` when it is no WAV file.
    fn of(wav: &[u8]) -> Option<Self> {
        if wav.get(..4)? != b"RIFF" || wav.get(8..12)? != b"WAVE" {
            return None;
        }
        let mut chunks = &wav[12..];
        let samples = loop {
            let (head, rest) = chunks.split_at_checked(8)?;
            let length = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
            if &head[..4] == b"data" {
                break &rest[..length.min(rest.len())];
            }
            chunks = rest.get(length.checked_add(length % 2)?..)?;
        };
        if samples.len() < SHORTEST * 2 {
            return Some(Self(vec![]));
        }
        let is_loud = |window: &[u8]| {
            let samples = window.as_chunks::<2>().0;
            let square =
                |sample: &[u8; 2]| u64::from(i16::from_le_bytes(*sample).unsigned_abs()).pow(2);
            samples.iter().map(square).sum::<u64>() > SILENT * SILENT * samples.len() as u64
        };
        Some(Self(samples.chunks(WINDOW * 2).map(is_loud).collect()))
    }

    fn between(&self, from: f64, to: f64) -> bool {
        // Conversions end at 0 and at the largest number.
        let (from, to) = (
            (from / WINDOW_MS) as usize,
            (to / WINDOW_MS).ceil() as usize,
        );
        let windows = self.0.iter().skip(from);
        windows.take(to.saturating_sub(from)).any(|loud| *loud)
    }
}

/// `None` when it is no base64.
fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=').as_bytes();
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3 + 2);
    for four in text.chunks(4) {
        let mut bits = 0_u32;
        for c in four {
            let value = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return None,
            };
            bits = bits << 6 | u32::from(value);
        }
        bits <<= 6 * (4 - four.len());
        bytes.extend(&bits.to_be_bytes()[1..four.len().max(1)]);
    }
    Some(bytes)
}

#[cfg(test)]
#[path = "transcribe_tests.rs"]
mod tests;
