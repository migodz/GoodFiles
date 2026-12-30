//! Names in archives that do not say which encoding they use.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, GBK, WINDOWS_1252};

/// Decodes all names of an archive the same way: a single short name says too little about the
/// encoding.
pub struct Names {
    encoding: &'static Encoding,
    /// The names look like UTF-8 only by chance.
    never_utf8: bool,
}

/// With more characters than this the detector is reliable.
const FEW: usize = 24;

impl Names {
    pub fn guess(names: impl Iterator<Item = impl AsRef<[u8]>>) -> Self {
        Self::guess_with(names, super::system::language())
    }

    /// `language`: the one of the user as a domain, if it does not use the Latin alphabet.
    pub(super) fn guess_with(
        names: impl Iterator<Item = impl AsRef<[u8]>>,
        language: Option<&'static [u8]>,
    ) -> Self {
        let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
        // Characters in all names, or `None` if one of them is not common Chinese. The names in
        // valid UTF-8 are counted separately.
        let mut chinese = Some(0);
        let mut utf8 = Some(0);
        let mut accented = true;
        for name in names {
            let name = name.as_ref();
            if name.is_ascii() {
                continue;
            }
            let count = if let Ok(text) = str::from_utf8(name) {
                accented &= has_accents(text);
                &mut utf8
            } else {
                detector.feed(name, false);
                detector.feed(b"\n", false);
                &mut chinese
            };
            *count = count.zip(common_chinese(name)).map(|(all, new)| all + new);
        }
        detector.feed(b"", true);
        let is_user = language == Some(b"cn");
        // A few characters are too little for the detector, which then finds other languages that
        // hardly any archive with such names has.
        let few = chinese.is_some_and(|count| (1..=FEW).contains(&count));
        let encoding = if few && (is_user || language.is_none()) {
            GBK
        } else {
            detector.guess(language, Utf8Detection::Deny)
        };
        // `һ` in UTF-8 is `一` in GBK. Longer names are hardly ever both. `é` is `茅`, but words such
        // as `résumé` tell, unless other names of the archive can only be Chinese.
        let by_chance = utf8.is_some_and(|count| count > 0)
            && chinese.is_some_and(|count| count > 0 || !accented);
        Self {
            encoding: if by_chance && is_user { GBK } else { encoding },
            never_utf8: by_chance && is_user,
        }
    }

    /// `None` for a name in a Western encoding, where ZIP and TAR use different ones.
    pub fn decode(&self, name: &[u8]) -> Option<String> {
        if let Ok(name) = str::from_utf8(name)
            && !self.never_utf8
        {
            return Some(name.to_owned());
        }
        let decoded = || self.encoding.decode_without_bom_handling(name).0;
        (self.encoding != WINDOWS_1252).then(|| decoded().into_owned())
    }

    pub fn decode_western(&self, name: &[u8]) -> String {
        self.decode(name).unwrap_or_else(|| {
            WINDOWS_1252
                .decode_without_bom_handling(name)
                .0
                .into_owned()
        })
    }
}

/// Whether a name looks like a word of a language with the Latin alphabet: all other characters are
/// its accented letters, and one of them is next to a common one.
fn has_accents(name: &str) -> bool {
    let is_accented = |c: char| matches!(c, '\u{C0}'..='\u{24F}');
    let mut others = name.chars().filter(|c| !c.is_ascii());
    let letters: Vec<char> = name.chars().collect();
    let in_word = |pair: &[char]| {
        (is_accented(pair[0]) && pair[1].is_ascii_alphabetic())
            || (pair[0].is_ascii_alphabetic() && is_accented(pair[1]))
    };
    others.all(is_accented) && letters.windows(2).any(in_word)
}

/// The number of Chinese characters, if the name consists of ASCII, common Chinese characters and
/// their punctuation in the encoding GBK.
fn common_chinese(name: &[u8]) -> Option<usize> {
    let mut characters = 0;
    let mut bytes = name.iter();
    while let Some(first) = bytes.next() {
        if first.is_ascii() {
            continue;
        }
        let second = bytes.next()?;
        match (first, second) {
            // The first level of GB 2312 has the 3755 characters that are used most.
            (0xB0..=0xD7, 0xA1..=0xFE) => characters += 1,
            (0xA1 | 0xA3, 0xA1..=0xFE) => {}
            _ => return None,
        }
    }
    Some(characters)
}
