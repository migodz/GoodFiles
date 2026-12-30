//! Interactions: <https://ai.google.dev/api/interactions-api-v1>.

use super::service::{Ask, End, Format, Piece, Protocol, THINKING};
use crate::model::Part;
use serde_json::{Value, json};

pub struct Interactions {
    pub model: String,
}

impl Protocol for Interactions {
    fn body(&self, ask: &Ask) -> Value {
        let text = |text: &str| json!({"type": "text", "text": text});
        let input = ask.parts.iter().map(|part| match part {
            Part::Text(content) => text(content),
            Part::Picture(picture) => json!({
                "type": "image", "mime_type": picture.mime, "data": picture.data,
            }),
        });
        let input: Vec<_> = input.chain(ask.note.map(text)).collect();
        let mut body = json!({
            "model": self.model,
            "store": false,
            "stream": true,
            "system_instruction": ask.system,
            "input": input,
            "generation_config": {"max_output_tokens": ask.longest + THINKING},
        });
        if let Some((Format::Schema, schema)) = ask.format {
            body["response_format"] =
                json!({"type": "text", "mime_type": "application/json", "schema": schema});
        }
        if ask.tuned {
            body["generation_config"]["thinking_level"] = "low".into();
        }
        body
    }

    fn read(&self, event: &Value) -> Piece {
        if event["event_type"] == "step.delta" && event["delta"]["type"] == "text" {
            return Piece {
                text: event["delta"]["text"].as_str().unwrap_or_default().into(),
                end: None,
            };
        }
        let end = match event["interaction"]["status"].as_str() {
            Some("completed") => Some(End::Complete),
            Some("incomplete") => Some(End::Cut),
            Some("failed" | "cancelled") => Some(End::Lost),
            _ => None,
        };
        Piece {
            text: String::new(),
            end,
        }
    }
}
