//! The services are played by recorded answers.

use super::*;
use crate::http::Response;
use crate::model::{Answer, Model, Part, Prompt};
use crate::setup;
use std::collections::VecDeque;
use std::io::{self, Read};
use std::sync::Mutex;

pub(super) const KEY: &str = "sk-very-secret";

pub(super) type Reply = Result<(u16, &'static str, String)>;

/// Answers one request after the other and remembers them.
#[derive(Default)]
pub(super) struct Fake {
    replies: Mutex<VecDeque<Reply>>,
    requests: Mutex<Vec<Request>>,
}

/// One byte after the other, because pieces of the network do not end where events do.
struct Slow(io::Cursor<String>, CancelToken);

impl Read for Slow {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.1.is_cancelled() {
            return Err(io::Error::other("cancelled"));
        }
        self.0.read(&mut buffer[..1])
    }
}

impl Http for Fake {
    fn send(&self, request: &Request, cancel: &CancelToken) -> Result<Response> {
        self.requests.lock().unwrap().push(request.clone());
        let reply = self.replies.lock().unwrap().pop_front();
        let (status, pause, body) = reply.expect("one request too many")?;
        Ok(Response {
            status,
            headers: vec![("retry-after".into(), pause.into())],
            body: Box::new(Slow(io::Cursor::new(body), cancel.clone())),
        })
    }
}

impl Fake {
    pub(super) fn with(replies: impl IntoIterator<Item = Reply>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into_iter().collect()),
            requests: Mutex::default(),
        })
    }

    pub(super) fn requests(&self) -> Vec<Request> {
        let requests = std::mem::take(&mut *self.requests.lock().unwrap());
        assert!(
            self.replies.lock().unwrap().is_empty(),
            "a reply was not used"
        );
        requests
    }

    pub(super) fn bodies(&self) -> Vec<Value> {
        let requests = self.requests();
        let body = |request: &Request| serde_json::from_slice(&request.body).unwrap();
        requests.iter().map(body).collect()
    }
}

fn stream(events: &[Value]) -> Reply {
    let events = events
        .iter()
        .map(|event| format!("event: x\ndata: {event}\n\n"));
    Ok((200, "", events.collect()))
}

pub(super) fn error(status: u16, body: Value) -> Reply {
    Ok((status, "", body.to_string()))
}

/// An answer of a chat service.
fn chat(text: &str) -> Reply {
    stream(&[
        json!({"choices": [{"delta": {"role": "assistant", "content": ""}, "finish_reason": null}]}),
        json!({"choices": [{"delta": {"reasoning_content": "Hm."}, "finish_reason": null}]}),
        json!({"choices": [{"delta": {"content": text}, "finish_reason": null}]}),
        json!({"choices": [{"delta": {}, "finish_reason": "stop"}]}),
    ])
}

pub(super) fn setup_of(provider: &str) -> CloudSetup {
    let entry = find(provider).unwrap();
    let url = match entry.base_url {
        "" => "https://ai.example.com/v1",
        url => url,
    };
    let entered = CloudSetup {
        provider: provider.into(),
        base_url: url.into(),
        model: entry.models.first().unwrap_or(&"some-model").to_string(),
        api_key: Some(Secret(KEY.into())),
    };
    setup::check(entered, None).unwrap()
}

pub(super) fn service(provider: &str, http: &Arc<Fake>) -> Service {
    let mut service = connect(&setup_of(provider), http.clone()).unwrap();
    service.pause = Duration::from_millis(1);
    service
}

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {"name": {"type": "string"}},
        "required": ["name"],
        "additionalProperties": false,
    })
}

fn plain() -> Prompt {
    Prompt {
        system: "Name it.".into(),
        parts: vec![Part::Text("A cat.".into())],
        schema: None,
        longest: 100,
    }
}

fn shaped() -> Prompt {
    Prompt {
        schema: Some(schema()),
        ..plain()
    }
}

fn pictured() -> Prompt {
    let mut prompt = shaped();
    prompt.parts.push(Part::Picture(Picture {
        mime: "image/jpeg".into(),
        data: "QUJD".into(),
    }));
    prompt
}

