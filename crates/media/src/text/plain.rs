//! Plain text in any encoding.

use super::chinese::Chinese;
use super::zipped::cut;
use super::{Stop, Text};
use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{BIG5, DecoderResult, EUC_KR, Encoding, GBK, ISO_2022_JP, SHIFT_JIS, UTF_8};
use std::io::Read;

/// Read from the file; more is not worth the time for an index.
const MOST_BYTES: u64 = 64 << 20;
const SAMPLE: usize = 1 << 20;
/// What is read to tell the kind of a file.
pub const HEAD: usize = 4096;

pub fn read(file: impl Read, text: &mut Text) -> Result<(), Stop> {
    let (bytes, truncated) = bytes(file)?;
    text.truncated |= truncated;
    add(&decode(&bytes, None), text)
}

/// Every line is a paragraph, however the lines end.
pub fn add(contents: &str, text: &mut Text) -> Result<(), Stop> {
    let lines = contents.split(['\n', '\r', '\u{0C}', '\u{85}', '\u{2028}', '\u{2029}']);
    for (count, line) in lines.enumerate() {
        text.after(count)?;
        text.add(line)?;
    }
    Ok(())
}

/// Reads as much of a text as counts. Also tells whether there is more.
pub fn bytes(file: impl Read) -> Result<(Vec<u8>, bool), Stop> {
    Ok(cut(file, MOST_BYTES)?)
}

/// `known` is what the format says about the encoding. Many texts are said to be UTF-8 and are
/// not, so that is checked.
pub fn decode(bytes: &[u8], known: Option<&'static Encoding>) -> String {
    decode_part(bytes, known, true)
}

/// `is_end` tells whether the text ends here, and not in the middle of a character.
fn decode_part(bytes: &[u8], known: Option<&'static Encoding>, is_end: bool) -> String {
    let known = known.filter(|known| *known != UTF_8);
    if known.is_none()
        && let Some(contents) = utf32(bytes)
    {
        return contents;
    }
    // A mark tells more than what the format says, as in every browser.
    let marked = Encoding::for_bom(bytes).map(|(encoding, _)| encoding);
    let encoding = marked.or(known);
    let encoding = encoding.unwrap_or_else(|| guess(bytes, SAMPLE, is_end));
    if encoding == GBK {
        return Chinese::get().decode(bytes);
    }
    encoding.decode(bytes).0.into_owned()
}

/// The first [`HEAD`] bytes of a file or more as text, if they are that: control characters show
/// that they are not. A few may stand in a file whose name says that it is text.
pub fn sample(head: &[u8], named: bool) -> Option<String> {
    let contents = decode_part(head, None, head.len() < HEAD);
    let control = |c: &char| c.is_control() && !c.is_whitespace() && *c != '\u{1B}';
    let count = contents.chars().filter(control).count();
    let most = if named {
        contents.chars().count() / 20
    } else {
        0
    };
    (count <= most).then_some(contents)
}

/// For what does not come from a file of its own, or is shown with its encoding. `is_end` tells
/// whether the text ends here, and not in the middle of a character.
pub fn encoding_of(bytes: &[u8], is_end: bool) -> &'static Encoding {
    guess(bytes, SAMPLE, is_end)
}

/// UTF-8 when it is that; UTF-16 is recognised without a mark, because Windows programs write
/// it; otherwise the most probable of the old encodings, such as GB 18030. Looks at so much of a
/// text as `sample` says; `is_end` tells whether the text ends where the bytes do.
fn guess(bytes: &[u8], sample: usize, is_end: bool) -> &'static Encoding {
    if let Some((encoding, _)) = Encoding::for_bom(bytes) {
        return encoding;
    }
    let is_utf8 = is_utf8(bytes);
    if let Some(encoding) = utf16(&bytes[..bytes.len().min(sample)], is_utf8) {
        return encoding;
    }
    // The first character that tells something may come late, such as in a long log.
    let Some(first) = bytes.iter().position(|byte| !byte.is_ascii()) else {
        let marks: [&[u8]; 2] = [b"\x1B$B", b"\x1B$@"];
        let japanese = bytes.windows(3).any(|three| marks.contains(&three));
        return if japanese { ISO_2022_JP } else { UTF_8 };
    };
    if is_utf8 {
        return UTF_8;
    }
    let sample = &bytes[first..bytes.len().min(first + sample)];
    // A few words are not enough for the detector, and one broken byte is too much for it.
    if Chinese::get().is(sample) {
        return GBK;
    }
    // The last line may end in the middle of a character.
    let is_end = is_end && first + sample.len() == bytes.len();
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(sample, is_end);
    let guessed = detector.guess(None, Utf8Detection::Deny);
    let fits = |encoding: &&'static Encoding| {
        let mut decoder = encoding.new_decoder_without_bom_handling();
        let most = decoder.max_utf8_buffer_length_without_replacement(sample.len());
        let mut text = String::with_capacity(most.unwrap_or(0));
        let (result, _) = decoder.decode_to_string_without_replacement(sample, &mut text, is_end);
        result == DecoderResult::InputEmpty
    };
    let others = [GBK, BIG5, SHIFT_JIS, EUC_KR];
    let mut fitting = std::iter::once(guessed).chain(others);
    fitting.find(fits).unwrap_or(guessed)
}

