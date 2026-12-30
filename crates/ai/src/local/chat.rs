//! The local model as any other model.

use super::catalog::NAME;
use super::server::Damaged;
use super::{Endpoint, Installer, Lease, Server};
use crate::cloud::{ChatModel, Format};
use crate::http::{Http, Request, Response};
use crate::model::{Answer, Model, Prompt};
use gf_contracts::{ErrorCode, Secret};
use gf_runtime::{CancelToken, Result};
use serde_json::{Map, json};
use std::sync::Arc;

/// Longest prompt in tokens. The rest of [`super::server::CONTEXT`] is for the answer, for
/// pictures that take more than estimated, and for what the chat format adds.
const ROOM: usize = 6_000;

/// Starts the program for a request when it does not run.
#[derive(Clone)]
pub struct LocalChat {
    pub installer: Arc<Installer>,
    pub server: Arc<Server>,
    pub http: Arc<dyn Http>,
}

impl Model for LocalChat {
    fn name(&self) -> &str {
        NAME
    }

    fn room(&self) -> usize {
        ROOM
    }

    fn parallel(&self) -> usize {
        1
    }

    fn ask(
        &self,
        prompt: &Prompt,
        cancel: &CancelToken,
        written: &mut dyn FnMut(&str),
    ) -> Result<Answer> {
        loop {
            let lease = Arc::new(self.open(cancel)?);
            let mut begun = false;
            let service = chat(lease.endpoint()).over(Arc::new(WhileRunning {
                lease: lease.clone(),
                http: self.http.clone(),
            }));
            let answer = service.ask(prompt, cancel, &mut |text| {
                begun = true;
                written(text);
            });
            let Err(error) = answer else {
                return answer;
            };
            cancel.check()?;
            match lease.fault() {
                // From now on the program does without the graphics card.
                Some(fault) if fault.graphics && !begun => {}
                Some(fault) => return Err(fault.reason),
                None => return Err(error),
            }
        }
    }
}

impl LocalChat {
    fn open(&self, cancel: &CancelToken) -> Result<Lease> {
        let files = self.installer.files().ok_or(ErrorCode::ModelMissing)?;
        self.server.open(&files, cancel).map_err(|failure| {
            match failure.damaged {
                Some(Damaged::Program) => self.installer.discard_program(),
                Some(Damaged::Model) => self.installer.discard_model(),
                None => {}
            }
            failure.reason
        })
    }
}

/// Sends nothing more once the program has ended: the port may belong to another one by then,
/// and waiting would not help.
struct WhileRunning {
    lease: Arc<Lease>,
    http: Arc<dyn Http>,
}

impl Http for WhileRunning {
    fn send(&self, request: &Request, cancel: &CancelToken) -> Result<Response> {
        if self.lease.fault().is_some() {
            // Ends the attempts. The reason is looked up afterwards.
            return Err(ErrorCode::Internal.into());
        }
        self.http.send(request, cancel)
    }
}

fn chat(endpoint: &Endpoint) -> ChatModel {
    let mut extra = Map::new();
    extra.insert(
        "chat_template_kwargs".into(),
        json!({"enable_thinking": false}),
    );
    ChatModel {
        name: NAME.into(),
        url: format!("{}/chat/completions", endpoint.base_url),
        key: Some(Secret(endpoint.key.clone())),
        model: "local".into(),
        extra,
        limit: Some(("max_tokens", 0)),
        formats: &[Format::Schema],
        room: ROOM,
        parallel: 1,
    }
}

#[cfg(test)]
#[path = "chat_tests.rs"]
mod tests;
