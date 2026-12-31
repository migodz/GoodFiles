//! Answers `https://<PICTURE_HOST>/<token>`.

use super::cache::{Stored, key_of};
use super::contents::{Format, HEAD};
use super::facts::{Facts, State, Version};
use super::isolated::{Decode, DecodeParams, Encoding};
use super::tokens::Known;
use super::{LARGEST, Pictures, after, is_away, keep, may_read, thumbnail_key};
use crate::source::only_in_cloud;
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{CancelToken, Context, Resource, ResourceRequest};
use gf_worker::{Failure, FilePath};
use std::fs::{File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

/// Longer sides of the pictures that are kept, so that different layouts and zoom levels use
/// the same ones. The last is the largest picture that is ever decoded.
const STEPS: [u32; 7] = [128, 256, 512, 1024, 2048, 4096, 8192];
/// Longer side of a picture without `w` when the size of the original is unknown.
const USUAL_SIZE: u32 = 2048;
/// A small photo is shown as it is, unless it carries more than a picture.
const SMALL_FILE: u64 = 1 << 20;
/// Longest part for a `range`, see `Builder::resources`.
const PART: u64 = 4 << 20;
/// WebView2 takes an answer only as a whole.
const LONGEST_ANSWER: u64 = 256 << 20;
/// Between two looks at whether the window has closed.
const CHUNK: usize = 1 << 20;

/// Why an address has no picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// Unknown, released, or of contents that have changed since.
    Gone,
    /// The file has no picture, is damaged, or may not be read.
    NotShown,
    /// Asking again later may help.
    NoAnswer,
    /// Cannot be decoded, but WebView2 shows the file itself.
    Itself,
    /// The contents would have to be downloaded.
    InCloud,
    /// On a location that is not connected.
    Away,
}

impl Missing {
    pub fn status(self) -> u16 {
        match self {
            Self::Gone => 404,
            Self::NotShown | Self::Itself | Self::InCloud => 415,
            Self::NoAnswer | Self::Away => 503,
        }
    }

    fn after(path: &Path, error: &io::Error) -> Self {
        match ErrorInfo::from_io(error).code {
            _ if is_away(path, error) => Self::Away,
            ErrorCode::NotFound => Self::Gone,
            _ => Self::NoAnswer,
        }
    }
}

pub type Decoded = Result<Arc<Stored>, Missing>;
type Answer = Result<Resource, Missing>;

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
                // `edit` belongs here, and to `Pictures::answer`: the edits will read it.
                _ => return None,
            }
        }
        Some(wanted)
    }
}

/// Longer side of the picture that is at least this wide, but not larger than the original if its
/// size is known.
pub fn step_for(width: u32, facts: Facts) -> u32 {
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
    if longer == 0 || facts.approximate {
        step
    } else {
        step.min(longer)
    }
}

/// The page and the pictures have different hosts. Only the pages of the application can ask:
/// the addresses exist nowhere else.
const FOR_EVERY_PAGE: (&str, &str) = ("Access-Control-Allow-Origin", "*");

/// Not kept by the browser, because the reason may pass.
pub fn refused(status: u16) -> Resource {
    let (name, value) = FOR_EVERY_PAGE;
    let mut answer = Resource::status(status);
    answer.headers.push((name, value.into()));
    answer.headers.push(("Cache-Control", "no-store".into()));
    answer
}

pub fn finished(kind: &str, body: Vec<u8>) -> Resource {
    let (name, value) = FOR_EVERY_PAGE;
    let mut answer = Resource::bytes(kind, body);
    answer.headers.extend([
        (name, value.into()),
        // Another version of the file has another address.
        ("Cache-Control", "max-age=31536000, immutable".into()),
        ("X-Content-Type-Options", "nosniff".into()),
        // A drawing is a document that could run scripts if it were opened as a page.
        ("Content-Security-Policy", "sandbox".into()),
    ]);
    answer
}