/// Whether most characters beyond ASCII are valid. A few broken ones, or a beginning or an end
/// in the middle of a character, do not make it a text in another encoding: there, nearly all
/// would be broken.
fn is_utf8(bytes: &[u8]) -> bool {
    if std::str::from_utf8(bytes).is_ok() {
        return true;
    }
    let goes_on = |byte: &&u8| **byte & 0xC0 == 0x80;
    let cut = bytes.iter().take(3).take_while(goes_on).count();
    let (mut valid, mut broken, mut last) = (0_usize, usize::from(cut > 0), false);
    for chunk in bytes[cut..].utf8_chunks() {
        // Every character has one byte that does not go on with another.
        let first = |byte: &&u8| **byte >= 0xC0;
        valid += chunk.valid().as_bytes().iter().filter(first).count();
        // Whether it stands at the end shows only when nothing follows.
        broken += usize::from(last);
        last = !chunk.invalid().is_empty();
    }
    valid > 0 && valid >= 10 * broken
}

/// Text in UTF-16 has line ends, spaces and digits with a byte that is zero; other encodings
/// have no zeros at all, apart from a few by mistake.
fn utf16(sample: &[u8], is_utf8: bool) -> Option<&'static Encoding> {
    let zeros = sample.iter().filter(|byte| **byte == 0).count();
    if zeros == 0 || is_utf8 && zeros < sample.len() / 8 {
        return None;
    }
    // The bytes of other texts can look like Korean, which has many spaces.
    let korean = zeros > sample.len() / 50;
    let usual = |unit: u16| match unit {
        0x09 | 0x0A | 0x0D | 0x20..=0x7E | 0xA0..=0x024F | 0x0370..=0x06FF => true,
        0x0E00..=0x0E7F => true,
        0x2000..=0x206F | 0x3000..=0x30FF | 0x4E00..=0x9FFF | 0xFF00..=0xFF5E => true,
        0xAC00..=0xD7A3 => korean,
        _ => false,
    };
    let pairs = sample.as_chunks::<2>().0;
    let count = |read: fn([u8; 2]) -> u16| pairs.iter().filter(|pair| usual(read(**pair))).count();
    let (little, big) = (count(u16::from_le_bytes), count(u16::from_be_bytes));
    let (most, read, encoding): (_, fn([u8; 2]) -> u16, _) = match little >= big {
        true => (little, u16::from_le_bytes, encoding_rs::UTF_16LE),
        false => (big, u16::from_be_bytes, encoding_rs::UTF_16BE),
    };
    // Rare Latin letters stand among others. Small numbers in other files look like them.
    let rare = |pair: &&[u8; 2]| matches!(read(**pair), 0x0100..=0x024F);
    let rare = pairs.iter().filter(rare).count();
    let is_text = most >= pairs.len() - pairs.len() / 5 && rare <= pairs.len() / 3;
    is_text.then_some(encoding)
}

