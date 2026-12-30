//! What `goodfiles-mcp.exe` and the application say to each other: one JSON object per line.
//!
//! The process only translates. The application decides who may do what, and trusts nothing
//! that arrives here.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::io::{self, BufRead, ErrorKind, Read, Write};

/// Both sides end the connection when the other one has a different number.
pub const VERSION: u32 = 1;

/// Longest line in bytes, in both directions.
pub const LONGEST: usize = 4 << 20;

/// How the application on the other side of the MCP connection calls itself. Nobody checks
/// this. All of it is empty when the application does not tell.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caller {
    pub name: String,
    pub title: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToApp {
    /// The first message, once per connection.
    Hello { version: u32 },
    /// Calls run side by side. `id` is unique within the connection.
    Call {
        id: u64,
        /// Part of every call, because one MCP connection may carry several applications.
        caller: Caller,
        /// One of `tools::NAMES`, with arguments that `tools::Call` can read.
        tool: String,
        arguments: Value,
    },
    /// The caller no longer waits; an answer that still follows is ignored.
    Cancel { id: u64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FromApp {
    /// Answers `Hello`.
    Ready { version: u32 },
    /// Waits for the user. Shown by some applications, in English.
    Waiting { id: u64, message: String },
    /// Ends a call. `result` is an object.
    Done { id: u64, result: Value },
    /// Ends a call. The message is written for the model that made it, in English.
    Failed { id: u64, message: String },
}

/// Fails with `InvalidData`, and sends nothing, when the message is longer than [`LONGEST`].
pub fn send(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    if line.len() > LONGEST {
        return Err(ErrorKind::InvalidData.into());
    }
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}

/// `None` at the end. Anything that is not such a message is an error, after which the
/// connection is of no use.
pub fn receive<T: DeserializeOwned>(from: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    match read_line(from, &mut line, LONGEST)? {
        Line::Whole => Ok(Some(serde_json::from_slice(&line)?)),
        Line::TooLong => Err(ErrorKind::InvalidData.into()),
        Line::End => Ok(None),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Line {
    Whole,
    /// It was skipped; the next one can be read.
    TooLong,
    /// What follows the last line break is incomplete and does not count.
    End,
}

pub(crate) fn read_line(
    from: &mut impl BufRead,
    line: &mut Vec<u8>,
    longest: usize,
) -> io::Result<Line> {
    line.clear();
    let read = from.take(longest as u64 + 1).read_until(b'\n', line)?;
    if line.last() == Some(&b'\n') {
        line.pop();
        return Ok(Line::Whole);
    }
    if read <= longest {
        return Ok(Line::End);
    }
    line.clear();
    from.skip_until(b'\n')?;
    Ok(Line::TooLong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_that_are_too_long_are_skipped() {
        let mut from: &[u8] = b"12345\n123456\n1234567890\n\nend";
        let mut line = vec![];
        for (expected, text) in [
            (Line::Whole, "12345"),
            (Line::TooLong, ""),
            (Line::TooLong, ""),
            (Line::Whole, ""),
            (Line::End, "end"),
        ] {
            assert_eq!(read_line(&mut from, &mut line, 5).unwrap(), expected);
            assert_eq!(line, text.as_bytes());
        }
    }

    #[test]
    fn messages_arrive_as_they_were_sent() {
        let call = ToApp::Call {
            id: 7,
            caller: Caller::default(),
            tool: "search_files".into(),
            arguments: serde_json::json!({ "query": "发票\n" }),
        };
        let mut sent = vec![];
        send(&mut sent, &ToApp::Hello { version: VERSION }).unwrap();
        send(&mut sent, &call).unwrap();
        assert!(sent.starts_with(b"{\"kind\":\"hello\",\"version\":1}\n"));

        let from = &mut sent.as_slice();
        assert_eq!(
            receive(from).unwrap(),
            Some(ToApp::Hello { version: VERSION })
        );
        assert_eq!(receive(from).unwrap(), Some(call));
        assert_eq!(receive::<ToApp>(from).unwrap(), None);
        assert!(receive::<ToApp>(&mut b"{}\n".as_slice()).is_err());
    }

    #[test]
    fn a_message_that_the_other_side_would_refuse_is_not_sent() {
        let mut sent = vec![];
        let message = FromApp::Failed {
            id: 1,
            message: "x".repeat(LONGEST),
        };
        assert!(send(&mut sent, &message).is_err());
        assert!(sent.is_empty());
    }
}
