use super::super::install::tests::installed;
use super::super::server::tests::{World, server, started};
use super::*;
use crate::model::Part;
use gf_contracts::ai::LocalModel;
use serde_json::Value;
use std::time::Duration;

fn prompt() -> Prompt {
    Prompt {
        system: "Answer.".into(),
        parts: vec![Part::Text("text".into())],
        schema: Some(json!({
            "type": "object",
            "properties": {"done": {"type": "boolean"}},
            "required": ["done"],
            "additionalProperties": false,
        })),
        longest: 100,
    }
}

#[test]
fn asks_the_program_and_does_without_the_graphics_card_after_a_crash() {
    let world = Arc::new(World::default());
    let (_folder, installer) = installed("chat");
    let chat = LocalChat {
        installer: Arc::new(installer),
        server: Arc::new(server(&world, Duration::from_secs(60))),
        http: world.clone(),
    };
    let mut all = String::new();
    let answer = chat.ask(&prompt(), &CancelToken::new(), &mut |text| all += text);
    assert_eq!(answer.unwrap().text, r#"{"done":true}"#);
    assert_eq!(all, r#"{"done":true}"#);
    assert_eq!(started(&world), [true, false]);

    let asked = world.asked.lock().unwrap();
    let body: Value = serde_json::from_slice(&asked[1].body).unwrap();
    assert!(asked[1].url.ends_with("/v1/chat/completions"));
    assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(body["max_tokens"], 100);
    let key = |request: &crate::http::Request| {
        let mut headers = request.headers.iter();
        headers
            .find(|(name, _)| name == "Authorization")
            .cloned()
            .unwrap()
    };
    assert_ne!(key(&asked[0]), key(&asked[1]), "each start has its own key");
}

#[test]
fn discards_a_program_that_was_changed() {
    let world = Arc::new(World::default());
    let (_folder, installer) = installed("chat-changed");
    let program = installer.files().unwrap().program;
    std::fs::write(program.join("version.dll"), b"").unwrap();
    let chat = LocalChat {
        installer: Arc::new(installer),
        server: Arc::new(server(&world, Duration::from_secs(60))),
        http: world.clone(),
    };
    let ask = || {
        let answer = chat.ask(&prompt(), &CancelToken::new(), &mut |_| {});
        answer.unwrap_err().code
    };
    assert_eq!(ask(), ErrorCode::VerificationFailed);
    assert!(!program.exists());
    assert_eq!(ask(), ErrorCode::ModelMissing);
    assert!(started(&world).is_empty());
}

#[test]
fn a_model_that_cannot_be_read_is_downloaded_anew() {
    let world = Arc::new(World::failing(
        "invalid magic characters: 'abcd', expected 'GGUF'",
    ));
    let (_folder, installer) = installed("chat-damaged");
    let files = installer.files().unwrap();
    let chat = LocalChat {
        installer: Arc::new(installer),
        server: Arc::new(server(&world, Duration::from_secs(60))),
        http: world.clone(),
    };
    let answer = chat.ask(&prompt(), &CancelToken::new(), &mut |_| {});
    assert_eq!(answer.unwrap_err().code, ErrorCode::VerificationFailed);
    assert!(!files.model.exists());
    assert!(files.program.exists(), "only the model is downloaded again");
    assert!(matches!(chat.installer.state(), LocalModel::Failed { .. }));
}

#[test]
fn notices_that_the_model_was_deleted() {
    let world = Arc::new(World::default());
    let (_folder, installer) = installed("chat-deleted");
    std::fs::remove_file(installer.files().unwrap().model).unwrap();
    let chat = LocalChat {
        installer: Arc::new(installer),
        server: Arc::new(server(&world, Duration::from_secs(60))),
        http: world.clone(),
    };
    let answer = chat.ask(&prompt(), &CancelToken::new(), &mut |_| {});
    assert_eq!(answer.unwrap_err().code, ErrorCode::ModelMissing);
    assert!(!matches!(
        chat.installer.state(),
        LocalModel::Installed { .. }
    ));
}