/// Checks that the pieces make up the answer.
fn ask(service: &Service, prompt: &Prompt) -> Result<Answer> {
    let mut pieces = String::new();
    let answer = service.ask(prompt, &CancelToken::new(), &mut |piece| {
        pieces.push_str(piece)
    });
    if let Ok(answer) = &answer
        && (prompt.schema.is_none() || !answer.cut)
    {
        assert_eq!(answer.text, pieces);
    }
    answer
}

fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    let found = request.headers.iter().find(|(key, _)| key == name);
    found.map(|(_, value)| value.as_str())
}

fn failure(provider: &str, reply: Reply) -> ErrorCode {
    ask(&service(provider, &Fake::with([reply])), &plain())
        .unwrap_err()
        .code
}

#[test]
fn anthropic_messages() {
    let http = Fake::with([stream(&[
        json!({"type": "message_start", "message": {"type": "message", "content": [], "stop_reason": null}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "x"}}),
        json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "ping"}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "{\"name\":"}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "\"猫\"}"}}),
        json!({"type": "content_block_stop", "index": 1}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 12}}),
        json!({"type": "message_stop"}),
    ])]);
    let answer = ask(&service("anthropic", &http), &pictured()).unwrap();
    assert_eq!(answer.text, r#"{"name":"猫"}"#);
    let request = &http.requests()[0];
    assert_eq!(request.url, "https://api.anthropic.com/v1/messages");
    assert_eq!(header(request, "x-api-key"), Some(KEY));
    assert_eq!(header(request, "anthropic-version"), Some("2026-10-21"));
    assert_eq!(
        serde_json::from_slice::<Value>(&request.body).unwrap(),
        json!({
            "model": "claude-opus-5-6",
            "max_tokens": 16_100,
            "stream": true,
            "system": "Name it.",
            "messages": [{"role": "user", "content": [
                {"type": "text", "text": "A cat."},
                {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "QUJD"}},
            ]}],
            "output_config": {
                "effort": "low",
                "format": {"type": "json_schema", "schema": schema()},
            },
            "fallbacks": "default",
        })
    );
}

#[test]
fn openai_responses() {
    let http = Fake::with([stream(&[
        json!({"type": "response.created", "response": {"status": "in_progress", "error": null, "incomplete_details": null}}),
        json!({"type": "response.output_item.added", "item": {"type": "reasoning"}}),
        json!({"type": "response.output_text.delta", "delta": "{\"name\":\"cat\"}"}),
        json!({"type": "response.output_text.done", "text": "{\"name\":\"cat\"}"}),
        json!({"type": "response.completed", "response": {"status": "completed", "error": null}}),
    ])]);
    let answer = ask(&service("openai", &http), &pictured()).unwrap();
    assert_eq!(answer.text, r#"{"name":"cat"}"#);
    let request = &http.requests()[0];
    assert_eq!(request.url, "https://api.openai.com/v1/responses");
    assert_eq!(
        header(request, "Authorization"),
        Some(&*format!("Bearer {KEY}"))
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&request.body).unwrap(),
        json!({
            "model": "gpt-6.2-sol",
            "store": false,
            "stream": true,
            "reasoning": {"effort": "low"},
            "max_output_tokens": 16_100,
            "input": [
                {"role": "system", "content": "Name it."},
                {"role": "user", "content": [
                    {"type": "input_text", "text": "A cat."},
                    {"type": "input_image", "detail": "low", "image_url": "data:image/jpeg;base64,QUJD"},
                ]},
            ],
            "text": {"format": {
                "type": "json_schema", "name": "answer", "strict": true, "schema": schema(),
            }},
        })
    );
}

