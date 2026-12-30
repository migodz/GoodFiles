//! Answers `https://<PICTURE_HOST>/<token>?w=<px>`.

use super::cache::{Stored, key_of};
use super::contents::{Format, HEAD};
use super::facts::{Facts, State, Version};
use super::isolated::{Decode, DecodeParams, Encoding};
use super::tokens::Known;
use super::{Pictures, after, may_read};
use crate::source::only_in_cloud;
use gf_contracts::ErrorCode;
use gf_runtime::{CancelToken, Context, Resource, ResourceRequest};
use gf_worker::{Failure, FilePath};
use std::fs::{File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;

/// Longer sides of the pictures that are kept, so that different layouts and zoom levels use
/// the same ones. The last is the largest picture that is ever decoded.
const STEPS: [u32; 7] = [128, 256, 512, 1024, 2048, 4096, 8192];
const LARGEST: u32 = 8192;
/// A small photo is shown as it is, unless it carries more than a picture.
const SMALL_FILE: u64 = 1 << 20;
/// Longest part for a `range`, see `Builder::resources`.
const PART: u64 = 4 << 20;
/// WebView2 takes an answer only as a whole.
const LONGEST_ANSWER: u64 = 256 << 20;
/// Between two looks at whether the window has closed.
const CHUNK: usize = 1 << 20;

/// The picture, or why there is none.
pub type Decoded = Result<Arc<Stored>, State>;

/// The part of the address after `?`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Wanted {
    width: Option<u32>,
}

impl Wanted {
    /// `None` for something that is not understood, which must not be shown without it.
    fn read(query: &str) -> Option<Self> {
        let mut wanted = Self::default();
        for part in query.split('&').filter(|part| !part.is_empty()) {
            match part.split_once('=')? {
                ("w", width) => wanted.width = Some(width.parse().ok().filter(|&w| w > 0)?),
                _ => return None,
            }
        }
        Some(wanted)
    }
}

/// Longer side of the picture that is at least this wide, but not larger than the original.
fn step_for(width: u32, facts: Facts) -> u32 {
    let longer = facts.longer_side();
    let needed = if longer == 0 {
        // The size is unknown; most pictures are not much higher than wide.
        width.into()
    } else {
        let needed = u64::from(width) * u64::from(longer);
        needed.div_ceil(facts.width.max(1).into())
    };
    let step = STEPS.into_iter().find(|&step| u64::from(step) >= needed);
    let step = step.unwrap_or(LARGEST);
    if longer == 0 { step } else { step.min(longer) }
}

/// Not kept by the browser, because the reason may pass.
fn refused(status: u16) -> Resource {
    let mut answer = Resource::status(status);
    answer.headers.push(("Cache-Control", "no-store".into()));
    answer
}

fn finished(kind: &str, body: Vec<u8>) -> Resource {
    let mut answer = Resource::bytes(kind, body);
    answer.headers.extend([
        // Another version of the file has another address.
        ("Cache-Control", "max-age=31536000, immutable".into()),
        ("X-Content-Type-Options", "nosniff".into()),
        // A drawing is a document that could run scripts if it were opened as a page.
        ("Content-Security-Policy", "sandbox".into()),
    ]);
    answer
}

fn picture(stored: Stored) -> Resource {
    let kind = match stored.encoding {
        Encoding::Jpeg => "image/jpeg",
        Encoding::Png => "image/png",
    };
    finished(kind, stored.bytes)
}

impl Pictures {
    pub fn answer(&self, context: &Context, request: &ResourceRequest) -> Resource {
        let address = if request.query.is_empty() {
            request.path.clone()
        } else {
            format!("{}?{}", request.path, request.query)
        };
        let gone =
            || request.cancel.is_cancelled() || self.released.holds(&address, context.arrived_ms());
        let token = request.path.strip_prefix('/').unwrap_or_default();
        let (Some(file), Some(wanted)) = (self.tokens.find(token), Wanted::read(&request.query))
        else {
            return refused(404);
        };
        if gone() || !file.facts.state.can_be_shown() || !may_read(&file.path) {
            return refused(404);
        }
        let answer = match wanted.width {
            Some(width) if file.facts.state != State::Itself => {
                self.small(context, &file, step_for(width, file.facts), &gone)
            }
            _ => self.large(context, &file, request, &gone),
        };
        answer.unwrap_or_else(|| refused(404))
    }

