//! What a player needs, at addresses below that of a file: `/<token>/file` for the sound or
//! video itself, `/<token>/cover`, `/<token>/frame/<milliseconds>` for a picture from a video
//! and `/<token>/subtitles/<id>` for a file beside it.

use super::cache::{Stored, key_of_part};
use super::isolated::Encoding;
use super::serve::{Answer, LARGEST, Missing, Opened, check, finished, picture, refused, step_for};
use super::tokens::Known;
use super::{Facts, ORIGIN, Pictures, State, Version, after, may_read};
use crate::playback::{FRAME, Playback, Taken, media_type};
use gf_contracts::ErrorCode;
use gf_runtime::{Context, Resource, ResourceRequest};
use gf_worker::Failure;
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    File,
    Cover,
    Frame(u32),
    Subtitles(u64),
}

impl Part {
    /// Token and part. `None` for the address of anything else.
    fn read(path: &str) -> Option<(&str, Self)> {
        let (token, rest) = path.strip_prefix('/')?.split_once('/')?;
        let part = match rest.split_once('/') {
            None if rest == "file" => Self::File,
            None if rest == "cover" => Self::Cover,
            Some(("frame", time)) => Self::Frame(time.parse().ok()?),
            Some(("subtitles", id)) => Self::Subtitles(u64::from_str_radix(id, 16).ok()?),
            _ => return None,
        };
        Some((token, part))
    }
}

/// Addresses that belong to one version of a file.
pub struct Addresses(String);

impl Addresses {
    pub fn file(&self) -> String {
        format!("{}/file", self.0)
    }

    pub fn cover(&self) -> String {
        format!("{}/cover", self.0)
    }

    pub fn frame(&self, time: u32) -> String {
        format!("{}/frame/{time}", self.0)
    }

    pub fn subtitles(&self, id: u64) -> String {
        format!("{}/subtitles/{id:x}", self.0)
    }
}

/// The only thing that can be said about a cover or a frame.
fn width_in(query: &str) -> Result<Option<u32>, u16> {
    if query.is_empty() {
        return Ok(None);
    }
    let width = query
        .strip_prefix("w=")
        .and_then(|width| width.parse().ok());
    width.filter(|&width| width > 0).map(Some).ok_or(400)
}

impl Pictures {
    /// `None` without a source of random numbers.
    pub fn addresses(&self, path: &Path, version: Version) -> Option<Addresses> {
        let token = match self.tokens.known(path, version) {
            Some((token, _)) => token,
            None => {
                let facts = Facts::without_picture(State::Unknown);
                self.tokens.give(path, version, facts)?
            }
        };
        Some(Addresses(format!("{ORIGIN}/{token}")))
    }

    /// `None` when the address belongs to something else.
    pub fn playable(
        &self,
        playback: &Playback,
        context: &Context,
        request: &ResourceRequest,
    ) -> Option<Resource> {
        let (token, part) = Part::read(&request.path)?;
        let address = match request.query.as_str() {
            "" => request.path.clone(),
            query => format!("{}?{query}", request.path),
        };
        let gone =
            || request.cancel.is_cancelled() || self.released.holds(&address, context.arrived_ms());
        let Some(file) = self.tokens.find(token).filter(|_| !gone()) else {
            return Some(refused(404));
        };
        let width = match width_in(&request.query) {
            Ok(width) => width,
            Err(status) => return Some(refused(status)),
        };
        if !may_read(&file.path) {
            return Some(refused(415));
        }
        let answer = match part {
            Part::File => Opened::new(&file).and_then(|opened| {
                let kind = media_type(&opened.head).ok_or(Missing::NotShown)?;
                opened.answer(kind, request.range.as_deref(), &gone)
            }),
            Part::Cover => {
                // Its proportions are not known here; few are much higher than wide.
                let unknown = Facts::without_picture(State::Unknown);
                let step = width.map_or(LARGEST, |width| step_for(width, unknown));
                self.taken(playback, context, &file, (Taken::Cover, step), &gone)
            }
            Part::Frame(time) => {
                self.taken(playback, context, &file, (Taken::Frame(time), FRAME), &gone)
            }
            Part::Subtitles(id) => {
                let text = check(&file).and_then(|()| {
                    let text = playback.subtitles(&file.path, id, &request.cancel);
                    text.map_err(|failure| missing(&failure).0)
                });
                text.map(|text| finished("text/vtt; charset=utf-8", text))
            }
        };
        Some(answer.unwrap_or_else(|missing| refused(missing.status())))
    }

