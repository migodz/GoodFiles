//! What a language model has to offer, wherever it runs.

use gf_contracts::media::Picture;
use gf_runtime::{CancelToken, Result};
use serde_json::Value;

#[derive(Clone)]
pub enum Part {
    Text(String),
    Picture(Picture),
}

pub struct Prompt {
    /// What to do. Never contains anything that comes from a file.
    pub system: String,
    pub parts: Vec<Part>,
    /// JSON schema of the answer; plain text without one. Uses only what every service knows:
    /// an object at the root, all properties required, `additionalProperties: false`, basic
    /// types, `enum`, `items`, and `["string", "null"]` for what can be missing.
    pub schema: Option<Value>,
    /// Longest answer in tokens, without what the model thinks.
    pub longest: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    /// The answer reached `Prompt::longest` and is incomplete.
    pub cut: bool,
}

/// Failures: `unauthorized`, `quotaExceeded`, `rateLimited` after a few attempts, `network`,
/// `tooLarge` when the prompt does not fit, `outOfMemory`, `modelMissing`, `cancelled`, and
/// `internal` for everything else, such as a refusal.
pub trait Model: Send + Sync {
    /// As shown to the user.
    fn name(&self) -> &str;

    /// Longest prompt in tokens, as counted by [`tokens`].
    fn room(&self) -> usize;

    /// How many prompts it answers at the same time.
    fn parallel(&self) -> usize;

    /// `written` receives the text piece by piece as it arrives. With a schema, it receives the
    /// whole answer at once after it was checked. An answer that was cut is not checked.
    fn ask(
        &self,
        prompt: &Prompt,
        cancel: &CancelToken,
        written: &mut dyn FnMut(&str),
    ) -> Result<Answer>;
}

/// Tokens that a picture of at most 512 pixels takes, at most.
pub const PICTURE_TOKENS: usize = 1_200;

/// Estimate that is rather too high: about one per Chinese character, one per three others.
pub fn tokens(text: &str) -> usize {
    let (wide, narrow) = text.chars().fold((0, 0), |(wide, narrow), c| {
        if c >= '\u{2E80}' {
            (wide + 1, narrow)
        } else {
            (wide, narrow + 1)
        }
    });
    wide + narrow / 3 + 1
}