pub fn picture(stored: Stored) -> Resource {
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
        let Some(file) = self.tokens.find(token).filter(|_| !gone()) else {
            return refused(404);
        };
        let Some(wanted) = Wanted::read(&request.query) else {
            return refused(400);
        };
        if !may_read(&file.path) {
            return refused(415);
        }
        let range = request.range.as_deref();
        let answer = self.picture(context, &file, &wanted, range, &gone);
        answer.unwrap_or_else(|missing| refused(missing.status()))
    }

    fn picture(
        &self,
        context: &Context,
        file: &Known,
        wanted: &Wanted,
        range: Option<&str>,
        gone: &dyn Fn() -> bool,
    ) -> Answer {
        if !file.facts.state.can_be_shown() {
            return Err(Missing::NotShown);
        }
        let answer = match wanted.width {
            Some(width) if file.facts.state != State::Itself => {
                self.small(context, file, step_for(width, file.facts), gone)
            }
            _ => self.large(context, file, range, gone),
        };
        match answer {
            Err(missing @ (Missing::InCloud | Missing::Away)) => {
                let answer = self.without_contents(context, file, missing);
                answer.ok_or(missing)
            }
            answer => answer,
        }
    }

    /// The largest picture that is at hand of a file that cannot be read, or only by downloading
    /// it.
    fn without_contents(
        &self,
        context: &Context,
        file: &Known,
        missing: Missing,
    ) -> Option<Resource> {
        let cache = self.cache(context);
        let keys = [key_of(&file.path), thumbnail_key(&file.path)];
        let kept = || keys.iter().find_map(|key| cache.largest(key, file.version));
        let ask_windows = || {
            let files = [file.path.as_path()];
            let measured = self.measure(context.arrived_ms(), &files, &CancelToken::new());
            let (facts, cover) = measured.into_iter().next()?;
            let (facts, cover) = (facts?, Arc::new(cover?));
            keep(cache, &file.path, file.version, facts, Some(cover.clone()));
            Some((*cover).clone())
        };
        let found = kept().or_else(|| match missing {
            Missing::InCloud => ask_windows(),
            _ => None,
        });
        let mut answer = picture(found?);
        // The same address has a better one as soon as the file can be read.
        for (name, value) in &mut answer.headers {
            if *name == "Cache-Control" {
                *value = "no-store".into();
            }
        }
        Some(answer)
    }

    fn small(&self, context: &Context, file: &Known, step: u32, gone: &dyn Fn() -> bool) -> Answer {
        let cache = self.cache(context);
        if let Some(stored) = cache.picture(&key_of(&file.path), file.version, step) {
            return Ok(picture(stored));
        }
        if step == file.facts.longer_side() && file.version.size <= SMALL_FILE {
            // Only a format that never moves: an animation stands still in a thumbnail.
            let opened = Opened::new(file)?;
            if Format::of(&opened.head) == Some(Format::Jpeg) {
                return opened.answer("image/jpeg", None, gone);
            }
        }
        let decoded = self.decoded(context, file, step, gone);
        match decoded.unwrap_or(Err(Missing::Gone)) {
            Err(Missing::Itself) => {
                let opened = Opened::new(file)?;
                let kind = opened.picture_type().ok_or(Missing::NotShown)?;
                opened.answer(kind, None, gone)
            }
            decoded => decoded.map(|stored| picture(Arc::unwrap_or_clone(stored))),
        }
    }

    /// The file itself when WebView2 can show it.
    fn large(
        &self,
        context: &Context,
        file: &Known,
        range: Option<&str>,
        gone: &dyn Fn() -> bool,
    ) -> Answer {
        let opened = Opened::new(file)?;
        if let Some(kind) = opened.picture_type() {
            return opened.answer(kind, range, gone);
        }
        drop(opened);
        let step = match file.facts.longer_side() {
            0 => LARGEST,
            _ if file.facts.approximate => USUAL_SIZE,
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
            let turn = self.turns.take(context.arrived_ms(), gone)?;
            if let Err(missing) = check(file) {
                return Some(Err(missing));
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
            if let Err(missing) = check(file) {
                return Some(Err(missing));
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
    fn learn(&self, context: &Context, file: &Known, failure: &Failure) -> Missing {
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
            return Missing::NoAnswer;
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
        match state {
            State::Itself => Missing::Itself,
            _ => Missing::NotShown,
        }
    }
}

/// Whether the file is the one that the token stands for and can be read without downloading
/// it: the user may have freed its space since.
fn compare(now: &Metadata, file: &Known) -> Result<(), Missing> {
    if Version::of(now) != file.version {
        Err(Missing::Gone)
    } else if only_in_cloud(now) {
        Err(Missing::InCloud)
    } else {
        Ok(())
    }
}

pub fn check(file: &Known) -> Result<(), Missing> {
    let now = std::fs::metadata(&file.path);
    compare(
        &now.map_err(|error| Missing::after(&file.path, &error))?,
        file,
    )
}

fn can_show_itself(file: &Known) -> bool {
    Opened::new(file).is_ok_and(|opened| opened.picture_type().is_some())
}

/// A file that is still the one that the token stands for.
pub struct Opened {
    file: File,
    length: u64,
    /// The first bytes, which tell what it is.
    pub head: Vec<u8>,
}

impl Opened {
    pub fn new(known: &Known) -> Result<Self, Missing> {
        // Some locations bring the contents as soon as a file is opened.
        check(known)?;
        let failed = |error| Missing::after(&known.path, &error);
        let mut head = Vec::with_capacity(HEAD);
        let open = || {
            let file = File::open(&known.path)?;
            Ok((file.metadata()?, file))
        };
        let (metadata, mut file) = open().map_err(failed)?;
        compare(&metadata, known)?;
        let read = file.by_ref().take(HEAD as u64).read_to_end(&mut head);
        read.map_err(failed)?;
        Ok(Self {
            file,
            length: metadata.len(),
            head,
        })
    }

    /// Media type of a picture that WebView2 shows as it is.
    fn picture_type(&self) -> Option<&'static str> {
        Format::of(&self.head)?.media_type()
    }

    pub fn answer(mut self, kind: &str, range: Option<&str>, gone: &dyn Fn() -> bool) -> Answer {
        let Some(range) = range else {
            if self.length > LONGEST_ANSWER {
                return Err(Missing::NotShown);
            }
            let body = self.read(0, self.length, gone)?;
            return Ok(finished(kind, body));
        };
        let Some((first, last)) = part_of(range, self.length) else {
            let mut answer = refused(416);
            let length = format!("bytes */{}", self.length);
            answer.headers.push(("Content-Range", length));
            return Ok(answer);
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
        Ok(answer)
    }

    fn read(
        &mut self,
        start: u64,
        length: u64,
        gone: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, Missing> {
        let mut body = Vec::with_capacity(usize::try_from(length).unwrap_or(0));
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
        read().map_err(|_| Missing::NoAnswer)?;
        if body.len() as u64 == length {
            Ok(body)
        } else {
            Err(Missing::Gone)
        }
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
            approximate: false,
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
        // The size of a thumbnail says nothing about what there is.
        let thumbnail = Facts {
            approximate: true,
            ..facts(362, 512)
        };
        assert_eq!(step_for(100, thumbnail), 256);
        assert_eq!(step_for(1000, thumbnail), 2048);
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
