//! Asks a model over HTTP: what all protocols have in common.

use super::aloud::Aloud;
use super::failure::{self, Failure};
use super::hearing::Ears;
use crate::http::{Http, Method, Request, TIMED_OUT};
use crate::model::{Answer, Heard, Model, Part, Prompt, Sound};
use crate::{schema, sse};
use gf_contracts::{ErrorCode, ErrorInfo};
use gf_runtime::{CancelToken, Result};
use serde_json::Value;
use std::io::{ErrorKind, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Tokens for what a model thinks before it answers, which services count as part of the answer.
pub const THINKING: u32 = 16_000;

pub(super) const ATTEMPTS: u32 = 4;
/// Asking a service that wants a longer pause would keep the user waiting.
pub(super) const LONGEST_PAUSE: Duration = Duration::from_secs(30);
pub(super) const LONGEST_ERROR: usize = 64 << 10;

type Attempt = std::result::Result<Answer, Failure>;

/// How a service is asked for an answer that fits a schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// The service enforces the schema.
    Schema,
    /// The service enforces JSON; the schema is part of the instructions.
    Json,
    /// Only the instructions say it.
    Text,
}

/// What a protocol turns into the body of a request.
pub struct Ask<'a> {
    pub system: String,
    pub parts: &'a [Part],
    /// Follows the parts: what was wrong with the first answer.
    pub note: Option<&'a str>,
    /// `None` for plain text.
    pub format: Option<(Format, &'a Value)>,
    pub longest: u32,
    /// With settings that not every model of the service knows, such as less thinking.
    pub tuned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Complete,
    Cut,
    Refused,
    /// The service could not make the answer fit the schema.
    Unfit,
    /// Something failed at the service.
    Lost,
}

/// What an event adds to the answer.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub end: Option<End>,
}

pub trait Protocol: Send + Sync {
    fn body(&self, ask: &Ask) -> Value;

    /// Errors do not arrive here.
    fn read(&self, event: &Value) -> Piece;

    fn headers(&self, _tuned: bool) -> Vec<(String, String)> {
        Vec::new()
    }
}

/// How to ask, from the best way to the one that every model understands.
#[derive(Clone, Copy)]
struct Way {
    format: Format,
    tuned: bool,
}

pub struct Service {
    pub(super) name: String,
    pub(super) room: usize,
    pub(super) parallel: usize,
    pub(super) http: Arc<dyn Http>,
    pub(super) url: String,
    /// Carry the key.
    pub(super) headers: Vec<(String, String)>,
    pub(super) protocol: Box<dyn Protocol>,
    pub(super) formats: &'static [Format],
    /// First pause before another attempt.
    pub(super) pause: Duration,
    pub(super) known: Known,
    /// `None` when nothing is known about how the service hears.
    pub(super) ears: Option<Ears>,
}

/// The ways that worked last, so that later requests begin with them.
#[derive(Default)]
pub struct Known {
    plain: AtomicUsize,
    shaped: AtomicUsize,
}

impl Model for Service {
    fn name(&self) -> &str {
        &self.name
    }

    fn room(&self) -> usize {
        self.room
    }

    fn parallel(&self) -> usize {
        self.parallel
    }

    fn ask(
        &self,
        prompt: &Prompt,
        cancel: &CancelToken,
        written: &mut dyn FnMut(&str),
    ) -> Result<Answer> {
        let Some(schema) = &prompt.schema else {
            return self.find_way(prompt, None, cancel, written);
        };
        let mut note: Option<String> = None;
        for last in [false, true] {
            let answer = self.find_way(prompt, note.as_deref(), cancel, &mut |_| {})?;
            if answer.cut {
                return Ok(answer);
            }
            match schema::read(&answer.text, schema) {
                Ok(value) => {
                    let text = value.to_string();
                    written(&text);
                    return Ok(Answer { text, cut: false });
                }
                Err(_) if last => break,
                Err(_) if answer.text.is_empty() => {}
                Err(problem) => {
                    note = Some(format!(
                        "Your first answer could not be used. {problem} Answer again, with a \
                         complete and correct JSON object. The first answer was:\n{}",
                        answer.text
                    ));
                }
            }
        }
        Err(ErrorCode::Internal.into())
    }

    fn hears(&self) -> bool {
        self.ears.is_some()
    }

    fn hear(&self, sound: &Sound, cancel: &CancelToken) -> Result<Vec<Heard>> {
        self.listen(sound, cancel)
    }
}

impl Service {
    /// Asks in a simpler way when the service does not accept the request.
    fn find_way(
        &self,
        prompt: &Prompt,
        note: Option<&str>,
        cancel: &CancelToken,
        written: &mut dyn FnMut(&str),
    ) -> Result<Answer> {
        let shaped = prompt.schema.is_some();
        let (formats, known) = if shaped {
            (self.formats, &self.known.shaped)
        } else {
            (&[Format::Text][..], &self.known.plain)
        };
        let ways = formats
            .iter()
            .map(|format| (*format, true))
            .chain(formats.iter().map(|format| (*format, false)))
            .map(|(format, tuned)| Way { format, tuned });
        let mut refusal = None;
        for (index, way) in ways.enumerate().skip(known.load(Ordering::Relaxed)) {
            let request = self.request(prompt, note, way);
            match self.insist(&request, prompt.longest, shaped, cancel, written) {
                Ok(answer) => {
                    known.store(index, Ordering::Relaxed);
                    return Ok(answer);
                }
                Err(Failure::Refused(code)) => refusal = refusal.or(Some(code)),
                Err(Failure::Final(error) | Failure::Passing(error, _)) => return Err(error),
            }
        }
        let pictures = prompt.parts.iter().any(|p| matches!(p, Part::Picture(_)));
        Err(match refusal {
            Some(ErrorCode::Internal) if pictures => ErrorCode::ModelUnsupported,
            Some(code) => code,
            None => ErrorCode::Internal,
        }
        .into())
    }