/// UTF-32, which few programs write and no library reads. Two characters in UTF-16 are never a
/// valid one here.
fn utf32(bytes: &[u8]) -> Option<String> {
    let units = bytes.as_chunks::<4>().0;
    let read = |of: fn([u8; 4]) -> u32| {
        let characters = |units: &[[u8; 4]]| {
            let character = |unit: &[u8; 4]| char::from_u32(of(*unit)).filter(|c| *c != '\0');
            units.iter().map(character).collect::<Option<String>>()
        };
        // Nearly every other text ends here.
        characters(units.get(..2)?)?;
        characters(units)
    };
    let contents = read(u32::from_le_bytes).or_else(|| read(u32::from_be_bytes))?;
    // Two small numbers look like a rare character.
    let rare = contents.chars().filter(|c| *c > '\u{FFFF}').count();
    if rare > units.len() / 2 {
        return None;
    }
    Some(contents.trim_start_matches('\u{FEFF}').to_owned())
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
    fn utf16_without_a_mark_may_have_zeros_in_both_bytes() {
        // 一 is U+4E00, the wide space U+3000.
        let text = "一\u{3000}二\u{3000}一一\r\n一百一十一\r\n";
        for bytes in [u16::to_le_bytes, u16::to_be_bytes] {
            let bytes: Vec<u8> = text.encode_utf16().flat_map(bytes).collect();
            assert_eq!(lines(&bytes), ["一 二 一一", "一百一十一"]);
        }
        // A zero by mistake does not make a text UTF-16.
        assert_eq!(
            lines(b"some ordinary text\0with a zero"),
            ["some ordinary text with a zero"]
        );
    }

    #[test]
    fn very_short_texts_are_chinese_when_they_can_be() {
        for text in [
            "你好",
            "备注",
            "密码",
            "电话 13800000000",
            "姓名：张三",
            "中文",
            "测试",
            "价格 12 元",
        ] {
            let bytes = encoding_rs::GBK.encode(text).0;
            assert_eq!(lines(&bytes), [text]);
            let big: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            if text.contains(' ') {
                assert_eq!(lines(&big), [text]);
            }
        }
        // Accents of European languages stand alone among letters.
        assert_eq!(lines(b"caf\xE9"), ["café"]);
        assert_eq!(lines(b"na\xEFve \xFCber"), ["naïve über"]);
        assert_eq!(lines(b"Gr\xF6\xDFe"), ["Größe"]);
        for (encoding, text) in [
            (encoding_rs::WINDOWS_1251, "Привет, мир"),
            (SHIFT_JIS, "こんにちは"),
            (BIG5, "電話號碼"),
        ] {
            assert_eq!(lines(&encoding.encode(text).0), [text]);
        }
    }

    /// Their bytes are valid Chinese, too, but it would make no sense.
    #[test]
    fn short_texts_in_other_encodings_are_not_chinese() {
        use encoding_rs::{EUC_JP, WINDOWS_874, WINDOWS_1251, WINDOWS_1253};
        for (encoding, text) in [
            (EUC_KR, "파일 관리자는 검색을 지원합니다."),
            (EUC_KR, "새 폴더를 만들었습니다"),
            (EUC_KR, "없음"),
            (EUC_KR, "글자"),
            (EUC_KR, "서울에서"),
            (WINDOWS_1251, "УДАЛЕННЫЕ ФАЙЛЫ"),
            (WINDOWS_1251, "Файл не найден"),
            (WINDOWS_1253, "ΔΙΑΧΕΙΡΙΣΗ ΑΡΧΕΙΩΝ"),
            (WINDOWS_1253, "Το αρχείο δεν βρέθηκε"),
            (WINDOWS_874, "ไม่พบแฟ้มที่ต้องการ"),
            (EUC_JP, "会議室の予約"),
            (EUC_JP, "ファイルを検索する"),
        ] {
            assert_eq!(lines(&encoding.encode(text).0), [text]);
        }
        for text in [
            "会议室预约",
            "第三季度财务报告",
            "张伟的简历",
            "说明：请勿删除",
            "照片 (2)",
            // Names, and words that have less common characters.
            "王玲",
            "李娜",
            "张磊",
            "刘丽华",
            "陈浩宇",
            "汉堡包",
            "流畅",
            "食堂",
        ] {
            assert_eq!(lines(&GBK.encode(text).0), [text]);
        }
    }

    /// A long text is judged by its beginning, which can end in the middle of a character.
    #[test]
    fn a_long_chinese_text_is_recognised_wherever_the_sample_ends() {
        // The sample begins with the first character that is not ASCII.
        for start in ["第", "第1"] {
            let text = "第一章天色渐晚，他独自走在回家的路上。";
            let text = format!("{start}{}", text.repeat(SAMPLE / 30));
            let found = lines(&GBK.encode(&text).0).concat();
            let begin: String = found.chars().take(20).collect();
            assert!(found == text, "{begin}");
            // Rare characters, so that only the detector can tell.
            let text = format!("{start}{}", "饕餮魑魅魍魉氤氲缱绻踟蹰".repeat(100));
            for sample in [1000, 1001] {
                assert_eq!(guess(&GBK.encode(&text).0, sample, true), GBK);
            }
            // The other encodings are tried in the same way.
            let text = format!("{start}{}", "檔案總管支援搜尋".repeat(100));
            for sample in [1000, 1001] {
                assert_eq!(guess(&BIG5.encode(&text).0, sample, true), BIG5);
            }
        }
    }

    #[test]
    fn a_few_broken_characters_leave_a_text_chinese() {
        let text = "文件管理器支持拼音搜索，也可以按照修改时间查找最近使用的文件。".repeat(6);
        let bytes = GBK.encode(&text).0.into_owned();
        let found = |bytes: &[u8]| lines(bytes).concat();
        // Begins and ends in the middle of a character.
        let part = found(&bytes[1..bytes.len() - 1]);
        assert!(
            part.contains("支持拼音搜索，也可以") && part.contains("最近使用的文"),
            "{part}"
        );
        assert!(!part.contains("文件。文件。"));
        for at in [90, 91] {
            let (before, after) = text.split_at(text.floor_char_boundary(45 * 3));
            for byte in [b' ', 0xFF, 0x80] {
                let mut broken = bytes.clone();
                broken[at] = byte;
                let found = found(&broken);
                assert!(found.starts_with(before.trim_end_matches(char::is_alphanumeric)));
                assert!(found.ends_with(&after[30..]), "{found}");
            }
            let mut broken = bytes.clone();
            broken.remove(at);
            assert!(found(&broken).ends_with(&after[30..]));
        }
    }

    #[test]
    fn contents_that_are_no_text_are_not_taken_for_utf16() {
        for pattern in [[1, 2, 0, 3], [0, 1, 0, 2], [5, 0, 9, 1]] {
            assert_eq!(sample(&pattern.repeat(1024), false), None, "{pattern:?}");
        }
    }

    #[test]
    fn a_few_broken_characters_do_not_change_the_encoding() {
        let text = "文件管理器支持拼音搜索。";
        let mut broken = text.repeat(3).into_bytes();
        broken.insert(36, 0xFF);
        assert!(lines(&broken)[0].contains("搜索。文件") || lines(&broken)[0].ends_with(text));
        assert!(!lines(&broken)[0].contains('锟'));
        assert!(lines(&broken)[0].starts_with(text));
        // Begins and ends in the middle of a character.
        let part = &text.as_bytes()[1..text.len() - 1];
        assert!(lines(part)[0].contains("件管理器支持拼音搜索"));
        // One accent in an old encoding is not a mistake.
        assert_eq!(lines(b"a caf\xE9 in the town"), ["a café in the town"]);
    }

    #[test]
    fn what_comes_late_in_a_long_text_counts() {
        let mut bytes = b"2026-12-30 started\n".repeat(80_000);
        bytes.extend(
            encoding_rs::GBK
                .encode("错误：找不到文件，请检查路径")
                .0
                .iter(),
        );
        assert_eq!(
            lines(&bytes).last().unwrap(),
            "错误：找不到文件，请检查路径"
        );
    }

    #[test]
    fn rare_encodings_are_read() {
        let japanese = encoding_rs::ISO_2022_JP.encode("日本語の文章\n二行目").0;
        assert_eq!(lines(&japanese), ["日本語の文章", "二行目"]);
        for bytes in [u32::to_le_bytes, u32::to_be_bytes] {
            for text in ["\u{FEFF}中文 text\n第二行", "中文 text\n第二行"] {
                let bytes: Vec<u8> = text.chars().flat_map(|c| bytes(c.into())).collect();
                assert_eq!(lines(&bytes), ["中文 text", "第二行"]);
            }
        }
    }

    #[test]
    fn lines_may_end_in_every_way() {
        assert_eq!(
            lines(b"one\rtwo\r\nthree\nfour"),
            ["one", "two", "three", "four"]
        );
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
        let mut text = Text::unlimited();
        assert!(matches!(read(bytes.as_bytes(), &mut text), Err(Stop::Full)));
        assert!(text.truncated);
    }
}