#[test]
fn gemini_interactions() {
    let http = Fake::with([Ok((
        200,
        "",
        [
            json!({"interaction": {"id": "a", "status": "in_progress"}, "event_type": "interaction.created"}),
            json!({"index": 0, "step": {"type": "thought"}, "event_type": "step.start"}),
            json!({"index": 0, "delta": {"type": "thought_signature", "signature": "x"}, "event_type": "step.delta"}),
            json!({"index": 1, "delta": {"type": "text", "text": "{\"name\":\"cat\"}"}, "event_type": "step.delta"}),
            json!({"interaction": {"id": "a", "status": "completed", "usage": {}}, "event_type": "interaction.completed"}),
        ]
        .map(|event| format!("event: x\ndata: {event}\n\n"))
        .concat()
            + "event: done\ndata: [DONE]\n\n",
    ))]);
    let answer = ask(&service("gemini", &http), &pictured()).unwrap();
    assert_eq!(answer.text, r#"{"name":"cat"}"#);
    let request = &http.requests()[0];
    assert_eq!(
        request.url,
        "https://generativelanguage.googleapis.com/v1beta/interactions"
    );
    assert_eq!(header(request, "x-goog-api-key"), Some(KEY));
    assert_eq!(
        serde_json::from_slice::<Value>(&request.body).unwrap(),
        json!({
            "model": "gemini-3.8-flash",
            "store": false,
            "stream": true,
            "system_instruction": "Name it.",
            "input": [
                {"type": "text", "text": "A cat."},
                {"type": "image", "mime_type": "image/jpeg", "data": "QUJD"},
            ],
            "generation_config": {"max_output_tokens": 16_100, "thinking_level": "low"},
            "response_format": {"type": "text", "mime_type": "application/json", "schema": schema()},
        })
    );
}

#[test]
fn chat_completions() {
    let http = Fake::with([chat(r#"{"name":"cat"}"#), chat("Cat.")]);
    let kimi = service("kimi", &http);
    assert_eq!(ask(&kimi, &pictured()).unwrap().text, r#"{"name":"cat"}"#);
    assert_eq!(ask(&kimi, &plain()).unwrap().text, "Cat.");
    let requests = http.requests();
    assert_eq!(
        requests[0].url,
        "https://api.moonshot.cn/v1/chat/completions"
    );
    let bodies = requests
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap());
    let bodies: Vec<Value> = bodies.collect();
    assert_eq!(
        bodies[0],
        json!({
            "model": "kimi-k3.1-pro",
            "stream": true,
            "max_completion_tokens": 16_100,
            "reasoning_effort": "low",
            "messages": [
                {"role": "system", "content": "Name it."},
                {"role": "user", "content": [
                    {"type": "text", "text": "A cat."},
                    {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,QUJD"}},
                ]},
            ],
            "response_format": {"type": "json_schema", "json_schema": {
                "name": "answer", "strict": true, "schema": schema(),
            }},
        })
    );
    assert_eq!(bodies[1]["messages"][1]["content"], "A cat.");
    assert!(bodies[1]["response_format"].is_null());
}

#[test]
fn services_that_know_only_json_get_the_schema_in_words() {
    let http = Fake::with([chat(r#"{"name":"cat"}"#)]);
    ask(&service("deepseek", &http), &shaped()).unwrap();
    let body = &http.bodies()[0];
    assert_eq!(body["response_format"], json!({"type": "json_object"}));
    assert_eq!(body["thinking"], json!({"type": "disabled"}));
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("Name it.") && system.ends_with(&schema().to_string()));
}

#[test]
fn a_refused_request_becomes_simpler_and_that_is_remembered() {
    let refused = || {
        error(
            400,
            json!({"error": {"message": "unknown field", "type": "invalid_request_error"}}),
        )
    };
    let good = || chat(r#"{"name":"cat"}"#);
    let http = Fake::with([refused(), refused(), good(), good(), chat("Cat.")]);
    let other = service("other", &http);
    ask(&other, &shaped()).unwrap();
    ask(&other, &shaped()).unwrap();
    ask(&other, &plain()).unwrap();
    let formats: Vec<_> = http
        .bodies()
        .iter()
        .map(|body| body["response_format"]["type"].clone())
        .collect();
    assert_eq!(
        formats,
        [
            json!("json_schema"),
            json!("json_object"),
            json!(null),
            json!(null),
            json!(null)
        ]
    );

    // Older models do not know the settings of newer ones.
    let http = Fake::with([
        refused(),
        stream(&[
            json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Cat."}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
        ]),
    ]);
    ask(&service("anthropic", &http), &plain()).unwrap();
    let requests = http.requests();
    assert!(header(&requests[0], "anthropic-beta").is_some());
    assert!(header(&requests[1], "anthropic-beta").is_none());
    let simple: Value = serde_json::from_slice(&requests[1].body).unwrap();
    assert!(simple["fallbacks"].is_null() && simple["output_config"].is_null());
}

#[test]
fn when_nothing_simpler_helps_the_first_reason_counts() {
    let missing = || error(404, json!({"error": {"message": "x"}}));
    let refused = || error(400, json!({}));
    let http = Fake::with([missing(), refused()]);
    let result = ask(&service("other", &http), &plain());
    assert_eq!(result.unwrap_err().code, ErrorCode::ModelMissing);
    // The model cannot see.
    let http = Fake::with(std::iter::repeat_with(refused).take(6));
    let result = ask(&service("other", &http), &pictured());
    assert_eq!(result.unwrap_err().code, ErrorCode::ModelUnsupported);
}

#[test]
fn an_unusable_answer_is_corrected_once() {
    let http = Fake::with([
        chat(r#"{"title":"cat"}"#),
        chat("```json\n{\"name\":\"cat\"}\n```"),
    ]);
    assert_eq!(
        ask(&service("other", &http), &shaped()).unwrap().text,
        r#"{"name":"cat"}"#
    );
    let bodies = http.bodies();
    let user = bodies[1]["messages"][1]["content"].as_str().unwrap();
    assert!(user.starts_with("A cat."), "{user}");
    assert!(
        user.contains(r#"lacks "name""#) && user.ends_with(r#"{"title":"cat"}"#),
        "{user}"
    );
    // The service may have ignored the schema.
    let system = bodies[1]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("additionalProperties"));

    let http = Fake::with([chat("no"), chat("no")]);
    let result = ask(&service("other", &http), &shaped());
    assert_eq!(result.unwrap_err().code, ErrorCode::Internal);
}

#[test]
fn passing_failures_are_repeated_until_text_was_handed_over() {
    let lost = || Err(ErrorCode::Network.into());
    let busy = || {
        error(
            529,
            json!({"type": "error", "error": {"type": "overloaded_error"}}),
        )
    };
    let half = || stream(&[json!({"choices": [{"delta": {"content": "Ca"}}]})]);

    let http = Fake::with([lost(), busy(), error(500, json!(null)), chat("Cat.")]);
    assert_eq!(
        ask(&service("other", &http), &plain()).unwrap().text,
        "Cat."
    );
    let http = Fake::with([busy(), busy(), busy(), busy()]);
    let result = ask(&service("other", &http), &plain());
    assert_eq!(result.unwrap_err().code, ErrorCode::RateLimited);
    // The service would like a pause of a minute.
    let http = Fake::with([Ok((429, "60", "{}".into()))]);
    let result = ask(&service("other", &http), &plain());
    assert_eq!(result.unwrap_err().code, ErrorCode::RateLimited);

    assert_eq!(failure("other", half()), ErrorCode::Network);
    let http = Fake::with([half(), chat(r#"{"name":"cat"}"#)]);
    ask(&service("other", &http), &shaped()).unwrap();
    http.requests();
}

#[test]
fn errors_of_the_services_have_their_code() {
    use ErrorCode::*;
    for (provider, status, body, code) in [
        (
            "anthropic",
            401,
            json!({"type": "error", "error": {"type": "authentication_error", "message": KEY}}),
            Unauthorized,
        ),
        (
            "anthropic",
            402,
            json!({"type": "error", "error": {"type": "billing_error"}}),
            QuotaExceeded,
        ),
        (
            "anthropic",
            429,
            json!({"type": "error", "error": {"type": "rate_limit_error", "details": {"error_code": "enforced_spend_limit_reached"}}}),
            QuotaExceeded,
        ),
        (
            "openai",
            401,
            json!({"error": {"code": "invalid_api_key", "type": "invalid_request_error"}}),
            Unauthorized,
        ),
        (
            "openai",
            429,
            json!({"error": {"code": "insufficient_quota", "type": "insufficient_quota"}}),
            QuotaExceeded,
        ),
        (
            "openai",
            429,
            json!({"error": {"code": "project_spend_limit_exceeded"}}),
            QuotaExceeded,
        ),
        (
            "openai",
            404,
            json!({"error": {"code": "model_not_found"}}),
            ModelMissing,
        ),
        (
            "openai",
            400,
            json!({"error": {"code": "context_length_exceeded"}}),
            TooLarge,
        ),
        (
            "openai",
            400,
            json!({"error": {
                "code": 400,
                "message": "the request exceeds the available context size",
                "type": "exceed_context_size_error",
                "n_prompt_tokens": 9000,
                "n_ctx": 8192,
            }}),
            TooLarge,
        ),
        (
            "gemini",
            400,
            json!({"error": {"code": 400, "status": "INVALID_ARGUMENT", "details": [{"reason": "API_KEY_INVALID"}]}}),
            Unauthorized,
        ),
        (
            "deepseek",
            402,
            json!({"error": {"message": "Insufficient Balance"}}),
            QuotaExceeded,
        ),
        (
            "qwen",
            403,
            json!({"error": {"code": "Arrearage", "type": "Arrearage"}}),
            QuotaExceeded,
        ),
        (
            "qwen",
            400,
            json!({"error": {"code": "data_inspection_failed"}}),
            Internal,
        ),
        (
            "kimi",
            429,
            json!({"error": {"type": "exceeded_current_quota_error"}}),
            QuotaExceeded,
        ),
        (
            "kimi",
            401,
            json!({"error": {"type": "invalid_authentication_error"}}),
            Unauthorized,
        ),
        (
            "glm",
            429,
            json!({"error": {"code": "1113", "message": "余额不足"}}),
            QuotaExceeded,
        ),
        ("glm", 400, json!({"error": {"code": "1261"}}), TooLarge),
        ("glm", 400, json!({"error": {"code": "1211"}}), ModelMissing),
        ("other", 413, json!("<html>"), TooLarge),
        ("other", 307, json!(null), Network),
        ("other", 407, json!(null), Network),
    ] {
        let name = format!("{provider} {status} {body}");
        let service = service(provider, &Fake::with([error(status, body)]));
        let error = ask(&service, &plain()).unwrap_err();
        assert_eq!(error.code, code, "{name}");
        assert!(!format!("{error:?}").contains(KEY));
    }
}

#[test]
fn an_answer_can_end_early() {
    let text = json!({"choices": [{"delta": {"content": "Ca"}}]});
    let ended = |reason: &str| {
        stream(&[
            text.clone(),
            json!({"choices": [{"delta": {}, "finish_reason": reason}]}),
        ])
    };
    let http = Fake::with([ended("length")]);
    let answer = ask(&service("other", &http), &plain()).unwrap();
    assert_eq!((answer.text.as_str(), answer.cut), ("Ca", true));
    assert_eq!(
        failure("other", ended("content_filter")),
        ErrorCode::Internal
    );
    assert_eq!(failure("glm", ended("network_error")), ErrorCode::Network);
    // The server knows no limit.
    let http = Fake::with([chat(&"cat ".repeat(1000))]);
    assert!(ask(&service("ollama", &http), &plain()).unwrap().cut);

    let event = |provider, event| failure(provider, stream(&[event]));
    for (provider, end, code) in [
        (
            "anthropic",
            json!({"type": "message_delta", "delta": {"stop_reason": "refusal"}}),
            ErrorCode::Internal,
        ),
        (
            "openai",
            json!({"type": "response.refusal.delta", "delta": "I"}),
            ErrorCode::Internal,
        ),
        (
            "openai",
            json!({"type": "response.failed", "response": {"error": {"code": "insufficient_quota"}}}),
            ErrorCode::QuotaExceeded,
        ),
        (
            "openrouter",
            json!({"error": {"code": 402, "message": "x"}, "choices": [{"finish_reason": "error"}]}),
            ErrorCode::QuotaExceeded,
        ),
    ] {
        assert_eq!(event(provider, end), code, "{provider}");
    }
    for (provider, end) in [
        (
            "anthropic",
            json!({"type": "message_delta", "delta": {"stop_reason": "max_tokens"}}),
        ),
        (
            "openai",
            json!({"type": "response.incomplete", "response": {"error": null, "incomplete_details": {"reason": "max_output_tokens"}}}),
        ),
        (
            "gemini",
            json!({"event_type": "interaction.completed", "interaction": {"status": "incomplete"}}),
        ),
    ] {
        let http = Fake::with([stream(&[end])]);
        assert!(
            ask(&service(provider, &http), &plain()).unwrap().cut,
            "{provider}"
        );
    }
}

#[test]
fn cancelling_ends_answers_and_pauses() {
    let http = Fake::with([chat("Cat.")]);
    let cancel = CancelToken::new();
    let result = service("other", &http).ask(&plain(), &cancel, &mut |_| cancel.cancel());
    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);

    let http = Fake::with([Ok((429, "20", "{}".into()))]);
    let cancel = CancelToken::new();
    let later = cancel.clone();
    let start = std::time::Instant::now();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        later.cancel();
    });
    let result = service("other", &http).ask(&plain(), &cancel, &mut |_| {});
    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_test_lists_the_models_without_using_one() {
    let list = |provider: &str, replies: Vec<Reply>| {
        let http = Fake::with(replies);
        let result = list_models(&setup_of(provider), &*http, &CancelToken::new());
        (result.map_err(|error| error.code), http.requests())
    };
    let (models, requests) = list(
        "anthropic",
        vec![error(
            200,
            json!({"data": [{"id": "claude-a", "type": "model"}], "has_more": false}),
        )],
    );
    assert_eq!(models.unwrap(), ["claude-a"]);
    assert_eq!(
        requests[0].url,
        "https://api.anthropic.com/v1/models?limit=1000"
    );
    assert!(header(&requests[0], "anthropic-version").is_some());

    let (models, requests) = list(
        "gemini",
        vec![error(200, json!({"models": [{"name": "models/gemini-a"}]}))],
    );
    assert_eq!(models.unwrap(), ["gemini-a"]);
    assert_eq!(header(&requests[0], "x-goog-api-key"), Some(KEY));

    let (denied, _) = list(
        "deepseek",
        vec![error(401, json!({"error": {"message": KEY}}))],
    );
    assert_eq!(denied.unwrap_err(), ErrorCode::Unauthorized);

    // The list is public, so it says nothing about the key.
    let public = || error(200, json!({"data": [{"id": "a"}]}));
    let (denied, requests) = list(
        "openrouter",
        vec![public(), error(401, json!({"error": {"code": 401}}))],
    );
    assert_eq!(denied.unwrap_err(), ErrorCode::Unauthorized);
    assert_eq!(requests[1].body, b"{}");
    let (models, _) = list(
        "openrouter",
        vec![public(), error(400, json!({"error": {"code": 400}}))],
    );
    assert_eq!(models.unwrap(), ["a"]);

    // Ollama without a model.
    let empty = error(200, json!({"object": "list", "data": null}));
    let (models, _) = list("ollama", vec![empty]);
    assert_eq!(models.unwrap(), Vec::<String>::new());

    // No list, but a service.
    let nothing = || error(404, json!({"error": "not found"}));
    let (models, _) = list("other", vec![nothing(), error(422, json!({"error": {}}))]);
    assert_eq!(models.unwrap(), Vec::<String>::new());
    // Some other website.
    let page = || Ok((200, "", "<html>".into()));
    for replies in [vec![nothing(), nothing()], vec![page(), page()]] {
        assert_eq!(list("other", replies).0.unwrap_err(), ErrorCode::NotFound);
    }
}

#[test]
fn every_provider_can_be_set_up() {
    for provider in providers() {
        let setup = setup_of(&provider.id);
        let known = describe(&setup).unwrap();
        assert!(!known.provider_name.is_empty());
        assert!(!format!("{known:?}").contains(KEY));
        assert!(provider.base_url.is_empty() || known.base_url == provider.base_url);
        connect(&setup, Fake::with([])).unwrap();
    }
    assert_eq!(
        describe(&setup_of("other")).unwrap().provider_name,
        "ai.example.com"
    );
}

#[test]
fn thoughts_of_mistral_are_left_out() {
    // A list with thoughts, a list with their end and the first text, then only text.
    let phases = |first: &str, second: &str| {
        let chunk = |content: Value| json!({"choices": [{"index": 0, "delta": {"content": content}, "finish_reason": null}]});
        let thought =
            |text: &str| json!({"type": "thinking", "thinking": [{"type": "text", "text": text}]});
        stream(&[
            chunk(json!([thought("A cat? {")])),
            chunk(json!([thought("Yes.")])),
            chunk(json!([thought(""), {"type": "text", "text": first}])),
            chunk(json!(second)),
            json!({"choices": [{"index": 0, "delta": {"content": ""}, "finish_reason": "stop"}]}),
        ])
    };
    let http = Fake::with([phases("A c", "at."), phases(r#"{"name":"#, r#""cat"}"#)]);
    let mistral = service("mistral", &http);
    assert_eq!(ask(&mistral, &plain()).unwrap().text, "A cat.");
    assert_eq!(ask(&mistral, &shaped()).unwrap().text, r#"{"name":"cat"}"#);
    assert_eq!(http.bodies()[0]["reasoning_effort"], "low");
    assert_eq!(
        mistral_effort("mistral-small-latest"),
        json!({"reasoning_effort": "none"})
    );
    assert_eq!(mistral_effort("codestral-latest"), json!({}));
}

#[test]
fn thoughts_in_front_of_the_answer_are_left_out() {
    let piece =
        |text: &str| json!({"choices": [{"delta": {"content": text}, "finish_reason": null}]});
    let stop = json!({"choices": [{"delta": {}, "finish_reason": "stop"}]});
    // Longer than the answer may be.
    let long = "Hm. ".repeat(1000);
    let http = Fake::with([stream(&[
        piece("<thi"),
        piece("nk>"),
        piece(&long),
        piece("</think>\n\nA c"),
        piece("at."),
        stop,
    ])]);
    let answer = ask(&service("other", &http), &plain()).unwrap();
    assert_eq!(
        answer,
        Answer {
            text: "A cat.".into(),
            cut: false
        }
    );
    // Thinking has an end too.
    let http = Fake::with([stream(&[piece("<think>"), piece(&"Hm. ".repeat(100_000))])]);
    let answer = ask(&service("other", &http), &plain()).unwrap();
    assert_eq!(
        answer,
        Answer {
            text: String::new(),
            cut: true
        }
    );
}

#[test]
fn an_answer_that_the_service_gave_up_is_not_shown_to_the_model() {
    let unfit = || {
        stream(&[
            json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "{\"name\":\"ca"}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "schema_enforcement_failed"}}),
        ])
    };
    let good = stream(&[
        json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "{\"name\":\"cat\"}"}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
    ]);
    let http = Fake::with([unfit(), good]);
    ask(&service("anthropic", &http), &shaped()).unwrap();
    let bodies = http.bodies();
    assert_eq!(bodies[0], bodies[1]);

    let http = Fake::with([unfit(), unfit()]);
    let result = ask(&service("anthropic", &http), &shaped());
    assert_eq!(result.unwrap_err().code, ErrorCode::Internal);
    http.requests();
}

#[test]
fn a_late_answer_is_not_asked_for_again() {
    let late = gf_contracts::ErrorInfo {
        os_code: Some(crate::http::TIMED_OUT),
        ..ErrorCode::Network.into()
    };
    let http = Fake::with([Err(late)]);
    let result = ask(&service("other", &http), &shaped());
    assert_eq!(result.unwrap_err().code, ErrorCode::Network);
    http.requests();

    /// Begins an answer and falls silent.
    struct Silent(Mutex<u32>);
    struct Half(bool);
    impl Read for Half {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if std::mem::replace(&mut self.0, true) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            buffer[..2].copy_from_slice(b": ");
            Ok(2)
        }
    }
    impl Http for Silent {
        fn send(&self, _request: &Request, _cancel: &CancelToken) -> Result<Response> {
            *self.0.lock().unwrap() += 1;
            Ok(Response {
                status: 200,
                headers: Vec::new(),
                body: Box::new(Half(false)),
            })
        }
    }
    let http = Arc::new(Silent(Mutex::new(0)));
    let mut service = connect(&setup_of("other"), http.clone()).unwrap();
    service.pause = Duration::from_millis(1);
    assert_eq!(
        ask(&service, &shaped()).unwrap_err().code,
        ErrorCode::Network
    );
    assert_eq!(*http.0.lock().unwrap(), 1);

    // Neither is a recording sent again, which may cost as much again.
    let mut service = connect(&setup_of("openai"), http.clone()).unwrap();
    service.pause = Duration::from_millis(1);
    let sound = crate::model::Sound {
        wav: b"wav",
        base64: "d2F2",
    };
    let heard = service.listen(&sound, &CancelToken::new());
    assert_eq!(heard.unwrap_err().code, ErrorCode::Network);
    assert_eq!(*http.0.lock().unwrap(), 2);
}

/// <https://ai.google.dev/gemini-api/docs/api-errors> and
/// <https://developers.openai.com/api/docs/guides/error-codes>
#[test]
fn documented_error_names_have_their_code() {
    use ErrorCode::*;
    let gemini = [
        ("authentication", 401, Unauthorized, 1),
        ("payment_required", 402, QuotaExceeded, 1),
        ("permission_denied", 403, Unauthorized, 1),
        ("model_not_found", 404, ModelMissing, 1),
        ("quota_exceeded", 429, QuotaExceeded, 1),
        ("rate_limit_exceeded", 429, RateLimited, 4),
        ("too_many_requests", 429, RateLimited, 4),
        ("service_unavailable", 503, RateLimited, 4),
        ("api_error", 500, Network, 4),
        ("deadline_exceeded", 504, Network, 4),
        ("safety", 400, Internal, 1),
        ("prohibited_content", 400, Internal, 1),
        // Once more without the settings that a model may not know.
        ("invalid_request", 400, Internal, 2),
    ];
    let check = |provider: &str, name: &str, reply: &dyn Fn() -> Reply, code, times: usize| {
        let http = Fake::with(std::iter::repeat_with(reply).take(times));
        let result = ask(&service(provider, &http), &plain());
        assert_eq!(result.unwrap_err().code, code, "{name}");
        assert_eq!(http.requests().len(), times, "{name}");
    };
    for (name, status, code, times) in gemini {
        let body = json!({"error": {"code": name, "message": "x"}});
        check("gemini", name, &|| error(status, body.clone()), code, times);
        let event = json!({"event_type": "error", "error": {"code": name, "message": "x"}});
        check(
            "gemini",
            name,
            &|| stream(std::slice::from_ref(&event)),
            code,
            times,
        );
    }
    for (name, code, times) in [
        ("organization_usage_limit_exceeded", QuotaExceeded, 1),
        ("organization_spend_limit_exceeded", QuotaExceeded, 1),
        ("credit_balance_exhausted", QuotaExceeded, 1),
        ("slow_down", RateLimited, 4),
    ] {
        let body = json!({"error": {"code": name, "type": "rate_limit_error", "message": "x"}});
        check("openai", name, &|| error(429, body.clone()), code, times);
    }
    for (name, code, times) in [
        ("invalid_prompt", Internal, 1),
        ("bio_policy", Internal, 1),
        ("image_content_policy_violation", Internal, 1),
        ("rate_limit_exceeded", RateLimited, 4),
        ("server_error", Network, 4),
    ] {
        let event = json!({"type": "response.failed", "response": {"status": "failed", "error": {"code": name, "message": "x"}}});
        check(
            "openai",
            name,
            &|| stream(std::slice::from_ref(&event)),
            code,
            times,
        );
    }
}

#[test]
fn a_refusal_in_the_middle_does_not_begin_the_answer_again() {
    let http = Fake::with([stream(&[
        json!({"event_type": "step.delta", "delta": {"type": "text", "text": "A c"}}),
        json!({"event_type": "error", "error": {"code": "invalid_request", "message": "x"}}),
    ])]);
    ask(&service("gemini", &http), &plain()).unwrap_err();
    http.requests();
}

#[test]
fn a_test_does_not_succeed_without_a_list_where_there_is_one() {
    let list = |provider: &str, replies: Vec<Reply>| {
        let http = Fake::with(replies);
        let result = list_models(&setup_of(provider), &*http, &CancelToken::new());
        http.requests();
        result.unwrap_err().code
    };
    let wrong = || error(400, json!({"error": "x"}));
    assert_eq!(list("grok", vec![wrong()]), ErrorCode::Unauthorized);
    assert_eq!(list("deepseek", vec![wrong()]), ErrorCode::Internal);
    assert_eq!(list("other", vec![wrong()]), ErrorCode::Internal);
    assert_eq!(
        list("grok", vec![error(404, json!({}))]),
        ErrorCode::NotFound
    );
    assert_eq!(
        list("openai", vec![error(200, json!({}))]),
        ErrorCode::NotFound
    );
}