    fn small(
        &self,
        context: &Context,
        file: &Known,
        step: u32,
        gone: &dyn Fn() -> bool,
    ) -> Option<Resource> {
        let cache = self.cache(context);
        if let Some(stored) = cache.picture(&key_of(&file.path), file.version, step) {
            return Some(picture(stored));
        }
        if step == file.facts.longer_side() && file.version.size <= SMALL_FILE {
            // Only a format that never moves: an animation stands still in a thumbnail.
            let opened = Opened::new(file)?;
            if opened.format == Some(Format::Jpeg) {
                return opened.answer(None, gone);
            }
        }
        match self.decoded(context, file, step, gone)? {
            Ok(stored) => Some(picture((*stored).clone())),
            Err(State::Itself) => Opened::new(file)?.answer(None, gone),
            Err(_) => None,
        }
    }

    /// The file itself when WebView2 can show it.
    fn large(
        &self,
        context: &Context,
        file: &Known,
        request: &ResourceRequest,
        gone: &dyn Fn() -> bool,
    ) -> Option<Resource> {
        let opened = Opened::new(file)?;
        if opened.format.and_then(Format::media_type).is_some() {
            return opened.answer(request.range.as_deref(), gone);
        }
        drop(opened);
        let step = match file.facts.longer_side() {
            0 => LARGEST,
            longer => longer.min(LARGEST),
        };
        self.small(context, file, step, gone)
    }

    /// `None` when nobody wants the picture any more.
    fn decoded(
        &self,
        context: &Context,
        file: &Known,
        step: u32,
        gone: &dyn Fn() -> bool,
    ) -> Option<Decoded> {
        let key = key_of(&file.path);
        self.decoding.share((key, step), gone, &|| {
            let turn = self.turns.take(gone)?;
            if !is_current(file) {
                return Some(Err(State::Unknown));
            }
            // Not cancelled any more: a process that is ended costs more than the rest of the
            // work, and the result is needed when the user scrolls back.
            let params = DecodeParams {
                file: FilePath::from(file.path.as_path()),
                step,
            };
            let result = self.workers.call::<Decode>(&params, &CancelToken::new());
            drop(turn);
            // A file that was changed meanwhile must not be stored as what it was before.
            if !is_current(file) {
                return Some(Err(State::Unknown));
            }
            Some(match result {
                Ok(answer) if !answer.bytes.is_empty() => {
                    let stored = Arc::new(Stored {
                        encoding: answer.result,
                        bytes: answer.bytes,
                    });
                    self.cache(context)
                        .keep_picture(key, file.version, step, stored.clone());
                    Ok(stored)
                }
                Ok(_) => Err(self.learn(context, file, &Failure::Crashed)),
                Err(failure) => Err(self.learn(context, file, &failure)),
            })
        })
    }

    /// Remembers that a file cannot be decoded, so that it is not tried again and again.
    fn learn(&self, context: &Context, file: &Known, failure: &Failure) -> State {
        let (state, stays) = match failure {
            // A codec is missing that WebView2 has.
            Failure::Refused(error)
                if error.code == ErrorCode::Unsupported && can_show_itself(file) =>
            {
                (State::Itself, true)
            }
            failure => match after(failure) {
                Some(state) => (state, state != State::Unknown),
                None => (State::Damaged, false),
            },
        };
        if state == State::Unknown {
            return state;
        }
        let facts = Facts {
            state,
            ..file.facts
        }
        .checked();
        self.tokens.learn(&file.path, file.version, facts);
        if stays {
            let key = key_of(&file.path);
            self.cache(context).keep_facts(key, file.version, facts);
        }
        state
    }
}

/// Whether the file is the one that the token stands for and can be read without downloading
/// it: the user may have freed its space since.
fn is_as_known(now: &Metadata, file: &Known) -> bool {
    Version::of(now) == file.version && !only_in_cloud(now)
}

fn is_current(file: &Known) -> bool {
    std::fs::metadata(&file.path).is_ok_and(|now| is_as_known(&now, file))
}

fn can_show_itself(file: &Known) -> bool {
    let format = Opened::new(file).and_then(|opened| opened.format);
    format.and_then(Format::media_type).is_some()
}

/// A file that is still the one that the token stands for.
struct Opened {
    file: File,
    length: u64,
    format: Option<Format>,
}

impl Opened {
    fn new(known: &Known) -> Option<Self> {
        let mut file = File::open(&known.path).ok()?;
        let metadata = file.metadata().ok()?;
        if !is_as_known(&metadata, known) {
            return None;
        }
        let mut head = Vec::with_capacity(HEAD);
        let read = file.by_ref().take(HEAD as u64).read_to_end(&mut head);
        read.ok()?;
        Some(Self {
            file,
            length: metadata.len(),
            format: Format::of(&head),
        })
    }

