//! Some models write what they think in front of the answer, as `<think>…</think>`.

const BEGIN: &str = "<think>";
const END: &str = "</think>";

/// Leaves that out of an answer that arrives piece by piece.
#[derive(Default)]
pub struct Aloud {
    state: State,
    /// What was not decided yet.
    held: String,
}

#[derive(Default)]
enum State {
    #[default]
    Start,
    Thinking,
    /// Blank lines separate the thoughts from the answer.
    Gap,
    Answer,
}

impl Aloud {
    /// The part of the answer that `piece` completes.
    pub fn answer(&mut self, piece: &str) -> String {
        self.held.push_str(piece);
        loop {
            match self.state {
                State::Start => {
                    let text = self.held.trim_start();
                    if let Some(thoughts) = text.strip_prefix(BEGIN) {
                        self.held = thoughts.to_owned();
                        self.state = State::Thinking;
                    } else if BEGIN.starts_with(text) {
                        return String::new();
                    } else {
                        self.state = State::Answer;
                    }
                }
                State::Thinking => {
                    if let Some((_, rest)) = self.held.split_once(END) {
                        self.held = rest.to_owned();
                        self.state = State::Gap;
                    } else {
                        // The end may arrive in two pieces.
                        let keep = self.held.len().saturating_sub(END.len());
                        self.held.drain(..self.held.ceil_char_boundary(keep));
                        return String::new();
                    }
                }
                State::Gap => {
                    self.held = self.held.trim_start().to_owned();
                    if self.held.is_empty() {
                        return String::new();
                    }
                    self.state = State::Answer;
                }
                State::Answer => return std::mem::take(&mut self.held),
            }
        }
    }

    /// What was held back when nothing follows.
    pub fn rest(self) -> String {
        match self.state {
            State::Start => self.held,
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_leading_thoughts_are_left_out() {
        for (written, answer) in [
            ("\n<think>\n猫 <b> </thin\n</think>\n\n A cat.", "A cat."),
            (
                "<think></think>A <think>cat</think>.",
                "A <think>cat</think>.",
            ),
            ("  A cat.", "  A cat."),
            ("<thing>", "<thing>"),
            ("<thi", "<thi"),
            ("<think>on and on", ""),
        ] {
            for step in [1, 2, 5, 100] {
                let mut aloud = Aloud::default();
                let characters: Vec<char> = written.chars().collect();
                let pieces = characters.chunks(step).map(|piece| piece.iter().collect());
                let mut text: String = pieces.map(|piece: String| aloud.answer(&piece)).collect();
                text += &aloud.rest();
                assert_eq!(text, answer, "{written} in steps of {step}");
            }
        }
    }
}
