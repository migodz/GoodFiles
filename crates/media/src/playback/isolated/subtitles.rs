//! Subtitles in files beside a video, as WebVTT for `<track>`.

use super::apart;
use crate::pictures::Version;
use crate::source::{Source, Trouble, only_in_cloud, whole};
use crate::text::plain::decode;
use gf_contracts::{ErrorCode, ErrorInfo};
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

const LONGEST_FILE: u64 = 8 << 20;
/// Songs that are drawn letter by letter have some ten thousand.
const MOST_CUES: usize = 50_000;
/// In bytes, of the text of one cue.
const LONGEST_CUE: usize = 4096;
/// Files beside a video, and names that are looked through for them.
const MOST_FILES: usize = 32;
const MOST_NAMES: usize = 200_000;
const LONGEST_TIME: f64 = 1000.0 * 3600.0 * 100.0;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// Stands for the name and the contents of the file.
    pub id: u64,
    pub name: String,
    pub language: Option<String>,
    pub cues: u32,
}

/// A file that may hold subtitles.
struct Beside {
    path: PathBuf,
    name: String,
    language: Option<String>,
    id: u64,
}

/// The subtitles of a video, by name. Files that cannot be read or hold none are left out.
pub fn list(video: &Path, alive: &dyn Fn()) -> Result<Vec<Found>, ErrorInfo> {
    let mut found = Vec::new();
    for file in beside(video, alive)? {
        alive();
        let Ok(cues) = read(&file.path, alive) else {
            continue;
        };
        if !cues.is_empty() {
            found.push(Found {
                id: file.id,
                name: file.name,
                language: file.language,
                cues: u32::try_from(cues.len()).unwrap_or(u32::MAX),
            });
        }
    }
    Ok(found)
}

/// One of the files that [`list`] has found, unless it was changed since.
pub fn convert(video: &Path, id: u64, alive: &dyn Fn()) -> Result<String, ErrorInfo> {
    let mut files = beside(video, alive)?.into_iter();
    let file = files.find(|file| file.id == id);
    Ok(webvtt(&read(
        &file.ok_or(ErrorCode::NotFound)?.path,
        alive,
    )?))
}

pub fn webvtt(cues: &[Cue]) -> String {
    let mut text = "WEBVTT\n".to_owned();
    for cue in cues {
        let (start, end) = (shown_time(cue.start), shown_time(cue.end));
        let settings = &cue.settings;
        text += &format!("\n{start} --> {end}{settings}\n{}\n", cue.text);
    }
    text
}

fn beside(video: &Path, alive: &dyn Fn()) -> Result<Vec<Beside>, ErrorInfo> {
    let (Some(folder), Some(stem)) = (video.parent(), video.file_stem()) else {
        return Ok(vec![]);
    };
    let (folder, stem) = (folder.to_owned(), stem.to_string_lossy().into_owned());
    let found = apart(alive, move || {
        let entries = std::fs::read_dir(&folder)?.take(MOST_NAMES).flatten();
        let mut found = Vec::new();
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(language) = belongs(&name, &stem) else {
                continue;
            };
            // Follows links, as opening does.
            let Ok(metadata) = std::fs::metadata(entry.path()) else {
                continue;
            };
            if !metadata.is_file() || only_in_cloud(&metadata) {
                continue;
            }
            let version = Version::of(&metadata);
            let mut hasher = DefaultHasher::new();
            (&name, version.size, version.modified).hash(&mut hasher);
            found.push(Beside {
                path: entry.path(),
                name,
                language,
                id: hasher.finish(),
            });
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found.truncate(MOST_FILES);
        std::io::Result::Ok(found)
    })?;
    found.map_err(|error| ErrorInfo::from_io(&error))
}

/// Whether a file has the name of the video with an ending of subtitles, and which language
/// stands between the two.
fn belongs(name: &str, stem: &str) -> Option<Option<String>> {
    let (mut name, mut stem) = (name.chars(), stem.chars());
    for expected in stem.by_ref() {
        let found = name.next()?;
        if found != expected && !found.to_lowercase().eq(expected.to_lowercase()) {
            return None;
        }
    }
    let rest = name.as_str().strip_prefix('.')?;
    let (between, extension) = rest.rsplit_once('.').unwrap_or(("", rest));
    let known = ["srt", "vtt", "ass", "ssa"];
    if !known
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
    {
        return None;
    }
    Some(between.split(['.', ' ']).find_map(language))
}