    fn request(&self, prompt: &Prompt, note: Option<&str>, way: Way) -> Request {
        let mut system = prompt.system.clone();
        let format = prompt.schema.as_ref().map(|schema| (way.format, schema));
        // A service that ignores the schema shows by the first answer that it does.
        if let Some((format, schema)) = format
            && (format != Format::Schema || note.is_some())
        {
            system.push_str(
                "\n\nAnswer with one JSON object and nothing else. It must match this JSON \
                 schema:\n",
            );
            system.push_str(&schema.to_string());
        }
        let body = self.protocol.body(&Ask {
            system,
            parts: &prompt.parts,
            note,
            format,
            longest: prompt.longest,
            tuned: way.tuned,
        });
        let mut headers = self.headers.clone();
        headers.push(("Content-Type".into(), "application/json".into()));
        headers.push(("Accept".into(), "text/event-stream".into()));
        headers.extend(self.protocol.headers(way.tuned));
        Request {
            method: Method::Post,
            url: self.url.clone(),
            headers,
            body: body.to_string().into_bytes(),
            quiet: None,
        }
    }

    /// Asks again after a failure that may pass, unless a part of the answer was handed over.
    fn insist(
        &self,
        request: &Request,
        longest: u32,
        whole: bool,
        cancel: &CancelToken,
        written: &mut dyn FnMut(&str),
    ) -> Attempt {
        let mut pause = self.pause;
        let mut attempt = 1;
        loop {
            let mut begun = false;
            let answer = self.receive(request, longest, cancel, &mut |text| {
                begun = true;
                written(text);
            });
            match answer {
                Err(Failure::Passing(error, _)) if begun && !whole => {
                    return Err(Failure::Final(error));
                }
                Err(Failure::Refused(code)) if begun && !whole => {
                    return Err(Failure::Final(code.into()));
                }
                Err(Failure::Passing(error, wanted)) => {
                    let next = wanted.unwrap_or(pause);
                    if attempt == ATTEMPTS || next > LONGEST_PAUSE {
                        return Err(Failure::Final(error));
                    }
                    rest(next, cancel)?;
                    pause *= 2;
                    attempt += 1;
                }
                other => return other,
            }
        }
    }

    fn receive(
        &self,
        request: &Request,
        longest: u32,
        cancel: &CancelToken,
        written: &mut dyn FnMut(&str),
    ) -> Attempt {
        let response = self.http.send(request, cancel).map_err(failure::sending)?;
        if response.status != 200 {
            let wanted = response.header("retry-after").and_then(|s| s.parse().ok());
            let status = response.status;
            let body = read_all(response.body, LONGEST_ERROR, cancel)?;
            return Err(failure::of_status(
                status,
                &serde_json::from_slice(&body).unwrap_or_default(),
                wanted.map(Duration::from_secs),
            ));
        }
        let lost = || Failure::Passing(ErrorCode::Network.into(), None);
        // Not every service gets the limit, and not every one respects it.
        let most = longest as usize * 16;
        let most_received = most + THINKING as usize * 16;
        let mut received = 0;
        let mut aloud = Aloud::default();
        let mut events = sse::Events::new(response.body);
        let mut text = String::new();
        loop {
            let event = events.read_event();
            cancel.check()?;
            let event = event.map_err(|error| match error.kind() {
                ErrorKind::TimedOut => Failure::Final(ErrorCode::Network.into()),
                _ => lost(),
            })?;
            let event = event.ok_or_else(lost)?;
            let piece = if event == "[DONE]" {
                Piece {
                    end: Some(End::Complete),
                    ..Piece::default()
                }
            } else {
                let event = serde_json::from_str(&event).map_err(|_| lost())?;
                if let Some(failure) = failure::of_event(&event) {
                    return Err(failure);
                }
                self.protocol.read(&event)
            };
            received += piece.text.len();
            let mut new = aloud.answer(&piece.text);
            if piece.end.is_some() {
                new += &std::mem::take(&mut aloud).rest();
            }
            if !new.is_empty() {
                text.push_str(&new);
                written(&new);
            }
            let cut = match piece.end {
                Some(End::Refused) => return Err(Failure::Final(ErrorCode::Internal.into())),
                Some(End::Lost) => return Err(lost()),
                Some(End::Unfit) => {
                    return Ok(Answer {
                        text: String::new(),
                        cut: false,
                    });
                }
                Some(end) => end == End::Cut,
                None if text.len() > most || received > most_received => true,
                None => continue,
            };
            return Ok(Answer { text, cut });
        }
    }
}

/// Reads what is short enough to be an error or a list. More is an error.
pub fn read_all(mut body: impl Read, most: usize, cancel: &CancelToken) -> Result<Vec<u8>> {
    let mut all = Vec::new();
    let mut piece = [0; 8 << 10];
    loop {
        let count = body.read(&mut piece);
        cancel.check()?;
        match count {
            Ok(0) => return Ok(all),
            Ok(count) if all.len() + count <= most => all.extend_from_slice(&piece[..count]),
            Err(error) if error.kind() == ErrorKind::TimedOut => {
                return Err(ErrorInfo {
                    os_code: Some(TIMED_OUT),
                    ..ErrorCode::Network.into()
                });
            }
            _ => return Err(ErrorCode::Network.into()),
        }
    }
}

pub(super) fn rest(pause: Duration, cancel: &CancelToken) -> Result<()> {
    let end = Instant::now() + pause;
    loop {
        cancel.check()?;
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
}
