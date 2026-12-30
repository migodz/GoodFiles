//! Plain text in any encoding.

use super::{Stop, Text};
use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8};
use std::io::Read;

/// Read from the file; more is not worth the time for an index.
const MOST_BYTES: u64 = 64 << 20;
const SAMPLE: usize = 1 << 20;

pub fn read(file: impl Read, text: &mut Text) -> Result<(), Stop> {
    let (contents, truncated) = decode_all(file, None)?;
    text.truncated = truncated;
    for line in contents.lines() {
        text.add(line)?;
    }
    Ok(())
}

/// Reads and decodes a text. `known` is what the format says about the encoding.
pub fn decode_all(
    file: impl Read,
    known: Option<&'static Encoding>,
) -> Result<(String, bool), Stop> {
    let mut bytes = Vec::new();
    file.take(MOST_BYTES).read_to_end(&mut bytes)?;
    let truncated = bytes.len() as u64 == MOST_BYTES;
    let encoding = known.unwrap_or_else(|| guess(&bytes));
    // Follows a byte order mark if there is one.
    let (contents, ..) = encoding.decode(&bytes);
    Ok((contents.into_owned(), truncated))
}

/// UTF-8 when it is that; UTF-16 is recognised without a mark, because Windows programs write
/// it; otherwise the most probable of the old encodings, such as GB 18030.
pub fn guess(bytes: &[u8]) -> &'static Encoding {
    if let Some((encoding, _)) = Encoding::for_bom(bytes) {
        return encoding;
    }
    let sample = &bytes[..bytes.len().min(SAMPLE)];
    if let Some(encoding) = utf16(sample) {
        return encoding;
    }
    let valid = match std::str::from_utf8(sample) {
        Ok(_) => true,
        // The sample ends within a character.
        Err(error) => error.error_len().is_none(),
    };
    if valid {
        return UTF_8;
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(sample, true);
    detector.guess(None, Utf8Detection::Deny)
}

/// Text in UTF-16 has line ends, spaces and digits whose upper byte is zero; other encodings
/// have no zeros at all.
fn utf16(sample: &[u8]) -> Option<&'static Encoding> {
    let mut zeros = [0_usize; 2];
    for pair in sample.as_chunks::<2>().0 {
        zeros[0] += usize::from(pair[0] == 0);
        zeros[1] += usize::from(pair[1] == 0);
    }
    let some = sample.len() / 200;
    match zeros {
        [first, second] if second > some && second > first * 8 => Some(encoding_rs::UTF_16LE),
        [first, second] if first > some && first > second * 8 => Some(encoding_rs::UTF_16BE),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::collect;
    use super::*;

    const LINES: &str = "第一段：文件管理器支持拼音搜索。\r\n\r\n  第二段\t含有空白  \r\n";

    fn lines(bytes: &[u8]) -> Vec<String> {
        let found = collect(|text| read(bytes, text)).unwrap();
        found.into_iter().map(|(text, _)| text).collect()
    }

    #[test]
    fn every_usual_encoding_is_recognised() {
        let expected = ["第一段：文件管理器支持拼音搜索。", "第二段 含有空白"];
        let wide = |bytes: fn(u16) -> [u8; 2]| LINES.encode_utf16().flat_map(bytes).collect();
        let little: Vec<u8> = wide(u16::to_le_bytes);
        let big: Vec<u8> = wide(u16::to_be_bytes);
        let marked = [&[0xFF, 0xFE], little.as_slice()].concat();
        let old = encoding_rs::GB18030.encode(LINES).0.into_owned();
        for bytes in [LINES.as_bytes().to_vec(), little, big, marked, old] {
            assert_eq!(lines(&bytes), expected);
        }
    }

    #[test]
    fn long_lines_are_divided_between_characters() {
        let word = "漢".repeat(40_000);
        let found = lines(word.as_bytes());
        assert!(found.len() > 1);
        assert!(
            found
                .iter()
                .all(|part| part.len() <= super::super::LONGEST_PARAGRAPH)
        );
        assert_eq!(found.concat(), word);

        let sentences = "这是一句话。".repeat(4_000);
        let found = lines(sentences.as_bytes());
        assert!(found.len() > 1 && found.iter().all(|part| part.ends_with('。')));
        assert_eq!(found.concat(), sentences);
    }

    #[test]
    fn a_long_text_is_cut_and_says_so() {
        let line = format!("{}\n", "word ".repeat(200));
        let bytes = line.repeat(super::super::MOST_TEXT / line.len() + 100);
        let mut text = Text {
            text: String::new(),
            paragraphs: vec![],
            page: 0,
            truncated: false,
            alive: &|| {},
        };
        assert!(matches!(read(bytes.as_bytes(), &mut text), Err(Stop::Full)));
        assert!(text.truncated);
    }
}
