//! Settings of the search by pinyin.

use crate::pattern::LONGEST_SPELLING;
use crate::tables::Syllable;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// Chinese characters may be typed by their sound.
    pub pinyin: bool,
    /// All readings of a character count, not only the usual one.
    pub all_readings: bool,
    /// Sounds that many people do not tell apart, such as `z/zh` or `en/eng`.
    pub sounds: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            pinyin: true,
            all_readings: true,
            sounds: ["z/zh", "c/ch", "s/sh", "en/eng", "in/ing"]
                .map(String::from)
                .to_vec(),
        }
    }
}

impl Options {
    /// How many readings of a character count, the usual one first.
    pub(crate) fn readings(&self) -> usize {
        match (self.pinyin, self.all_readings) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => usize::MAX,
        }
    }
}

/// The pairs that can be sounds.
pub fn pairs(sounds: &[String]) -> impl Iterator<Item = (&str, &str)> {
    let is_sound =
        |s: &str| (1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase());
    sounds
        .iter()
        .filter_map(|pair| pair.split_once('/'))
        .filter(move |(one, other)| is_sound(one) && is_sound(other))
}

/// The syllable with the spellings of all syllables that sound like it.
pub fn variants(syllable: &Syllable, sounds: &[String]) -> Syllable {
    /// All pairs of the settings together make fewer.
    const MOST: usize = 16;
    let mut spellings = syllable.spellings.clone();
    // Many people type `u` for `ü`.
    let usual = &syllable.spellings[0];
    if usual.contains(&b'v') {
        spellings.push(
            usual
                .iter()
                .map(|&b| if b == b'v' { b'u' } else { b })
                .collect(),
        );
    }
    let mut done = 0;
    while let Some(spelling) = spellings.get(done).cloned() {
        done += 1;
        for (one, other) in pairs(sounds) {
            let (one, other) = (one.as_bytes(), other.as_bytes());
            for (from, to) in [(one, other), (other, one)] {
                let is_new = |variant: &Vec<u8>| {
                    variant.len() <= LONGEST_SPELLING
                        && spellings.len() < MOST
                        && !spellings.contains(variant)
                };
                if let Some(variant) = replace(&spelling, from, to).filter(is_new) {
                    spellings.push(variant);
                }
            }
        }
    }
    Syllable { spellings }
}

/// Replaces an initial or a final.
fn replace(spelling: &[u8], from: &[u8], to: &[u8]) -> Option<Vec<u8>> {
    if b"aeiou".contains(&from[0]) {
        let start = spelling.strip_suffix(from)?;
        return Some([start, to].concat());
    }
    let rest = spelling.strip_prefix(from)?;
    // The `z` of `zhang` is not the initial `z`.
    (!rest.starts_with(b"h")).then(|| [to, rest].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(spelling: &str, sounds: &[&str]) -> Vec<String> {
        let syllable = Syllable {
            spellings: vec![spelling.as_bytes().to_vec()],
        };
        let sounds: Vec<String> = sounds.iter().map(|&sound| sound.into()).collect();
        let variants = variants(&syllable, &sounds).spellings.into_iter();
        variants.map(|s| String::from_utf8(s).unwrap()).collect()
    }

    #[test]
    fn similar_sounds_are_spelled_in_every_way() {
        assert_eq!(all("zheng", &["z/zh"]), ["zheng", "zeng"]);
        assert_eq!(
            all("zen", &["z/zh", "en/eng"]),
            ["zen", "zhen", "zeng", "zheng"]
        );
        assert_eq!(
            all("lan", &["n/l", "an/ang"]),
            ["lan", "nan", "lang", "nang"]
        );
        assert_eq!(all("zuan", &["z/zh", "an/ang"]).len(), 4);
        assert_eq!(all("he", &["z/zh", "en/eng"]), ["he"]);
        assert_eq!(all("lv", &[]), ["lv", "lu"]);
    }

    #[test]
    fn unknown_sounds_change_nothing() {
        assert_eq!(
            all("zhang", &["", "/", "z", "q/k", "/zh", "Z/ZH", "ang/水"]),
            ["zhang"]
        );
    }

    #[test]
    fn sounds_without_end_are_cut_off() {
        let sounds = [
            "a/ba", "a/ca", "a/da", "a/fa", "a/ga", "a/ha", "a/ja", "a/ka",
        ];
        assert!(all("a", &sounds).len() <= 16);
    }
}
