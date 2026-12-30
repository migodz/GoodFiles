//! Responses: <https://developers.openai.com/api/reference/resources/responses>.

use super::service::{Ask, End, Format, Piece, Protocol, THINKING};
use crate::model::Part;
use serde_json::{Value, json};

pub struct Responses {
    pub model: String,
}

impl Protocol for Responses {
    fn body(&self, ask: &Ask) -> Value {
        let text = |text: &str| json!({"type": "input_text", "text": text});
        let content = ask.parts.iter().map(|part| match part {
            Part::Text(content) => text(content),
            Part::Picture(picture) => json!({
                "type": "input_image",
                "detail": "low",
                "image_url": super::data_uri(picture),
            }),
        });
        let content: Vec<_> = content.chain(ask.note.map(text)).collect();
        let mut body = json!({
            "model": self.model,
            "store": false,
            "stream": true,
            "input": [
                {"role": "system", "content": ask.system},
                {"role": "user", "content": content},
            ],
        });
        if let Some((Format::Schema, schema)) = ask.format {
            body["text"]["format"] =
                json!({"type": "json_schema", "name": "answer", "strict": true, "schema": schema});
        }
        if ask.tuned {
            body["max_output_tokens"] = (ask.longest + THINKING).into();
            body["reasoning"]["effort"] = "low".into();
        }
        body
    }

    fn read(&self, event: &Value) -> Piece {
        let end = match event["type"].as_str() {
            Some("response.output_text.delta") => {
                return Piece {
                    text: event["delta"].as_str().unwrap_or_default().into(),
                    end: None,
                };
            }
            Some("response.refusal.delta") => End::Refused,
            Some("response.failed") => End::Lost,
            Some("response.completed") => End::Complete,
            Some("response.incomplete") => {
                match event["response"]["incomplete_details"]["reason"].as_str() {
                    Some("content_filter") => End::Refused,
                    _ => End::Cut,
                }
            }
            _ => return Piece::default(),
        };
        Piece {
            text: String::new(),
            end: Some(end),
        }
    }
}
