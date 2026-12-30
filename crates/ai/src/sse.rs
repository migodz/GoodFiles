//! Server-sent events, the form in which services send an answer while it is written.

use std::io::{self, ErrorKind, Read};

/// Longest event in bytes.
const LONGEST: usize = 4 << 20;

/// The data of one event after the other. Names are left out, because the services repeat them
/// in the data.
pub struct Events<R> {
    source: R,
    buffer: Vec<u8>,
    /// Where the first line that was not used yet begins.
    start: usize,
    /// Up to where that line was searched for its end.
    searched: usize,
}

impl<R: Read> Events<R> {
    pub fn new(source: R) -> Self {
        Self {
            source,
            buffer: Vec::new(),
            start: 0,
            searched: 0,
        }
    }

    /// `None` at the end. An event that was cut off there is dropped.
    pub fn read_event(&mut self) -> io::Result<Option<String>> {
        let mut data: Option<String> = None;
        while let Some(line) = self.line()? {
            if line.is_empty() {
                if data.is_some() {
                    return Ok(data);
                }
            } else if let Some(text) = line.strip_prefix("data:") {
                let text = text.strip_prefix(' ').unwrap_or(text);
                match &mut data {
                    Some(data) if data.len() + text.len() > LONGEST => return Err(too_long()),
                    Some(data) => {
                        data.push('\n');
                        data.push_str(text);
                    }
                    None => data = Some(text.to_owned()),
                }
            }
        }
        Ok(None)
    }

    /// Without its end, which is `\n` or `\r\n`; no service uses a single `\r`.
    fn line(&mut self) -> io::Result<Option<String>> {
        loop {
            if let Some(length) = self.buffer[self.searched..]
                .iter()
                .position(|b| *b == b'\n')
            {
                let end = self.searched + length;
                let line = &self.buffer[self.start..end];
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                let line = String::from_utf8_lossy(line).into_owned();
                self.start = end + 1;
                self.searched = self.start;
                return Ok(Some(line));
            }
            self.buffer.drain(..self.start);
            self.start = 0;
            self.searched = self.buffer.len();
            if self.searched > LONGEST {
                return Err(too_long());
            }
            let mut piece = [0; 8 << 10];
            let count = self.source.read(&mut piece)?;
            if count == 0 {
                return Ok(None);
            }
            self.buffer.extend_from_slice(&piece[..count]);
        }
    }
}

fn too_long() -> io::Error {
    ErrorKind::InvalidData.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives a few bytes at a time.
    struct Drip<'a>(&'a [u8], usize);

    impl Read for Drip<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let count = self.1.min(self.0.len()).min(buffer.len());
            buffer[..count].copy_from_slice(&self.0[..count]);
            self.0 = &self.0[count..];
            Ok(count)
        }
    }

    fn all(text: &str, step: usize) -> Vec<String> {
        let mut events = Events::new(Drip(text.as_bytes(), step));
        std::iter::from_fn(|| events.read_event().unwrap()).collect()
    }

    #[test]
    fn events_do_not_depend_on_how_they_arrive() {
        let text = ": hello\r\n\r\nevent: a\r\ndata: {\"text\":\"你好\"}\r\n\r\nid: 7\ndata:one\ndata:  two\n\n\ndata\n\ndata: cut";
        for step in [1, 2, 3, 7, 1000] {
            assert_eq!(all(text, step), ["{\"text\":\"你好\"}", "one\n two"]);
        }
    }

    #[test]
    fn an_endless_event_is_refused() {
        let mut one_line = Events::new(io::repeat(b'a'));
        assert_eq!(
            one_line.read_event().unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        let line = format!("data: {}\n", "a".repeat(1 << 20));
        let mut many_lines = Events::new(io::Cursor::new(line.repeat(5)));
        assert!(many_lines.read_event().is_err());
    }
}