/// A tag such as `zh-CN`. The ending may also be a remark, such as `forced`.
fn language(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase().replace('_', "-");
    match lower.as_str() {
        "chs" | "sc" | "gb" => return Some("zh-Hans".into()),
        "cht" | "tc" | "big5" => return Some("zh-Hant".into()),
        // For those who do not hear.
        "sdh" | "cc" | "dub" => return None,
        _ => {}
    }
    let mut parts = lower.split('-');
    let letters = |part: &str| part.bytes().all(|byte| byte.is_ascii_alphabetic());
    let mut tag = parts.next()?.to_owned();
    if !matches!(tag.len(), 2 | 3) || !letters(&tag) {
        return None;
    }
    for part in parts {
        tag.push('-');
        match part.len() {
            2 if letters(part) => tag += &part.to_ascii_uppercase(),
            3 if part.bytes().all(|byte| byte.is_ascii_digit()) => tag += part,
            4 if letters(part) => {
                tag += &part[..1].to_ascii_uppercase();
                tag += &part[1..];
            }
            _ => return None,
        }
    }
    Some(tag)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    /// In milliseconds.
    start: f64,
    end: f64,
    /// Where it stands, with a space before; mostly empty.
    settings: String,
    /// Already as WebVTT wants it.
    text: String,
}

fn read(path: &Path, alive: &dyn Fn()) -> Result<Vec<Cue>, ErrorInfo> {
    let trouble = Trouble::default();
    let mut source = Source::open(path, alive, trouble.clone())?;
    let bytes = whole(&mut source, LONGEST_FILE)
        .map_err(|error| trouble.take().unwrap_or(ErrorInfo::from_io(&error)))??;
    let is = |known: &str| {
        let extension = path.extension().and_then(|text| text.to_str());
        extension.is_some_and(|extension| extension.eq_ignore_ascii_case(known))
    };
    Ok(cues(&bytes, is("ass") || is("ssa")))
}

/// In the order in which they appear, as `<track>` expects.
pub fn cues(contents: &[u8], script: bool) -> Vec<Cue> {
    let text = decode(contents, None);
    let mut cues = if script {
        of_script(&text)
    } else {
        of_lines(&text)
    };
    cues.retain(|cue| cue.end > cue.start && cue.end <= LONGEST_TIME && !cue.text.is_empty());
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    cues
}

/// SubRip and WebVTT: a line with the times, then the text. Its number or name stands before.
fn of_lines(text: &str) -> Vec<Cue> {
    let mut cues: Vec<Cue> = Vec::new();
    let mut lines = text
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .peekable();
    while let Some(line) = lines.next() {
        let Some((start, end, settings)) = times(line) else {
            continue;
        };
        if cues.len() == MOST_CUES {
            break;
        }
        let mut text = String::new();
        // SubRip files have empty lines inside of a text by mistake. It ends for certain with
        // a number and the times of the next one.
        let mut empty = false;
        while let Some(&line) = lines.peek() {
            if times(line).is_some() {
                break;
            }
            lines.next();
            if line.trim().is_empty() {
                empty = true;
                continue;
            }
            let is_number = line.trim().bytes().all(|byte| byte.is_ascii_digit());
            let is_next = lines.peek().is_some_and(|next| times(next).is_some());
            if is_next && (is_number || empty) || empty && line.starts_with("NOTE") {
                break;
            }
            empty = false;
            if text.len() + line.len() < LONGEST_CUE {
                if !text.is_empty() {
                    text.push('\n');
                }
                text += line;
            }
        }
        cues.push(Cue {
            start,
            end,
            settings,
            text: marked(&text),
        });
    }
    cues
}

