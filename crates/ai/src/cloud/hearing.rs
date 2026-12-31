//! Turns speech into text. No chat model is asked: what is said could change its task, while
//! these interfaces only write down what they hear. They get no instructions and no name.
//!
//! Used are the services whose documentation in December 2026 tells the form of the request, its
//! limits, the languages and the times of what was said. The service, its address and the key
//! stay those that the user chose; only the model is another one, because hardly any model
//! answers questions and also hears. One part is at most a minute or 2 MB.
//!
//! - OpenAI: at most 25 MB. Only `whisper-1` tells times. Its languages are not listed any more,
//!   and it ends on 2027-02-26, without a successor that tells times:
//!   <https://developers.openai.com/api/docs/guides/speech-to-text>
//! - Gemini: at most 20 MB in a request, and 30 minutes with times. The examples upload the
//!   file; that a request can hold it is said of sound in general:
//!   <https://ai.google.dev/gemini-api/docs/transcribe>,
//!   <https://ai.google.dev/gemini-api/docs/audio>, <https://ai.google.dev/api/interactions-api>
//! - Mistral: at most 2 GB: <https://docs.mistral.ai/studio/audio/speech-to-text/transcribe-files>
//! - Grok: at most 500 MB, the file as the last field:
//!   <https://docs.grok.com/developers/rest-api-reference/inference/speech-to-text>
//! - OpenRouter: at most 25 MB: <https://openrouter.ai/docs/guides/overview/multimodal/stt>
//! - Ollama: the chosen model itself, at most two hours. Refuses models that do not hear:
//!   <https://docs.ollama.com/api/audio-transcriptions>
//!
//! Not used: Claude, Kimi and LM Studio describe nothing of the kind. DeepSeek
//! (<https://api-docs.deepseek.com/guides/asr/>) and GLM
//! (<https://docs.bigmodel.cn/cn/guide/models/sound-and-video/glm-asr-2512>) tell no times. Qwen
//! tells them only at another server than the one that the user sees
//! (<https://help.aliyun.com/en/model-studio/fun-asr-flash-recorded-speech-recognition-http-api>).
//! Nobody knows what any other service does with a recording.

use super::failure::{self, Failure};
use super::service::{ATTEMPTS, LONGEST_ERROR, LONGEST_PAUSE, Service, read_all, rest};
use crate::asking::random;
use crate::http::{Method, Request};
use crate::model::{Heard, Sound};
use gf_contracts::ErrorCode;
use gf_contracts::ai::CloudSetup;
use gf_runtime::{CancelToken, Result};
use serde_json::{Value, json};
use std::time::Duration;

/// Far more than a minute of speech needs, with a time for every word.
const LONGEST_ANSWER: usize = 4 << 20;
/// From which on a pause between two words divides them.
const PAUSE_MS: f64 = 700.0;
const LONGEST_SEGMENT_MS: f64 = 15_000.0;

/// How a service is asked to listen.
pub struct Ears {
    url: String,
    model: String,
    way: Way,
}

