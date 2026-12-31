//! Models of network services.
//!
//! Addresses, models and fields are those of the documentation in December 2026. Users can
//! enter other models, so every request that a service refuses is repeated in a simpler form.

mod aloud;
mod anthropic;
mod chat;
mod failure;
mod gemini;
mod hearing;
mod responses;
mod service;
#[cfg(test)]
mod tests;

pub use chat::ChatModel;
pub use service::{Format, Service, read_all};

use crate::address::Address;
use crate::http::{Http, Method, Request};
use failure::Failure;
use gf_contracts::ai::{CloudModel, CloudProvider, CloudSetup};
use gf_contracts::media::Picture;
use gf_contracts::{ErrorCode, Secret};
use gf_runtime::{CancelToken, Result};
use serde_json::{Map, Value, json};
use service::{Known, Protocol, THINKING};
use std::sync::Arc;
use std::time::Duration;

/// Identifier of the entry for any other compatible service.
pub const OTHER: &str = "other";

/// Services accept far more. Longer prompts would mostly cost more.
const ROOM: usize = 100_000;
/// For models about which nothing is known.
const SMALL_ROOM: usize = 32_000;
/// Local servers cut longer prompts without telling.
const LOCAL_ROOM: usize = 8_000;

const LONGEST_LIST: usize = 8 << 20;

const JSON_ONLY: &[Format] = &[Format::Json, Format::Text];
const ANY_FORMAT: &[Format] = &[Format::Schema, Format::Json, Format::Text];
const SCHEMA_OR_TEXT: &[Format] = &[Format::Schema, Format::Text];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Speaks {
    Anthropic,
    Responses,
    Gemini,
    Chat,
}

struct Provider {
    id: &'static str,
    name: &'static str,
    base_url: &'static str,
    models: &'static [&'static str],
    speaks: Speaks,
}

const fn provider(
    id: &'static str,
    name: &'static str,
    base_url: &'static str,
    models: &'static [&'static str],
    speaks: Speaks,
) -> Provider {
    Provider {
        id,
        name,
        base_url,
        models,
        speaks,
    }
}