fn times(line: &str) -> Option<(f64, f64, String)> {
    let (start, rest) = line.split_once("-->")?;
    let rest = rest.trim_start();
    let (end, rest) = rest
        .split_once(|c: char| c.is_whitespace())
        .unwrap_or((rest, ""));
    let mut settings = String::new();
    for setting in rest.split_whitespace() {
        let Some((name, value)) = setting.split_once(':') else {
            continue;
        };
        let plain = |c: char| c.is_ascii_alphanumeric() || ".,%-".contains(c);
        if matches!(name, "line" | "position" | "align" | "size" | "vertical")
            && value.chars().all(plain)
        {
            settings.push(' ');
            settings += setting;
        }
    }
    Some((time(start)?, time(end)?, settings))
}

/// `1:02:03,500`, `02:03.5` and the like, in milliseconds.
fn time(text: &str) -> Option<f64> {
    let mut seconds = 0.0;
    let text = text.trim().replace(',', ".");
    let parts = text.split(':');
    if !(2..=3).contains(&parts.clone().count()) {
        return None;
    }
    for part in parts {
        let part = part.trim();
        let valid = part.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        let number: f64 = part.parse().ok().filter(|_| valid && part.len() < 12)?;
        seconds = seconds * 60.0 + number;
    }
    Some(seconds * 1000.0)
}

fn shown_time(time: f64) -> String {
    let all = time.round() as u64;
    let (seconds, rest) = (all / 1000, all % 1000);
    let (minutes, seconds) = (seconds / 60, seconds % 60);
    let (hours, minutes) = (minutes / 60, minutes % 60);
    format!("{hours:02}:{minutes:02}:{seconds:02}.{rest:03}")
}

/// Text with nothing but bold, italic and underlined parts.
#[derive(Default)]
struct Marked {
    text: String,
    open: Vec<char>,
}

impl Marked {
    fn add(&mut self, c: char) {
        match c {
            '&' => self.text += "&amp;",
            '<' => self.text += "&lt;",
            // With it, `-->` would begin another cue.
            '>' => self.text += "&gt;",
            // An empty line would end the cue.
            '\n' if self.text.is_empty() || self.text.ends_with('\n') => {}
            c if c.is_control() && c != '\n' => {}
            c => self.text.push(c),
        }
    }

    fn begin(&mut self, mark: char) {
        if !self.open.contains(&mark) {
            self.open.push(mark);
            self.text += &format!("<{mark}>");
        }
    }

    /// Those that were opened later are closed as well and opened again.
    fn end(&mut self, mark: char) {
        let Some(at) = self.open.iter().position(|open| *open == mark) else {
            return;
        };
        let later = self.open.split_off(at);
        for mark in later.iter().rev() {
            self.text += &format!("</{mark}>");
        }
        later[1..].iter().for_each(|&mark| self.begin(mark));
    }

    fn finish(self) -> String {
        let mut text = self.text.trim_end().to_owned();
        for mark in self.open.iter().rev() {
            text += &format!("</{mark}>");
        }
        // Marks alone show nothing.
        let shown = marks_removed(&text);
        if shown.trim().is_empty() {
            String::new()
        } else {
            text
        }
    }
}

/// Every other `<` of a marked text is written as `&lt;`.
fn marks_removed(text: &str) -> String {
    let parts = text.split('<').enumerate();
    let after = |(number, part): (usize, &str)| match number {
        0 => part.to_owned(),
        _ => part.split_once('>').map_or("", |(_, rest)| rest).to_owned(),
    };
    parts.map(after).collect()
}

/// Text of SubRip and WebVTT. Colors and names of speakers are left out, and so are the
/// commands for positions that some programs write.
fn marked(text: &str) -> String {
    let mut marked = Marked::default();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '{'
            && rest[1..].starts_with('\\')
            && let Some(end) = rest.find('}')
        {
            rest = &rest[end + 1..];
            continue;
        }
        if c == '<'
            && let Some(end) = rest.find('>')
            && rest[1..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '/')
            && !rest[1..end].contains(['<', '\n'])
        {
            let tag = rest[1..end].to_ascii_lowercase();
            // `<b.loud>` has a class.
            let name = tag.split([' ', '.', '\t']).next().unwrap_or_default();
            match name {
                "b" | "i" | "u" => name.chars().for_each(|mark| marked.begin(mark)),
                "/b" | "/i" | "/u" => name.chars().skip(1).for_each(|mark| marked.end(mark)),
                _ => {}
            }
            rest = &rest[end + 1..];
            continue;
        }
        if let Some((written, meant)) = ENTITIES.iter().find(|(name, _)| rest.starts_with(name)) {
            marked.add(*meant);
            rest = &rest[written.len()..];
            continue;
        }
        marked.add(c);
        rest = &rest[c.len_utf8()..];
    }
    marked.finish()
}

