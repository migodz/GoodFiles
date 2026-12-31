//! What a language model has to offer, wherever it runs.

use gf_contracts::ErrorCode;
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

/// A part of a recording: a complete WAV file, and the same in base64.
pub struct Sound<'a> {
    pub wav: &'a [u8],
    pub base64: &'a str,
}

/// As the service told it, so nothing about it is certain. Times count from the beginning of the
/// part.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub start_ms: Option<f64>,
    pub end_ms: Option<f64>,
    pub text: String,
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

    /// Whether [`Model::hear`] can work.
    fn hears(&self) -> bool {
        false
    }

    /// Writes down what is said. Also fails with `modelUnsupported`.
    fn hear(&self, _sound: &Sound, _cancel: &CancelToken) -> Result<Vec<Heard>> {
        Err(ErrorCode::ModelUnsupported.into())
    }
}

/// Tokens that a picture of at most 512 pixels takes, at most.
pub const PICTURE_TOKENS: usize = 1_200;

/// Estimate that is rather too high, because a prompt that does not fit fails. Models split
/// numbers into single digits, and most scripts other than the Latin one into short pieces.
pub fn tokens(text: &str) -> usize {
    text.chars().map(sixths).sum::<usize>() / 6 + 1
}

/// Bytes of the longest beginning that has at most `longest` tokens.
pub fn fitting(text: &str, longest: usize) -> usize {
    let mut left = longest.saturating_mul(6);
    let end = text.char_indices().find(|(_, c)| {
        left = left.saturating_sub(sixths(*c));
        left == 0
    });
    end.map_or(text.len(), |(at, _)| at)
}

/// Of a token.
fn sixths(c: char) -> usize {
    match c {
        'a'..='z' | 'A'..='Z' | ' ' => 2,
        '\0'..='\x7F' => 6,
        // Latin with accents, Greek and Cyrillic.
        '\u{80}'..'\u{590}' => 3,
        '\u{590}'..='\u{FFFF}' => 6,
        // Rare characters and emoji are several bytes to a model.
        _ => 18,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_and_marks_count_one_by_one() {
        let line = "2026-12-30,6222021234567890,-1234.56\n";
        assert!(tokens(line) > line.len());
        assert_eq!(tokens("合同编号"), 5);
        assert_eq!(tokens("translation of the text"), 8);
        assert!(tokens("Привет") >= 3);
        assert!(tokens("😀") >= 3);
    }
}
