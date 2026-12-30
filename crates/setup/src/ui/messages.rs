//! The texts of the window, in the language of Windows. Rules: docs/design/copy.md.

use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Chinese,
    English,
}

impl Language {
    /// Takes a name such as `zh-CN` or `en-US`.
    pub fn named(name: &str) -> Self {
        if name.to_ascii_lowercase().starts_with("zh") {
            Self::Chinese
        } else {
            Self::English
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::Chinese => "zh-CN",
            Self::English => "en-US",
        }
    }
}

#[derive(Debug)]
pub struct Messages {
    texts: Map<String, Value>,
}

impl Messages {
    pub fn new(language: Language) -> Self {
        let json = match language {
            Language::Chinese => include_str!("../../messages/zh-CN.json"),
            Language::English => include_str!("../../messages/en.json"),
        };
        Self {
            texts: serde_json::from_str(json).unwrap_or_default(),
        }
    }

    /// An unknown key shows itself; a test looks up every key of the source.
    pub fn text<'a>(&'a self, key: &'a str) -> &'a str {
        self.texts.get(key).and_then(Value::as_str).unwrap_or(key)
    }

    pub fn label(&self, key: &str) -> Label {
        Label::new(self.text(key))
    }

    pub fn format(&self, key: &str, values: &[(&str, &str)]) -> String {
        let mut rest = self.text(key);
        let mut result = String::new();
        while let Some((before, after)) = rest.split_once('{') {
            let Some((name, after)) = after.split_once('}') else {
                break;
            };
            push(&mut result, before);
            if let Some((_, value)) = values.iter().find(|(key, _)| *key == name) {
                push(&mut result, value);
            }
            rest = after;
        }
        push(&mut result, rest);
        result
    }
}

/// Appends a part of a sentence, with a space where Chinese characters would touch Latin ones.
fn push(text: &mut String, part: &str) {
    let chinese = |c: char| ('\u{4e00}'..='\u{9fff}').contains(&c);
    let latin = |c: char| c.is_ascii_alphanumeric();
    if let (Some(left), Some(right)) = (text.chars().next_back(), part.chars().next())
        && (chinese(left) && latin(right) || latin(left) && chinese(right))
    {
        text.push(' ');
    }
    text.push_str(part);
}

/// Text of a control. `&` marks the letter that presses it together with Alt; Chinese texts
/// have that letter in brackets at their end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    /// With `&`, as the controls of Windows expect it.
    pub marked: String,
    /// What the window normally shows.
    pub text: String,
    /// What it shows after Alt was pressed.
    pub with_key: String,
    /// Where the letter is in `with_key`, in UTF-16 units.
    pub underline: Option<usize>,
    pub key: Option<char>,
}

impl Label {
    pub fn new(marked: &str) -> Self {
        let with_key = marked.replacen('&', "", 1);
        let mark = marked.split_once('&');
        let key = mark.and_then(|(_, after)| after.chars().next());
        Self {
            marked: marked.to_owned(),
            text: match marked.find("(&") {
                Some(at) => marked[..at].to_owned(),
                None => with_key.clone(),
            },
            with_key,
            underline: mark.map(|(before, _)| before.encode_utf16().count()),
            key: key.map(|key| key.to_ascii_uppercase()),
        }
    }
}

/// Bytes as the application shows them: at most three digits, base 1024.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let number = if value < 99.95 {
        let text = format!("{value:.1}");
        text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
    } else {
        format!("{value:.0}")
    };
    format!("{number}\u{a0}{}", UNITS[unit])
}

