//! How paths are compared. The same file can be written in several ways; its key is the same.

use crate::upper::upper;
use std::ffi::OsStr;
use std::path::Path;

/// Folds letter case as Windows does, one character for one character, and leaves out what
/// does not lead to another file: the prefix of long paths and separators at the end.
pub fn key(path: &str) -> String {
    let short = path.strip_prefix(r"\\?\").unwrap_or(path);
    let (start, rest) = match short.strip_prefix(r"UNC\") {
        Some(share) if short.len() < path.len() => (r"\\", share),
        _ => ("", short),
    };
    let mut key = String::with_capacity(path.len());
    key.push_str(start);
    key.extend(rest.chars().map(fold));
    key.truncate(key.trim_end_matches('\\').len());
    key
}

fn fold(character: char) -> char {
    if character == '/' {
        return '\\';
    }
    upper(character)
}

/// Key of the folder that contains the item, empty at the top.
pub fn parent(key: &str) -> &str {
    key.rfind('\\').map_or("", |at| &key[..at])
}

/// Every key below a folder lies between these two.
pub fn below(key: &str) -> (String, String) {
    // `]` is the character after `\`.
    (format!("{key}\\"), format!("{key}]"))
}

/// Whether the item is the folder or something inside it.
pub fn is_within(key: &str, folder: &str) -> bool {
    key.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// Without the dot, empty when there is none.
pub fn extension(path: &str) -> &str {
    // Not all systems that run the tests know the separator of Windows.
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
    let extension = Path::new(name).extension();
    extension.and_then(OsStr::to_str).unwrap_or_default()
}

/// The path as it is stored: without separators at the end, except those of a drive.
pub fn stored(path: &str) -> &str {
    let short = path.trim_end_matches(['\\', '/']);
    if short.is_empty() || short.ends_with(':') {
        path
    } else {
        short
    }
}

/// Drive or server of a key.
pub fn root(key: &str) -> &str {
    let start = key.len() - key.trim_start_matches('\\').len();
    let end = key[start..].find('\\').map_or(key.len(), |at| start + at);
    &key[..end]
}

/// Where an item is after the folder with the key `from`, which contains it, has moved to
/// `to`. Also right for the folder itself.
pub fn moved(path: &str, from: &str, to: &str) -> String {
    let inside = key(path).chars().count() - from.chars().count();
    let start = path
        .char_indices()
        .rev()
        .take(inside)
        .last()
        .map_or(path.len(), |(at, _)| at);
    let rest = &path[start..];
    if rest.is_empty() {
        return stored(to).to_owned();
    }
    format!("{}{rest}", to.trim_end_matches(['\\', '/']))
}

/// Whether applications give a file that is named `from` this name for a while when they write
/// it anew: in the same folder, with another ending or with a `~`. Both are keys.
pub fn is_put_aside(from: &str, to: &str) -> bool {
    let parts = |key| {
        let name = str::rsplit(key, '\\').next().unwrap_or_default();
        name.rsplit_once('.').unwrap_or((name, ""))
    };
    let ((_, before), (name, now)) = (parts(from), parts(to));
    let other_name = before != now || name.starts_with('~') || name.ends_with('~');
    parent(from) == parent(to) && other_name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn different_spellings_of_a_path_have_one_key() {
        assert_eq!(
            key(r"d:\Projekte\Übung.TXT"),
            key(r"D:\projekte\übung.txt\")
        );
        assert_eq!(key(r"\\?\D:\样片"), key(r"D:/样片"));
        assert_eq!(key(r"\\?\UNC\nas\Studio"), key(r"\\NAS\studio"));
        assert_eq!(key("D:\\ΑΣ"), key("D:\\ασ"));
        for (one, other) in [("ß", "ss"), ("ı", "I"), ("i", "ı"), ("İ", "i")] {
            assert_ne!(key(one), key(other));
        }
    }

    #[test]
    fn names_that_windows_keeps_apart_have_different_keys() {
        for (one, other) in [
            ("5\u{B5}m", "5\u{3BC}m"),
            ("ς", "Σ"),
            ("ა", "Ა"),
            ("ǅ", "Ǆ"),
            // Windows compares units of UTF-16, which are not letters here.
            ("𐐨", "𐐀"),
        ] {
            assert_ne!(key(one), key(other), "{one}");
        }
    }

    /// Windows also has the table that its file systems use.
    #[cfg(windows)]
    #[test]
    fn every_character_is_folded_as_windows_does() {
        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn RtlUpcaseUnicodeChar(character: u16) -> u16;
        }
        let differs: Vec<_> = (1..=u16::MAX)
            // Both separators are the same here, and halves of a character are no characters.
            .filter(|&unit| unit != u16::from(b'/'))
            .filter_map(|unit| Some((unit, char::from_u32(unit.into())?)))
            .filter_map(|(unit, character)| {
                // SAFETY: takes and returns a number.
                let theirs = unsafe { RtlUpcaseUnicodeChar(unit) };
                let ours = fold(character) as u32;
                (ours != u32::from(theirs)).then(|| format!("{unit:04X} {theirs:04X}"))
            })
            .collect();
        assert!(differs.is_empty(), "{differs:?}");
    }

    #[test]
    fn a_folder_contains_only_what_is_below_it() {
        let folder = key(r"D:\a\b");
        assert_eq!(parent(&folder), key(r"D:\a"));
        assert_eq!(parent(&key(r"D:\a")), key(r"D:\"));
        assert_eq!(parent(&key(r"D:\")), "");
        assert!(is_within(&key(r"d:\A\B\c"), &folder));
        assert!(is_within(&folder, &folder));
        for other in [r"D:\a\bc", r"D:\a\b c\d", r"D:\a"] {
            assert!(!is_within(&key(other), &folder));
            let (from, to) = below(&folder);
            assert!(!(from..to).contains(&key(other)));
        }
        assert_eq!(root(&key(r"D:\a\b")), "D:");
        assert_eq!(root(&key(r"\\nas\share\b")), r"\\NAS");
    }

    #[test]
    fn what_moves_with_a_folder_keeps_its_own_spelling() {
        let from = key(r"D:\Alt");
        let to = r"E:\Neu\";
        assert_eq!(
            moved(r"d:\alt\Übung\İx.txt", &from, to),
            r"E:\Neu\Übung\İx.txt"
        );
        assert_eq!(moved(r"\\?\D:\Alt\a.", &from, to), r"E:\Neu\a.");
        assert_eq!(moved(r"D:\Alt", &from, to), r"E:\Neu");
        assert_eq!(moved(r"D:\Alt\a", &from, r"E:\"), r"E:\a");
        assert_eq!(stored(r"D:\"), r"D:\");
    }

    #[test]
    fn files_that_are_put_aside_have_another_ending_or_a_tilde() {
        let is = |from: &str, to: &str| is_put_aside(&key(from), &key(to));
        for name in [
            "a.bak",
            "a.txt.bak",
            "a.txt~RF1.TMP",
            "~a.txt",
            "a~.txt",
            "a.txt~",
            "a",
        ] {
            assert!(is(r"D:\x\a.txt", &format!(r"d:\X\{name}")), "{name}");
        }
        assert!(is(r"D:\README", r"D:\README~"));
        for name in [r"x\b.txt", r"x\a-old.TXT", r"x\a (2).txt", r"y\a.bak"] {
            assert!(!is(r"D:\x\a.txt", &format!(r"D:\{name}")), "{name}");
        }
    }
}
