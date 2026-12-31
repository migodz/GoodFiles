//! Chat Completions, which most services and local servers understand.

use super::service::{Ask, End, Format, Known, Piece, Protocol, Service};
use crate::http::Http;
use crate::model::Part;
use gf_contracts::Secret;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

/// A model behind this protocol. Services differ in the fields that they accept.
pub struct ChatModel {
    /// As shown to the user.
    pub name: String,
    /// Complete, with `/chat/completions`.
    pub url: String,
    pub key: Option<Secret>,
    /// Identifier for the service.
    pub model: String,
    /// More fields for the request, left out when the service refuses them.
    pub extra: Map<String, Value>,
    /// Name of the field that limits the answer, and the tokens to add for thinking. Without
    /// it, an answer that is much too long is cut here.
    pub limit: Option<(&'static str, u32)>,
    /// How to ask for JSON, the best way first.
    pub formats: &'static [Format],
    pub room: usize,
    pub parallel: usize,
}

impl ChatModel {
    pub fn over(self, http: Arc<dyn Http>) -> Service {
        let bearer = |key: Secret| ("Authorization".into(), format!("Bearer {}", key.0));
        Service {
            name: self.name,
            room: self.room,
            parallel: self.parallel,
            http,
            url: self.url,
            headers: self.key.map(bearer).into_iter().collect(),
            protocol: Box::new(Chat {
                model: self.model,
                extra: self.extra,
                limit: self.limit,
            }),
            formats: self.formats,
            pause: Duration::from_secs(1),
            known: Known::default(),
            ears: None,
        }
    }
}

struct Chat {
    model: String,
    extra: Map<String, Value>,
    limit: Option<(&'static str, u32)>,
}

impl Protocol for Chat {
    fn body(&self, ask: &Ask) -> Value {
        let mut body = json!({"model": self.model, "stream": true});
        body["messages"] = json!([
            {"role": "system", "content": ask.system},
            {"role": "user", "content": content(ask)},
        ]);
        match ask.format {
            Some((Format::Schema, schema)) => {
                body["response_format"] = json!({"type": "json_schema", "json_schema": {
                    "name": "answer", "strict": true, "schema": schema,
                }});
            }
            Some((Format::Json, _)) => {
                body["response_format"] = json!({"type": "json_object"});
            }
            Some((Format::Text, _)) | None => {}
        }
        if let Some((field, thinking)) = self.limit {
            body[field] = (ask.longest + thinking).into();
        }
        if ask.tuned {
            for (field, value) in &self.extra {
                body[field] = value.clone();
            }
        }
        body
    }

    fn read(&self, event: &Value) -> Piece {
        let choice = &event["choices"][0];
        let reason = choice["finish_reason"]
            .as_str()
            .filter(|reason| !reason.is_empty());
        let end = reason.map(|reason| match reason {
            "length" | "model_length" | "model_context_window_exceeded" => End::Cut,
            "content_filter" | "sensitive" => End::Refused,
            "error" | "network_error" | "aborted" | "insufficient_system_resource" => End::Lost,
            _ => End::Complete,
        });
        Piece {
            text: text_of(&choice["delta"]["content"]),
            end,
        }
    }
}

/// Mistral sends a list with thoughts and text while the model thinks, and text after that.
fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => {
            let texts = parts.iter().filter(|part| part["type"] == "text");
            texts.filter_map(|part| part["text"].as_str()).collect()
        }
        _ => String::new(),
    }
}

/// A single text without pictures, because models that read only text may refuse a list.
fn content(ask: &Ask) -> Value {
    let pictures = ask
        .parts
        .iter()
        .any(|part| matches!(part, Part::Picture(_)));
    if !pictures {
        let texts = ask.parts.iter().filter_map(|part| match part {
            Part::Text(text) => Some(text.as_str()),
            Part::Picture(_) => None,
        });
        let texts: Vec<_> = texts.chain(ask.note).collect();
        return texts.join("\n\n").into();
    }
    let text = |text: &str| json!({"type": "text", "text": text});
    let parts = ask.parts.iter().map(|part| match part {
        Part::Text(content) => text(content),
        Part::Picture(picture) => json!({
            "type": "image_url", "image_url": {"url": super::data_uri(picture)},
        }),
    });
    parts.chain(ask.note.map(text)).collect()
}