/// Takes the middle out of a path until it fits: first whole folders, then letters of what is
/// left.
pub fn shorten(path: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(path) {
        return path.to_owned();
    }
    let parts: Vec<_> = path.split('\\').collect();
    let mut shortest = path.to_owned();
    if let [first, _, .., parent, last] = parts[..] {
        for text in [
            format!("{first}\\…\\{parent}\\{last}"),
            format!("{first}\\…\\{last}"),
        ] {
            if fits(&text) {
                return text;
            }
            shortest = text;
        }
    }
    let letters: Vec<_> = shortest.chars().collect();
    let mut kept = letters.len() / 2;
    loop {
        let text = letters[..kept]
            .iter()
            .chain(&['…'])
            .chain(&letters[letters.len() - kept..])
            .collect::<String>();
        if kept == 0 || fits(&text) {
            return text;
        }
        kept -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_have_the_same_messages() {
        let [chinese, english] = [Language::Chinese, Language::English].map(Messages::new);
        assert!(chinese.texts.len() > 50);
        assert!(chinese.texts.keys().eq(english.texts.keys()));
        for (key, text) in &chinese.texts {
            let parameters = |text: &str| {
                let mut names: Vec<_> = text
                    .split('{')
                    .skip(1)
                    .map(|rest| rest.split('}').next().unwrap().to_owned())
                    .collect();
                names.sort();
                names
            };
            let [text, other] = [text.as_str().unwrap(), english.text(key)];
            assert!(!text.is_empty() && !other.is_empty(), "{key}");
            assert_eq!(parameters(text), parameters(other), "{key}");
            let has_key = |text| Label::new(text).key.is_some();
            assert_eq!(has_key(text), has_key(other), "{key}");
        }
    }

    #[test]
    fn every_message_in_the_source_exists_and_every_message_is_used() {
        let sources = [
            include_str!("model.rs"),
            #[cfg(windows)]
            include_str!("window.rs"),
        ]
        .concat();
        let messages = Messages::new(Language::English);
        for key in messages.texts.keys() {
            if !cfg!(windows) && key.starts_with("window.") {
                continue;
            }
            assert!(sources.contains(&format!("\"{key}\"")), "{key} is not used");
        }
        for text in sources.split('"').skip(1).step_by(2) {
            let is_key = text.split_once('.').is_some_and(|(group, name)| {
                messages
                    .texts
                    .keys()
                    .any(|key| key.starts_with(&format!("{group}.")))
                    && name.chars().all(char::is_alphabetic)
            });
            assert!(!is_key || messages.texts.contains_key(text), "{text}");
        }
    }

    #[test]
    fn the_fonts_have_every_character_of_the_messages() {
        for font in ["Inter", "NotoSansSC"] {
            let characters = |weight: &str| {
                let file = format!(
                    "{}/assets/fonts/{font}-{weight}.ttf",
                    env!("CARGO_MANIFEST_DIR")
                );
                characters_of(&std::fs::read(file).unwrap())
            };
            let regular = characters("Regular");
            for weight in ["Medium", "SemiBold", "Bold"] {
                assert_eq!(regular, characters(weight), "{font}");
            }
        }
        let read = |name| {
            std::fs::read(format!(
                "{}/assets/fonts/{name}",
                env!("CARGO_MANIFEST_DIR")
            ))
        };
        let inter = characters_of(&read("Inter-Regular.ttf").unwrap());
        let noto = characters_of(&read("NotoSansSC-Regular.ttf").unwrap());
        assert!((0x20..0x7f).all(|code| inter.contains(&code)));
        for language in [Language::Chinese, Language::English] {
            for text in Messages::new(language).texts.values() {
                for character in text.as_str().unwrap().chars() {
                    let code = character as u32;
                    assert!(
                        inter.contains(&code) || noto.contains(&code),
                        "{character}: run assets/fonts/subset.py"
                    );
                }
            }
        }
    }

    /// Reads the `cmap` table of a font, format 4.
    fn characters_of(font: &[u8]) -> Vec<u32> {
        let u16_at = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]) as usize;
        let u32_at = |at: usize| (u16_at(at) << 16) + u16_at(at + 2);
        let table = (0..u16_at(4))
            .map(|index| 12 + index * 16)
            .find(|&at| &font[at..at + 4] == b"cmap")
            .map(|at| u32_at(at + 8))
            .unwrap();
        let start = (0..u16_at(table + 2))
            .map(|index| table + u32_at(table + 4 + index * 8 + 4))
            .find(|&at| u16_at(at) == 4)
            .unwrap();
        let segments = u16_at(start + 6) / 2;
        let ends = start + 14;
        let starts = ends + segments * 2 + 2;
        (0..segments)
            .flat_map(|index| u16_at(starts + index * 2)..=u16_at(ends + index * 2))
            .filter(|&code| code != 0xffff)
            .map(|code| code as u32)
            .collect()
    }

    #[test]
    fn parameters_get_a_space_next_to_chinese() {
        let messages = Messages::new(Language::Chinese);
        assert_eq!(
            messages.format("repair.text", &[("version", "1.0.0")]),
            "已安装 1.0.0。修复将重新安装程序文件，设置与数据不受影响。"
        );
        assert_eq!(
            messages.format("failed.windowsText", &[("required", "Windows 10")]),
            "GoodFiles 需要 Windows 10 或更高版本。请更新 Windows 后重新安装。"
        );
    }

    #[test]
    fn labels_know_their_key() {
        let chinese = Label::new("更改…(&L)");
        assert_eq!(chinese.text, "更改…");
        assert_eq!(chinese.with_key, "更改…(L)");
        assert_eq!(chinese.underline, Some(4));
        assert_eq!(chinese.key, Some('L'));
        let english = Label::new("T&ry again");
        assert_eq!(english.text, "Try again");
        assert_eq!((english.underline, english.key), (Some(1), Some('R')));
        assert_eq!(Label::new("Cancel").key, None);
    }

    #[test]
    fn sizes_have_at_most_three_digits() {
        for (bytes, text) in [
            (2048, "2 KB"),
            (190_840_832, "182 MB"),
            (25_794_304, "24.6 MB"),
            (1_072_693_248, "1 GB"),
            (0, "0 KB"),
        ] {
            assert_eq!(size(bytes).replace('\u{a0}', " "), text);
        }
    }

    #[test]
    fn long_paths_lose_their_middle() {
        let within = |limit| move |text: &str| text.chars().count() <= limit;
        let path = r"C:\Users\name\AppData\Local\Programs\GoodFiles";
        assert_eq!(shorten(path, within(80)), path);
        assert_eq!(shorten(path, within(24)), r"C:\…\Programs\GoodFiles");
        assert_eq!(shorten(path, within(15)), r"C:\…\GoodFiles");
        let single = format!("D:\\{}", "长".repeat(60));
        let short = shorten(&single, within(21));
        assert_eq!(short.chars().count(), 21);
        assert!(short.starts_with("D:\\长") && short.contains('…'));
    }
}