const ENTITIES: [(&str, char); 6] = [
    ("&amp;", '&'),
    ("&lt;", '<'),
    ("&gt;", '>'),
    ("&nbsp;", '\u{A0}'),
    ("&lrm;", '\u{200E}'),
    ("&rlm;", '\u{200F}'),
];

/// Advanced SubStation Alpha, and its predecessor.
fn of_script(text: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    // Number of fields and the places of start, end and text, unless a line says otherwise.
    let mut fields = (10, 1, 2);
    for line in text.lines() {
        let Some((kind, rest)) = line.trim_start().split_once(':') else {
            continue;
        };
        if kind.eq_ignore_ascii_case("format") {
            let names: Vec<_> = rest.split(',').map(|name| name.trim()).collect();
            let place = |name: &str| names.iter().position(|n| n.eq_ignore_ascii_case(name));
            // Styles have a line like this, too.
            if let (Some(start), Some(end), Some(text)) =
                (place("start"), place("end"), place("text"))
                && text + 1 == names.len()
            {
                fields = (names.len(), start, end);
            }
        } else if kind.eq_ignore_ascii_case("dialogue") && cues.len() < MOST_CUES {
            let (count, start, end) = fields;
            // Commas in the text are not separators.
            let values: Vec<_> = rest.splitn(count, ',').collect();
            if values.len() != count {
                continue;
            }
            if let (Some(start), Some(end)) = (time(values[start]), time(values[end])) {
                cues.push(Cue {
                    start,
                    end,
                    settings: String::new(),
                    text: of_dialogue(values[count - 1]),
                });
            }
        }
    }
    cues
}