    fn taken(
        &self,
        playback: &Playback,
        context: &Context,
        file: &Known,
        (what, step): (Taken, u32),
        gone: &dyn Fn() -> bool,
    ) -> Answer {
        let cache = self.cache(context);
        let key = what.key(&file.path);
        if let Some(stored) = cache.picture(&key, file.version, step) {
            return Ok(picture(stored));
        }
        if let [Some(_)] = cache.facts(&[(key, file.version)]).as_slice() {
            // Only failures are stored.
            return Err(Missing::NotShown);
        }
        let taken = playback.taking.share((key, step), gone, &|| {
            if let Err(missing) = check(file) {
                return Some(Err(missing));
            }
            let taken = playback.take(&file.path, what, step);
            // A file that was changed meanwhile must not be stored as what it was before.
            if let Err(missing) = check(file) {
                return Some(Err(missing));
            }
            Some(match taken {
                Ok(stored) => {
                    let stored = Arc::new(stored);
                    cache.keep_picture(key, file.version, step, stored.clone());
                    Ok(stored)
                }
                Err(failure) => {
                    let (missing, state) = missing(&failure);
                    if let Some(state) = state {
                        let facts = Facts::without_picture(state);
                        cache.keep_facts(key, file.version, facts);
                    }
                    Err(missing)
                }
            })
        });
        let stored = taken.unwrap_or(Err(Missing::Gone))?;
        Ok(picture((*stored).clone()))
    }

    /// Keeps a picture that was taken before anybody asked for its address.
    pub fn keep_frame(
        &self,
        context: &Context,
        (path, version): (&Path, Version),
        time: u32,
        bytes: Vec<u8>,
    ) {
        let stored = Stored {
            encoding: Encoding::Jpeg,
            bytes,
        };
        let key = Taken::Frame(time).key(path);
        self.cache(context)
            .keep_picture(key, version, FRAME, Arc::new(stored));
    }
}

impl Taken {
    fn key(self, path: &Path) -> super::Key {
        match self {
            Self::Cover => key_of_part(path, "cover", 0),
            Self::Frame(time) => key_of_part(path, "frame", time),
        }
    }
}

/// The answer after a failure, and what to remember until the file changes.
fn missing(failure: &Failure) -> (Missing, Option<State>) {
    match failure {
        Failure::Refused(error) if error.code == ErrorCode::NotFound => (Missing::Gone, None),
        failure => match after(failure) {
            Some(State::Unknown) => (Missing::NoAnswer, None),
            state => (Missing::NotShown, state),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_names_a_part_of_the_file() {
        let addresses = Addresses(format!("{ORIGIN}/0-a"));
        for (address, part) in [
            (addresses.file(), Part::File),
            (addresses.cover(), Part::Cover),
            (addresses.frame(2500), Part::Frame(2500)),
            (addresses.subtitles(u64::MAX), Part::Subtitles(u64::MAX)),
        ] {
            let path = address.strip_prefix(ORIGIN).unwrap();
            assert_eq!(Part::read(path), Some(("0-a", part)));
        }
        for path in [
            "/0-a",
            "/0-a/",
            "/0-a/page/1",
            "/0-a/frame/x",
            "0-a/file",
            "",
        ] {
            assert_eq!(Part::read(path), None, "{path}");
        }
    }

    #[test]
    fn a_width_is_the_only_question() {
        assert_eq!(width_in(""), Ok(None));
        assert_eq!(width_in("w=300"), Ok(Some(300)));
        for query in ["w=0", "w=", "w=-1", "w=1&edit={}", "edit={}"] {
            assert_eq!(width_in(query), Err(400), "{query}");
        }
    }
}