    fn answer(mut self, range: Option<&str>, gone: &dyn Fn() -> bool) -> Option<Resource> {
        let kind = self.format?.media_type()?;
        let Some(range) = range else {
            if self.length > LONGEST_ANSWER {
                return None;
            }
            let body = self.read(0, self.length, gone)?;
            return Some(finished(kind, body));
        };
        let Some((first, last)) = part_of(range, self.length) else {
            let mut answer = refused(416);
            let length = format!("bytes */{}", self.length);
            answer.headers.push(("Content-Range", length));
            return Some(answer);
        };
        let body = self.read(first, last - first + 1, gone)?;
        let mut answer = finished(kind, body);
        answer.status = 206;
        answer.headers.extend([
            (
                "Content-Range",
                format!("bytes {first}-{last}/{}", self.length),
            ),
            ("Accept-Ranges", "bytes".into()),
        ]);
        Some(answer)
    }

    fn read(&mut self, start: u64, length: u64, gone: &dyn Fn() -> bool) -> Option<Vec<u8>> {
        let mut body = Vec::with_capacity(usize::try_from(length).ok()?);
        let mut read = || -> io::Result<()> {
            self.file.seek(SeekFrom::Start(start))?;
            while (body.len() as u64) < length && !gone() {
                let left = length - body.len() as u64;
                let mut chunk = self.file.by_ref().take(left.min(CHUNK as u64));
                if chunk.read_to_end(&mut body)? == 0 {
                    break;
                }
            }
            Ok(())
        };
        read().ok()?;
        (body.len() as u64 == length).then_some(body)
    }
}

/// First and last byte of the answer to a `Range` header. `None` when nothing of it exists.
fn part_of(range: &str, length: u64) -> Option<(u64, u64)> {
    let range = range.trim().strip_prefix("bytes=")?;
    // Several at once are allowed, but no part of WebView2 asks for them.
    let (first, last) = range.split(',').next()?.trim().split_once('-')?;
    let end = length.checked_sub(1)?;
    let (first, last) = if first.is_empty() {
        let count: u64 = last.parse().ok().filter(|&count| count > 0)?;
        (length.saturating_sub(count), end)
    } else {
        let last = if last.is_empty() {
            end
        } else {
            last.parse::<u64>().ok()?.min(end)
        };
        (first.parse().ok()?, last)
    };
    (first <= last).then(|| (first, last.min(first.saturating_add(PART - 1))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_are_rounded_up_to_a_few_steps_of_the_longer_side() {
        let facts = |width, height| Facts {
            state: State::Picture,
            width,
            height,
            duration_ms: 0,
        };
        for (wanted, width, height, step) in [
            (200, 4000, 3000, 256),
            (256, 4000, 3000, 256),
            (257, 4000, 3000, 512),
            // A high picture is longer than it is wide.
            (200, 3000, 4000, 512),
            (100, 300, 9000, 4096),
            // Never larger than the original.
            (200, 150, 100, 150),
            (5000, 4000, 3000, 4000),
            (5000, 20_000, 10_000, 8192),
            (9000, 20_000, 10_000, 8192),
            (u32::MAX, 20_000, 1, 8192),
            (300, 0, 0, 512),
        ] {
            assert_eq!(step_for(wanted, facts(width, height)), step, "{wanted}");
        }
    }

    #[test]
    fn an_address_with_something_unknown_is_not_answered() {
        let width = |width| Some(Wanted { width });
        assert_eq!(Wanted::read(""), width(None));
        assert_eq!(Wanted::read("w=96"), width(Some(96)));
        for wrong in [
            "w",
            "w=",
            "w=0",
            "w=-1",
            "w=99999999999",
            "w=96&edit=%7B%7D",
        ] {
            assert_eq!(Wanted::read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn ranges_are_answered_in_parts() {
        let long = 100 << 20;
        for (range, length, part) in [
            ("bytes=0-", 10, Some((0, 9))),
            ("bytes=3-5", 10, Some((3, 5))),
            ("bytes=3-50", 10, Some((3, 9))),
            ("bytes=-4", 10, Some((6, 9))),
            ("bytes=-40", 10, Some((0, 9))),
            ("bytes=0-1, 4-5", 10, Some((0, 1))),
            ("bytes=5-", long, Some((5, PART + 4))),
            ("bytes=10-", 10, None),
            ("bytes=5-3", 10, None),
            ("bytes=-0", 10, None),
            ("bytes=0-", 0, None),
            ("items=0-1", 10, None),
            ("bytes=a-b", 10, None),
            ("bytes=18446744073709551615-", 10, None),
        ] {
            assert_eq!(part_of(range, length), part, "{range} of {length}");
        }
    }
}