fn of_dialogue(text: &str) -> String {
    let mut marked = Marked::default();
    let mut drawing = false;
    let mut rest: String = text.chars().take(LONGEST_CUE).collect();
    rest = rest.replace("\\N", "\n").replace("\\n", "\n");
    let mut rest = rest.replace("\\h", "\u{A0}");
    while !rest.is_empty() {
        let begin = rest.find('{');
        let end = begin.and_then(|begin| Some(begin + rest[begin..].find('}')?));
        let (Some(begin), Some(end)) = (begin, end) else {
            break;
        };
        if !drawing {
            rest[..begin].chars().for_each(|c| marked.add(c));
        }
        for command in rest[begin + 1..end].split('\\').skip(1) {
            let digits = command.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            let name = &command[..command.len() - digits.len()];
            let value: Option<u32> = digits.trim().parse().ok();
            match (name, value) {
                ("p", Some(size)) => drawing = size > 0,
                ("b" | "i" | "u", Some(on)) => {
                    // A number of a hundred and more is a weight.
                    let on = on == 1 || on >= 600;
                    let mark = name.chars().next().unwrap_or('b');
                    if on {
                        marked.begin(mark)
                    } else {
                        marked.end(mark)
                    }
                }
                _ => {}
            }
        }
        rest = rest.split_off(end + 1);
    }
    if !drawing {
        rest.chars().for_each(|c| marked.add(c));
    }
    marked.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn converted(name: &str) -> (Option<String>, u32, String) {
        let video = crate::playback::folder().join("upright.mp4");
        let all = list(&video, &|| {}).unwrap();
        let found = all.iter().find(|found| found.name == name).unwrap();
        let text = convert(&video, found.id, &|| {}).unwrap();
        (found.language.clone(), found.cues, text)
    }

    #[test]
    fn files_beside_a_video_become_webvtt() {
        assert_eq!(
            converted("upright.zh-CN.srt"),
            (
                Some("zh-CN".into()),
                2,
                "WEBVTT\n\n00:00:01.000 --> 00:00:02.500\n<i>你好</i>，世界 &amp;\n第二行\n\n\
                 00:00:03.000 --> 00:00:04.000\n红色 1 &lt; 2\n"
                    .into()
            )
        );
        assert_eq!(
            converted("upright.en.vtt"),
            (
                Some("en".into()),
                1,
                "WEBVTT\n\n00:00:01.000 --> 00:00:02.500 line:0\n<b>Hello</b>\n".into()
            )
        );
        assert_eq!(
            converted("upright.ass"),
            (
                None,
                2,
                "WEBVTT\n\n00:00:01.000 --> 00:00:02.500\nFirst\n\n\
                 00:00:03.000 --> 00:00:04.000\n<i>Second</i>, with a comma\nand a line\n"
                    .into()
            )
        );
        let video = crate::playback::folder().join("upright.mp4");
        let missing = convert(&video, 1, &|| {}).unwrap_err();
        assert_eq!(missing.code, ErrorCode::NotFound);
        let alone = crate::playback::folder().join("turned.mp4");
        assert_eq!(list(&alone, &|| {}).unwrap(), []);
    }

    #[test]
    fn only_names_of_the_video_belong_to_it() {
        let language = |text: &str| Some(Some(text.to_owned()));
        for (name, expected) in [
            ("Film.srt", Some(None)),
            ("film.SRT", Some(None)),
            ("Film.zh-CN.srt", language("zh-CN")),
            ("Film.zh_hans_cn.ass", language("zh-Hans-CN")),
            ("Film.chs.ass", language("zh-Hans")),
            ("Film.eng.forced.vtt", language("eng")),
            ("Film.sdh.srt", Some(None)),
            ("Film.Director.srt", Some(None)),
            ("Film 2.srt", None),
            ("Film.txt", None),
            ("Film", None),
            ("Fil.srt", None),
        ] {
            assert_eq!(belongs(name, "Film"), expected, "{name}");
        }
    }

    #[test]
    fn markup_cannot_leave_its_place() {
        for (text, expected) in [
            ("<b>a", "<b>a</b>"),
            ("<b><i>a</b>b", "<b><i>a</i></b><i>b</i>"),
            ("</i>a", "a"),
            ("a --> b", "a --&gt; b"),
            ("<script>x</script>", "x"),
            ("<v Speaker>x &amp; y &bogus;", "x &amp; y &amp;bogus;"),
            ("1 < 2 > 0 <3", "1 &lt; 2 &gt; 0 &lt;3"),
            ("{\\an8}top {not}", "top {not}"),
            ("<00:00:01.000>sung", "sung"),
            ("<b>", ""),
        ] {
            assert_eq!(marked(text), expected, "{text}");
        }
    }

    #[test]
    fn mistakes_in_files_are_tolerated() {
        let text = "1\r\n00:00:01,0 --> 00:00:02,0 X1:10\r\nOne\r\n\r\nmore\r\n\r\n2\r\n\
                    0:0:3.5 --> 0:0:4\r\nTwo\r\n3\r\n00:00:09,0 --> 00:00:05,0\r\nBackwards\r\n\
                    00:00:06,0 --> 00:00:07,0\r\nWithout a number\r\n";
        let found = cues(text.as_bytes(), false);
        let texts: Vec<_> = found.iter().map(|cue| cue.text.as_str()).collect();
        assert_eq!(texts, ["One\nmore", "Two", "Without a number"]);
        assert_eq!((found[1].start, found[1].end), (3500.0, 4000.0));
        for damaged in [
            "-->",
            "1:2 --> 3",
            "99:99:99,9 --> 1e9:0:0",
            "\n\n:::-->::\n",
        ] {
            assert_eq!(cues(damaged.as_bytes(), false), []);
        }
        for damaged in [
            "Dialogue:",
            "Dialogue: ,,,,,,,,,,",
            "Format: Start, End, Text\nDialogue: 0",
        ] {
            assert_eq!(cues(damaged.as_bytes(), true), []);
        }
    }
}