/// Services with separate platforms for mainland China have two entries, because a key of one
/// does not work on the other.
#[rustfmt::skip]
const PROVIDERS: &[Provider] = &[
    provider("anthropic", "Claude", "https://api.anthropic.com/v1",
        &["claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5"], Speaks::Anthropic),
    provider("openai", "OpenAI", "https://api.openai.com/v1",
        &["gpt-6.2-sol", "gpt-6-luna", "gpt-6.3-astra"], Speaks::Responses),
    provider("gemini", "Gemini", "https://generativelanguage.googleapis.com/v1beta",
        &["gemini-3.8-flash", "gemini-3.5-flash-lite", "gemini-4-argon"], Speaks::Gemini),
    provider("deepseek", "DeepSeek", "https://api.deepseek.com",
        &["deepseek-v4-pro", "deepseek-flash"], Speaks::Chat),
    provider("qwen", "Qwen (aliyun.com)", "https://dashscope.aliyuncs.com/compatible-mode/v1",
        &["qwen4-max", "qwen3.8-flash"], Speaks::Chat),
    provider("qwenIntl", "Qwen (alibabacloud.com)", "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        &["qwen4-max", "qwen3.8-flash"], Speaks::Chat),
    provider("kimi", "Kimi (kimi.com)", "https://api.moonshot.cn/v1",
        &["kimi-k3.1-pro", "kimi-k3.2-flash"], Speaks::Chat),
    provider("kimiIntl", "Kimi (kimi.ai)", "https://api.moonshot.ai/v1",
        &["kimi-k3.1-pro", "kimi-k3.2-flash"], Speaks::Chat),
    provider("glm", "GLM (bigmodel.cn)", "https://open.bigmodel.cn/api/paas/v4",
        &["glm-5.4", "glm-5.3-flash"], Speaks::Chat),
    provider("glmIntl", "GLM (z.ai)", "https://api.z.ai/api/paas/v4",
        &["glm-5.4", "glm-5.3-flash"], Speaks::Chat),
    provider("grok", "Grok", "https://api.grok.com/v1",
        &["grok-4.7"], Speaks::Responses),
    provider("mistral", "Mistral", "https://api.mistral.ai/v1",
        &["mistral-large-latest", "mistral-small-latest"], Speaks::Chat),
    provider("openrouter", "OpenRouter", "https://openrouter.ai/api/v1",
        &[], Speaks::Chat),
    provider("ollama", "Ollama", "http://localhost:11434/v1",
        &[], Speaks::Chat),
    provider("lmstudio", "LM Studio", "http://localhost:1234/v1",
        &[], Speaks::Chat),
    provider(OTHER, "", "",
        &[], Speaks::Chat),
];

pub fn providers() -> Vec<CloudProvider> {
    let entry = |provider: &Provider| CloudProvider {
        id: provider.id.into(),
        name: provider.name.into(),
        base_url: provider.base_url.into(),
        models: provider
            .models
            .iter()
            .map(|model| (*model).into())
            .collect(),
    };
    PROVIDERS.iter().map(entry).collect()
}

pub fn is_provider(id: &str) -> bool {
    find(id).is_ok()
}

/// What the interface may know about a checked setup.
pub fn describe(setup: &CloudSetup) -> Result<CloudModel> {
    let name = find(&setup.provider)?.name;
    Ok(CloudModel {
        provider: setup.provider.clone(),
        provider_name: if name.is_empty() {
            Address::parse(&setup.base_url)?.host
        } else {
            name.into()
        },
        base_url: setup.base_url.clone(),
        model: setup.model.clone(),
    })
}

/// `setup` was checked by [`crate::setup::check`].
pub fn connect(setup: &CloudSetup, http: Arc<dyn Http>) -> Result<Service> {
    let provider = find(&setup.provider)?;
    let model = setup.model.clone();
    let protocol: Box<dyn Protocol> = match provider.speaks {
        Speaks::Anthropic => Box::new(anthropic::Messages { model }),
        Speaks::Responses => Box::new(responses::Responses { model }),
        Speaks::Gemini => Box::new(gemini::Interactions { model }),
        Speaks::Chat => {
            let mut service = chat_model(provider, setup)?.over(http);
            service.ears = hearing::ears(setup);
            return Ok(service);
        }
    };
    Ok(Service {
        name: setup.model.clone(),
        room: ROOM,
        parallel: 4,
        http,
        url: ask_url(provider, setup),
        headers: key_header(provider, setup).into_iter().collect(),
        protocol,
        formats: SCHEMA_OR_TEXT,
        pause: Duration::from_secs(1),
        known: Known::default(),
        ears: hearing::ears(setup),
    })
}

fn chat_model(provider: &Provider, setup: &CloudSetup) -> Result<ChatModel> {
    let local = Address::parse(&setup.base_url)?.is_this_computer();
    let thinking = |field| Some((field, THINKING));
    // Little thinking, which these tasks do not need and which takes long.
    let (extra, limit, formats) = match provider.id {
        "deepseek" => (
            json!({"thinking": {"type": "disabled"}}),
            thinking("max_tokens"),
            JSON_ONLY,
        ),
        // With a limit, the service cuts JSON.
        "qwen" | "qwenIntl" => (json!({"enable_thinking": false}), None, ANY_FORMAT),
        "kimi" | "kimiIntl" => (
            json!({"reasoning_effort": "low"}),
            thinking("max_completion_tokens"),
            ANY_FORMAT,
        ),
        "glm" | "glmIntl" => (
            json!({"reasoning_effort": "low"}),
            thinking("max_tokens"),
            JSON_ONLY,
        ),
        "mistral" => (
            mistral_effort(&setup.model),
            thinking("max_tokens"),
            ANY_FORMAT,
        ),
        // Passes the schema on only to some of its models, and does not tell.
        "openrouter" => (json!({}), thinking("max_tokens"), JSON_ONLY),
        _ => (json!({}), None, ANY_FORMAT),
    };
    let unknown = matches!(provider.id, "openrouter" | OTHER);
    Ok(ChatModel {
        name: setup.model.clone(),
        url: ask_url(provider, setup),
        key: setup.api_key.clone(),
        model: setup.model.clone(),
        extra: match extra {
            Value::Object(extra) => extra,
            _ => Map::new(),
        },
        limit,
        formats,
        room: match (local, unknown) {
            (true, _) => LOCAL_ROOM,
            (_, true) => SMALL_ROOM,
            _ => ROOM,
        },
        parallel: if local { 1 } else { 4 },
    })
}

/// Its models know different efforts, and the largest one always thinks.
fn mistral_effort(model: &str) -> Value {
    if model.starts_with("mistral-large") {
        json!({"reasoning_effort": "low"})
    } else if model.starts_with("mistral-small") || model == "mistral-medium-3-5" {
        json!({"reasoning_effort": "none"})
    } else {
        json!({})
    }
}

/// Checks address and key of a checked setup, free of charge. Empty when the service does not
/// tell its models. Fails with `notFound` when there is no such service at the address.
pub fn list_models(
    setup: &CloudSetup,
    http: &dyn Http,
    cancel: &CancelToken,
) -> Result<Vec<String>> {
    let provider = find(&setup.provider)?;
    let query = match provider.speaks {
        Speaks::Anthropic => "?limit=1000",
        Speaks::Gemini => "?pageSize=1000",
        Speaks::Responses | Speaks::Chat => "",
    };
    let mut headers: Vec<_> = key_header(provider, setup).into_iter().collect();
    if provider.speaks == Speaks::Anthropic {
        let (name, value) = anthropic::VERSION;
        headers.push((name.into(), value.into()));
    }
    let send = |method, url, headers: &[(String, String)], body: &[u8]| {
        let response = http.send(
            &Request {
                method,
                url,
                headers: headers.to_vec(),
                body: body.to_vec(),
                quiet: None,
            },
            cancel,
        )?;
        let body = read_all(response.body, LONGEST_LIST, cancel)?;
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        Result::Ok((response.status, body))
    };
    let failed = |status, body: &Value| match failure::of_status(status, body, None) {
        Failure::Refused(_) => None,
        Failure::Final(error) | Failure::Passing(error, _) => Some(error),
    };

    let list = format!("{}/models{query}", setup.base_url);
    let (status, body) = send(Method::Get, list, &headers, &[])?;
    let models = match status {
        200 => read_models(&body),
        _ => match failed(status, &body) {
            Some(error) => return Err(error),
            None if matches!(status, 404 | 405 | 501) => None,
            // Its documentation gives this status for a wrong key.
            None if provider.id == "grok" => return Err(ErrorCode::Unauthorized.into()),
            None => return Err(ErrorCode::Internal.into()),
        },
    };
    let may_lack_list = matches!(provider.id, "qwen" | "qwenIntl" | "glm" | "glmIntl" | OTHER);
    if models.is_none() && !may_lack_list {
        return Err(ErrorCode::NotFound.into());
    }
    // Some lists are missing, and some do not need the key. A request without a model reaches
    // the check of the key and goes no further.
    if models.is_none() || matches!(provider.id, "openrouter" | OTHER) {
        headers.push(("Content-Type".into(), "application/json".into()));
        let (status, body) = send(Method::Post, ask_url(provider, setup), &headers, b"{}")?;
        let refused = matches!(status, 401 | 403)
            .then(|| failed(status, &body))
            .flatten();
        if let Some(error) = refused {
            return Err(error);
        }
        if models.is_none() && (matches!(status, 404 | 405) || body.is_null()) {
            return Err(ErrorCode::NotFound.into());
        }
    }
    Ok(models.unwrap_or_default())
}

fn read_models(body: &Value) -> Option<Vec<String>> {
    let list = ["data", "models"]
        .iter()
        .find_map(|name| match body.get(name)? {
            // Older versions of Ollama say this when no model is installed.
            Value::Null => Some(&[][..]),
            list => list.as_array().map(Vec::as_slice),
        })?;
    let id = |model: &Value| {
        let id = model["id"].as_str().or(model["name"].as_str())?;
        Some(id.strip_prefix("models/").unwrap_or(id).to_owned())
    };
    Some(list.iter().filter_map(id).collect())
}

fn find(id: &str) -> Result<&'static Provider> {
    let found = PROVIDERS.iter().find(|provider| provider.id == id);
    found.ok_or_else(|| ErrorCode::InvalidRequest.into())
}

fn ask_url(provider: &Provider, setup: &CloudSetup) -> String {
    let path = match provider.speaks {
        Speaks::Anthropic => "messages",
        Speaks::Responses => "responses",
        Speaks::Gemini => "interactions",
        Speaks::Chat => "chat/completions",
    };
    format!("{}/{path}", setup.base_url)
}

fn key_header(provider: &Provider, setup: &CloudSetup) -> Option<(String, String)> {
    let Secret(key) = setup.api_key.clone()?;
    Some(match provider.speaks {
        Speaks::Anthropic => ("x-api-key".into(), key),
        Speaks::Gemini => ("x-goog-api-key".into(), key),
        Speaks::Responses | Speaks::Chat => ("Authorization".into(), format!("Bearer {key}")),
    })
}

fn data_uri(picture: &Picture) -> String {
    format!("data:{};base64,{}", picture.mime, picture.data)
}