enum Way {
    /// A form with these fields beside the model and the file.
    Form(&'static [(&'static str, &'static str)]),
    Interaction,
}

pub fn ears(setup: &CloudSetup) -> Option<Ears> {
    const WITH_TIMES: (&str, &str) = ("response_format", "verbose_json");
    const SEGMENTS: (&str, &str) = ("timestamp_granularities[]", "segment");
    let (path, model, way) = match &*setup.provider {
        "openai" => (
            "audio/transcriptions",
            "whisper-1",
            Way::Form(&[WITH_TIMES, SEGMENTS]),
        ),
        "gemini" => ("interactions", "gemini-3.5-transcribe", Way::Interaction),
        "mistral" => (
            "audio/transcriptions",
            "voxtral-mini-transcribe-3",
            Way::Form(&[("timestamp_granularities", "segment")]),
        ),
        "grok" => ("stt", "grok-voice-transcribe-2.0", Way::Form(&[])),
        // It hands the recording on, as it does with every question, but only to services that
        // do not keep it.
        "openrouter" => (
            "audio/transcriptions",
            "openai/whisper-large-v3",
            Way::Form(&[
                WITH_TIMES,
                SEGMENTS,
                ("provider", r#"{"data_collection":"deny"}"#),
            ]),
        ),
        "ollama" => (
            "audio/transcriptions",
            &*setup.model,
            Way::Form(&[WITH_TIMES]),
        ),
        _ => return None,
    };
    Some(Ears {
        url: format!("{}/{path}", setup.base_url),
        model: model.into(),
        way,
    })
}

impl Ears {
    fn request(&self, key: &[(String, String)], sound: &Sound) -> Request {
        let (kind, body) = match self.way {
            Way::Form(fields) => {
                let mark = random();
                let mut body = Vec::with_capacity(sound.wav.len() + 1_000);
                for (name, value) in [("model", &*self.model)].iter().chain(fields) {
                    let field = format!(
                        "--{mark}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n\
                         {value}\r\n"
                    );
                    body.extend(field.into_bytes());
                }
                let file = format!(
                    "--{mark}\r\nContent-Disposition: form-data; name=\"file\"; \
                     filename=\"sound.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
                );
                body.extend(file.into_bytes());
                body.extend(sound.wav);
                body.extend(format!("\r\n--{mark}--\r\n").into_bytes());
                (format!("multipart/form-data; boundary={mark}"), body)
            }
            Way::Interaction => {
                let body = json!({
                    "model": self.model,
                    "store": false,
                    "input": [{"type": "audio", "mime_type": "audio/wav", "data": sound.base64}],
                    "generation_config": {"transcription_config": {
                        "mode": {"type": "verbatim", "timestamp_granularities": ["word"]},
                    }},
                });
                ("application/json".into(), body.to_string().into_bytes())
            }
        };
        let mut headers = key.to_vec();
        headers.push(("Content-Type".into(), kind));
        Request {
            method: Method::Post,
            quiet: None,
            url: self.url.clone(),
            headers,
            body,
        }
    }
}

impl Service {
    pub(super) fn listen(&self, sound: &Sound, cancel: &CancelToken) -> Result<Vec<Heard>> {
        let ears = self.ears.as_ref().ok_or(ErrorCode::ModelUnsupported)?;
        let request = ears.request(&self.headers, sound);
        let mut pause = self.pause;
        let mut attempt = 1;
        loop {
            match self.receive_words(&request, cancel) {
                Ok(heard) => return Ok(heard),
                // The chosen model may well be there, but none that hears.
                Err(Failure::Refused(_)) => return Err(ErrorCode::ModelUnsupported.into()),
                Err(Failure::Final(error)) if error.code == ErrorCode::ModelMissing => {
                    return Err(ErrorCode::ModelUnsupported.into());
                }
                Err(Failure::Final(error)) => return Err(error),
                Err(Failure::Passing(error, wanted)) => {
                    let next = wanted.unwrap_or(pause);
                    if attempt == ATTEMPTS || next > LONGEST_PAUSE {
                        return Err(error);
                    }
                    rest(next, cancel)?;
                    pause *= 2;
                    attempt += 1;
                }
            }
        }
    }

    fn receive_words(
        &self,
        request: &Request,
        cancel: &CancelToken,
    ) -> std::result::Result<Vec<Heard>, Failure> {
        let response = self.http.send(request, cancel).map_err(failure::sending)?;
        let status = response.status;
        let wanted = response.header("retry-after").and_then(|s| s.parse().ok());
        let most = if status == 200 {
            LONGEST_ANSWER
        } else {
            LONGEST_ERROR
        };
        let body = read_all(response.body, most, cancel).map_err(failure::sending)?;
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        if status != 200 {
            let wanted = wanted.map(Duration::from_secs);
            return Err(failure::of_status(status, &body, wanted));
        }
        if let Some(failure) = failure::of_event(&body) {
            return Err(failure);
        }
        read(&body).ok_or_else(|| Failure::Final(ErrorCode::Internal.into()))
    }
}

/// `None` for something that is no transcript.
fn read(body: &Value) -> Option<Vec<Heard>> {
    if let Some(steps) = body["steps"].as_array() {
        let texts = steps
            .iter()
            .filter_map(|step| step["content"].as_array())
            .flatten()
            .filter(|content| content["type"] == "text");
        let heard = texts.flat_map(|content| {
            let words = content["annotations"].as_array().into_iter().flatten();
            let words = words.filter(|word| word["type"] == "word_info");
            let text = content["text"].as_str().unwrap_or_default();
            divide(text, words, ["start_offset", "end_offset"])
        });
        return (body["status"] == "completed").then(|| heard.collect());
    }
    let text = body["text"].as_str()?;
    if let Some(words) = body["words"].as_array().filter(|words| !words.is_empty()) {
        return Some(divide(text, words.iter(), ["start", "end"]));
    }
    let segments = body["segments"].as_array().into_iter().flatten();
    let mut all = segments
        .filter_map(|segment| Some((segment, segment["text"].as_str()?)))
        .peekable();
    if all.peek().is_none() {
        return Some(divide(text, [].iter(), ["", ""]));
    }
    let spoken = all.filter(|(segment, _)| !is_invented(segment));
    let heard = spoken.map(|(segment, text)| Heard {
        start_ms: ms(&segment["start"]),
        end_ms: ms(&segment["end"]),
        text: text.into(),
    });
    Some(heard.collect())
}

/// Whisper writes something even when nobody speaks. By these limits it tells that itself.
fn is_invented(segment: &Value) -> bool {
    let number = |name: &str| segment[name].as_f64();
    number("no_speech_prob").is_some_and(|silent| silent > 0.6)
        && number("avg_logprob").is_none_or(|sure| sure < -1.0)
}

/// Divides the text at pauses, at ends of sentences and where it gets too long. A word that is
/// not in the text is left out of account, so the text stays whole in any case.
fn divide<'a>(
    text: &str,
    words: impl Iterator<Item = &'a Value>,
    [start, end]: [&str; 2],
) -> Vec<Heard> {
    let mut all = vec![];
    // Begin of the segment in the text, and end of the word before.
    let (mut from, mut after) = (0, 0);
    let mut times: Option<(f64, f64)> = None;
    let mut push = |text: &str, times: Option<(f64, f64)>| {
        if !text.trim().is_empty() {
            all.push(Heard {
                start_ms: times.map(|(start, _)| start),
                end_ms: times.map(|(_, end)| end),
                text: text.into(),
            });
        }
    };
    for word in words {
        let name = word["text"].as_str().unwrap_or_default().trim();
        let near = text[after..].char_indices().nth(200);
        let near = near.map_or(text.len(), |(length, _)| after + length);
        let Some(at) = text[after..near].find(name).filter(|_| !name.is_empty()) else {
            continue;
        };
        let at = after + at;
        after = at + name.len();
        let (Some(start), Some(end)) = (ms(&word[start]), ms(&word[end])) else {
            continue;
        };
        let Some((first, last)) = times else {
            times = Some((start, end));
            continue;
        };
        let sentence = text[..at]
            .trim_end()
            .ends_with(['.', '!', '?', '。', '！', '？']);
        if sentence || start - last >= PAUSE_MS || end - first > LONGEST_SEGMENT_MS {
            push(&text[from..at], times);
            from = at;
            times = Some((start, end));
        } else {
            times = Some((first, end));
        }
    }
    push(&text[from..], times);
    all
}

/// Seconds, as a number or like `1.5s`.
fn ms(value: &Value) -> Option<f64> {
    let written = |text: &str| text.strip_suffix('s')?.parse().ok();
    let seconds = value
        .as_f64()
        .or_else(|| value.as_str().and_then(written))?;
    let ms = seconds * 1_000.0;
    ms.is_finite().then_some(ms)
}

#[cfg(test)]
#[path = "hearing_tests.rs"]
mod tests;
