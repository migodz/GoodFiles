//! Messages: <https://platform.claude.com/docs/en/api/messages>.

use super::service::{Ask, End, Format, Piece, Protocol, THINKING};
use crate::model::Part;
use serde_json::{Value, json};

pub const VERSION: (&str, &str) = ("anthropic-version", "2026-10-21");

pub struct Messages {
    pub model: String,
}

impl Protocol for Messages {
    fn body(&self, ask: &Ask) -> Value {
        let text = |text: &str| json!({"type": "text", "text": text});
        let content = ask.parts.iter().map(|part| match part {
            Part::Text(content) => text(content),
            Part::Picture(picture) => json!({"type": "image", "source": {
                "type": "base64", "media_type": picture.mime, "data": picture.data,
            }}),
        });
        let content: Vec<_> = content.chain(ask.note.map(text)).collect();
        let mut body = json!({
            "model": self.model,
            "max_tokens": ask.longest + THINKING,
            "stream": true,
            "system": ask.system,
            "messages": [{"role": "user", "content": content}],
        });
        if let Some((Format::Schema, schema)) = ask.format {
            body["output_config"]["format"] = json!({"type": "json_schema", "schema": schema});
        }
        if ask.tuned {
            body["output_config"]["effort"] = "low".into();
            // Another model answers what this one declines by mistake.
            body["fallbacks"] = "default".into();
        }
        body
    }

    fn read(&self, event: &Value) -> Piece {
        match event["type"].as_str() {
            Some("content_block_delta") if event["delta"]["type"] == "text_delta" => Piece {
                text: event["delta"]["text"].as_str().unwrap_or_default().into(),
                end: None,
            },
            Some("message_delta") => Piece {
                text: String::new(),
                end: event["delta"]["stop_reason"]
                    .as_str()
                    .map(|reason| match reason {
                        "refusal" => End::Refused,
                        "schema_enforcement_failed" => End::Unfit,
                        "max_tokens" | "model_context_window_exceeded" => End::Cut,
                        _ => End::Complete,
                    }),
            },
            _ => Piece::default(),
        }
    }

    fn headers(&self, tuned: bool) -> Vec<(String, String)> {
        let beta = ("anthropic-beta", "server-side-fallback-2026-07-01");
        let headers = [Some(VERSION), tuned.then_some(beta)];
        let headers = headers.into_iter().flatten();
        headers
            .map(|(name, value)| (name.into(), value.into()))
            .collect()
    }
}
