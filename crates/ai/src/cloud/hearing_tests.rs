use super::super::tests::{Fake, KEY, error, service, setup_of};
use super::*;
use gf_contracts::ErrorInfo;

const SOUND: Sound = Sound {
    wav: b"RIFF\r\n--",
    base64: "UklGRg0KLS0=",
};

fn hear(provider: &str, http: &std::sync::Arc<Fake>) -> Result<Vec<Heard>> {
    use crate::model::Model;
    let service = service(provider, http);
    assert!(service.hears());
    service.hear(&SOUND, &CancelToken::new())
}

fn answer(provider: &str, body: Value) -> Vec<(Option<f64>, Option<f64>, String)> {
    let heard = hear(provider, &Fake::with([error(200, body)])).unwrap();
    let heard = heard.into_iter();
    heard.map(|h| (h.start_ms, h.end_ms, h.text)).collect()
}

fn at(start: f64, end: f64, text: &str) -> (Option<f64>, Option<f64>, String) {
    (Some(start), Some(end), text.into())
}

#[test]
fn only_documented_services_are_asked_to_hear() {
    let hearing: Vec<_> = super::super::providers()
        .into_iter()
        .filter(|provider| ears(&setup_of(&provider.id)).is_some())
        .map(|provider| provider.id)
        .collect();
    let expected = [
        "openai",
        "gemini",
        "grok",
        "mistral",
        "openrouter",
        "ollama",
    ];
    assert_eq!(hearing, expected);

    for (provider, url, model) in [
        (
            "openai",
            "https://api.openai.com/v1/audio/transcriptions",
            "whisper-1",
        ),
        (
            "mistral",
            "https://api.mistral.ai/v1/audio/transcriptions",
            "voxtral-mini-transcribe-3",
        ),
        (
            "grok",
            "https://api.grok.com/v1/stt",
            "grok-voice-transcribe-2.0",
        ),
        (
            "openrouter",
            "https://openrouter.ai/api/v1/audio/transcriptions",
            "openai/whisper-large-v3",
        ),
        (
            "ollama",
            "http://localhost:11434/v1/audio/transcriptions",
            "some-model",
        ),
    ] {
        let http = Fake::with([error(200, json!({"text": ""}))]);
        assert_eq!(hear(provider, &http).unwrap(), []);
        let request = http.requests().remove(0);
        assert_eq!(request.url, url);
        let header = |name| request.headers.iter().find(|(key, _)| key == name).unwrap();
        assert_eq!(header("Authorization").1, format!("Bearer {KEY}"));
        let mark = header("Content-Type")
            .1
            .strip_prefix("multipart/form-data; boundary=");
        let mark = mark.unwrap();
        let body = String::from_utf8(request.body.clone()).unwrap();
        assert!(body.contains(&format!("name=\"model\"\r\n\r\n{model}\r\n--{mark}\r\n")));
        // The file comes last, and is whole.
        let end = format!("Content-Type: audio/wav\r\n\r\nRIFF\r\n--\r\n--{mark}--\r\n");
        assert!(body.ends_with(&end), "{body}");
        let times =
            body.contains("verbose_json") || body.contains("granularities\"\r\n\r\nsegment");
        assert_eq!(times, provider != "grok");
        assert_eq!(
            body.contains(r#"{"data_collection":"deny"}"#),
            provider == "openrouter"
        );
    }

    let http = Fake::with([error(200, json!({"status": "completed", "steps": []}))]);
    assert_eq!(hear("gemini", &http).unwrap(), []);
    let body = http.bodies().remove(0);
    assert_eq!(body["model"], "gemini-3.5-transcribe");
    assert_eq!(body["store"], false);
    assert_eq!(body["input"][0]["data"], SOUND.base64);
    let mode = &body["generation_config"]["transcription_config"]["mode"];
    assert_eq!(
        *mode,
        json!({"type": "verbatim", "timestamp_granularities": ["word"]})
    );
}

#[test]
fn every_form_of_times_is_read() {
    let segments = json!({"text": "One. Two.", "segments": [
        {"start": 0.0, "end": 1.6, "text": "One.", "no_speech_prob": 0.7, "avg_logprob": -0.2},
        {"start": 2, "end": 3.5, "text": " Two."},
        {"start": 4.0, "end": 9.0, "text": "Bye!", "no_speech_prob": 0.9, "avg_logprob": -1.4},
    ]});
    let expected = [at(0.0, 1_600.0, "One."), at(2_000.0, 3_500.0, " Two.")];
    assert_eq!(answer("openai", segments), expected);

    // Divided at the end of a sentence and at a pause; an unknown word changes nothing.
    let word = |text: &str, start: f64| json!({"text": text, "start": start, "end": start + 0.5});
    let words = json!({"text": "It is $3. 你好世界 again", "words": [
        word("It", 0.0), word("is", 0.5), word("$3.", 1.0), word("你好", 1.5),
        word("???", 1.7), word("世界", 2.0), word("again", 4.0),
    ]});
    let expected = [
        at(0.0, 1_500.0, "It is $3. "),
        at(1_500.0, 2_500.0, "你好世界 "),
        at(4_000.0, 4_500.0, "again"),
    ];
    assert_eq!(answer("grok", words), expected);

    let steps = json!({"status": "completed", "steps": [
        {"type": "thought", "content": [{"type": "text", "text": ""}]},
        {"type": "model_output", "content": [{"type": "text", "text": "Yes. No", "annotations": [
            {"type": "word_info", "text": "Yes.", "start_offset": "0.1s", "end_offset": "0.4s"},
            {"type": "word_info", "text": "No", "start_offset": "0.5s", "end_offset": "x"},
        ]}]},
    ]});
    assert_eq!(answer("gemini", steps), [at(100.0, 400.0, "Yes. No")]);

    // Empty lists say nothing.
    let segments = json!({"text": "a", "words": [], "segments": [
        {"start": 1, "end": 2, "text": "a"},
    ]});
    assert_eq!(answer("mistral", segments), [at(1_000.0, 2_000.0, "a")]);
    // No times at all.
    for body in [
        json!({"text": "a"}),
        json!({"text": "a", "segments": null, "words": []}),
    ] {
        assert_eq!(answer("mistral", body), [(None, None, "a".to_owned())]);
    }
}

#[test]
fn what_cannot_be_heard_has_a_reason() {
    let code = |replies: Vec<_>| hear("openai", &Fake::with(replies)).unwrap_err().code;
    let refused = json!({"error": {"code": "model_not_found"}});
    assert_eq!(code(vec![error(404, refused)]), ErrorCode::ModelUnsupported);
    for (status, expected) in [
        (400, ErrorCode::ModelUnsupported),
        (404, ErrorCode::ModelUnsupported),
        (401, ErrorCode::Unauthorized),
        (402, ErrorCode::QuotaExceeded),
        (413, ErrorCode::TooLarge),
    ] {
        assert_eq!(code(vec![error(status, json!({}))]), expected, "{status}");
    }
    let busy = || error(503, json!({}));
    let lost = || Err(ErrorInfo::new(ErrorCode::Network));
    assert_eq!(
        code(vec![busy(), busy(), lost(), busy()]),
        ErrorCode::RateLimited
    );
    let later = Fake::with([busy(), lost(), error(200, json!({"text": "a"}))]);
    assert_eq!(hear("openai", &later).unwrap().len(), 1);

    // Nothing that is no transcript breaks it, however long it is.
    for body in [
        "",
        "<html>",
        "[]",
        "{\"text\":5}",
        "{\"text\":\"\",\"segments\":[{\"start\":1e999}]}",
    ] {
        assert_eq!(code(vec![Ok((200, "", body.into()))]), ErrorCode::Internal);
    }
    assert_eq!(
        code(vec![Ok((200, "", "[".repeat(100_000)))]),
        ErrorCode::Internal
    );
    let endless = std::io::repeat(b' ');
    let read = read_all(endless, LONGEST_ANSWER, &CancelToken::new());
    assert_eq!(read.unwrap_err().code, ErrorCode::Network);
}
