//! Checks an answer against its JSON schema, because not every service does.

use serde_json::Value;

/// The JSON object in what a model wrote, which some wrap in explanations or a code block.
/// The error tells the model what to correct.
pub fn read(text: &str, schema: &Value) -> Result<Value, String> {
    let text = text.rsplit("</think>").next().unwrap_or(text);
    let object = text
        .find('{')
        .zip(text.rfind('}'))
        .and_then(|(first, last)| text.get(first..=last))
        .ok_or("The answer contains no JSON object.")?;
    let value = serde_json::from_str(object).map_err(|error| format!("Invalid JSON: {error}."))?;
    check(&value, schema, "The answer")?;
    Ok(value)
}

/// Knows what `Prompt::schema` may use.
fn check(value: &Value, schema: &Value, place: &str) -> Result<(), String> {
    let kinds = match &schema["type"] {
        Value::Array(kinds) => kinds.as_slice(),
        one => std::slice::from_ref(one),
    };
    if !kinds.iter().any(|kind| is(value, kind)) {
        return Err(format!("{place} must be of type {}.", schema["type"]));
    }
    if value.is_null() {
        return Ok(());
    }
    if let Some(allowed) = schema["enum"].as_array()
        && !allowed.contains(value)
    {
        return Err(format!("{place} must be one of {}.", schema["enum"]));
    }
    match value {
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                check(item, &schema["items"], &format!("{place}[{index}]"))?;
            }
        }
        Value::Object(fields) => {
            let known = &schema["properties"];
            for name in known.as_object().into_iter().flat_map(|known| known.keys()) {
                let field = fields
                    .get(name)
                    .ok_or_else(|| format!("{place} lacks {name:?}."))?;
                check(field, &known[name], &format!("{place}.{name}"))?;
            }
            if let Some(other) = fields.keys().find(|name| known.get(name).is_none()) {
                return Err(format!("{place} must not contain {other:?}."));
            }
        }
        _ => {}
    }
    Ok(())
}

fn is(value: &Value, kind: &Value) -> bool {
    match kind.as_str() {
        Some("object") => value.is_object(),
        Some("array") => value.is_array(),
        Some("string") => value.is_string(),
        Some("boolean") => value.is_boolean(),
        Some("number") => value.is_number(),
        Some("integer") => value.is_i64() || value.is_u64(),
        Some("null") => value.is_null(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "items": {"type": "array", "items": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "integer"},
                        "label": {"type": ["string", "null"]},
                        "kind": {"type": "string", "enum": ["a", "b"]},
                    },
                    "required": ["id", "label", "kind"],
                    "additionalProperties": false,
                }},
            },
            "required": ["items"],
            "additionalProperties": false,
        })
    }

    #[test]
    fn wrapped_answers_are_read() {
        let answer = r#"{"items":[{"id":1,"label":null,"kind":"a"}]}"#;
        for text in [
            answer.to_owned(),
            format!("```json\n{answer}\n```"),
            format!("<think>{{maybe}}</think>\nHere it is: {answer} Done."),
        ] {
            assert_eq!(read(&text, &schema()).unwrap()["items"][0]["id"], 1);
        }
    }

    #[test]
    fn the_error_names_what_is_wrong() {
        for (answer, expected) in [
            ("I cannot do that.", "no JSON object"),
            (r#"{"items":[}"#, "Invalid JSON"),
            ("{}", r#"The answer lacks "items"."#),
            (r#"{"items":{}}"#, "The answer.items must be of type"),
            (
                r#"{"items":[{"id":1.5,"label":"","kind":"a"}]}"#,
                "The answer.items[0].id must be",
            ),
            (
                r#"{"items":[{"id":1,"label":"","kind":"c"}]}"#,
                "items[0].kind must be one of",
            ),
            (r#"{"items":[],"more":1}"#, r#"must not contain "more""#),
        ] {
            let error = read(answer, &schema()).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }
}
