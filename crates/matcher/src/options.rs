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

/// The syllable with the spellings of all syllables that sound like it.
pub fn variants(syllable: &Syllable, sounds: &[String]) -> Syllable {
    let mut spellings = syllable.spellings.clone();
    let mut done = 0;
    while let Some(spelling) = spellings.get(done).cloned() {
        done += 1;
        for (one, other) in sounds.iter().filter_map(|pair| pair.split_once('/')) {
            let (one, other) = (one.as_bytes(), other.as_bytes());
            for (from, to) in [(one, other), (other, one)] {
                let is_new = |variant: &Vec<u8>| {
                    (1..=LONGEST_SPELLING).contains(&variant.len()) && !spellings.contains(variant)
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
    let is_final = from.first().is_some_and(|letter| b"aeiou".contains(letter));
    if is_final {
        let start = spelling.strip_suffix(from)?;
        return Some([start, to].concat());
    }
    let rest = spelling.strip_prefix(from)?;
    // The `z` of `zhang` is not the initial `z`.
    let whole = !from.is_empty() && !rest.starts_with(b"h");
    whole.then(|| [to, rest].concat())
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
    }

    #[test]
    fn unknown_sounds_change_nothing() {
        assert_eq!(all("zhang", &["", "/", "z", "q/k", "zh/zhhh"]), ["zhang"]);
    }
}
