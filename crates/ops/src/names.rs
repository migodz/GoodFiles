//! Names of files and folders: which ones Windows accepts, which ones are the same, and how a
//! free one is found.

use gf_contracts::{ErrorCode, ErrorInfo};
use std::ffi::{OsStr, OsString};

/// NTFS counts UTF-16 units.
const LONGEST: usize = 255;

/// Checks a name that the user chose. Existing names may break these rules, for example when
/// another system wrote them; they can be copied, moved and renamed all the same.
pub fn check(name: &str) -> Result<(), ErrorInfo> {
    let invalid = |c: char| c < ' ' || r#"<>:"/\|?*"#.contains(c);
    // Windows drops a space or dot at the end, so the file would get a different name.
    if name.is_empty() || name.contains(invalid) || name.ends_with([' ', '.']) || is_device(name) {
        return Err(ErrorCode::InvalidName.into());
    }
    if name.encode_utf16().count() > LONGEST {
        return Err(ErrorCode::PathTooLong.into());
    }
    Ok(())
}

/// `NUL`, `com1.txt` and the like open a device in many applications.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let stem = stem.to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let number = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    // Windows also takes the raised digits for numbers.
    number.is_some_and(|n| {
        let mut digits = n.chars();
        digits
            .next()
            .is_some_and(|c| ('1'..='9').contains(&c) || "¹²³".contains(c))
            && digits.next().is_none()
    })
}

/// The start of all temporary names, see [`crate::effects::Recorder::prefix`].
const TEMPORARY: &str = "~gf-";

pub fn is_temporary(name: &OsStr) -> bool {
    name.as_encoded_bytes().starts_with(TEMPORARY.as_bytes())
}

/// Two names with the same key are the same name to Windows, which ignores the letter case.
/// The file system has the last word: its table differs for a few rare letters.
pub fn key(name: &OsStr) -> Vec<u16> {
    wide(name)
        .into_iter()
        .map(|unit| {
            let mut upper = char::from_u32(unit.into()).map(char::to_uppercase);
            match upper.as_mut().map(|upper| (upper.next(), upper.next())) {
                Some((Some(upper), None)) => u16::try_from(u32::from(upper)).unwrap_or(unit),
                _ => unit,
            }
        })
        .collect()
}

/// Separates the names in the key of a path.
pub const SLASH: u16 = std::path::MAIN_SEPARATOR as u16;

/// Keys of everything above the path with this key, from the inside to the outside.
pub fn folders(key: &[u16]) -> impl Iterator<Item = &[u16]> {
    let above = |key: &[u16]| key.iter().rposition(|unit| *unit == SLASH);
    std::iter::successors(above(key).map(|end| &key[..end]), move |key| {
        above(key).map(|end| &key[..end])
    })
}

/// `报告.docx` becomes `报告 (2).docx`; `number` counts on until a name is free. The name of a
/// folder has no extension.
pub fn numbered(name: &OsStr, folder: bool, number: u32) -> OsString {
    let wide = wide(name);
    let dot = u16::from(b'.');
    let end = match wide.iter().rposition(|unit| *unit == dot) {
        Some(dot) if dot > 0 && !folder => dot,
        _ => wide.len(),
    };
    let (stem, extension) = wide.split_at(end);
    let (stem, number) = match counted(stem) {
        // `报告 (2)` continues with `报告 (3)`.
        Some((stem, last)) => (stem, last.saturating_add(number.saturating_sub(1))),
        None => (stem, number),
    };
    let suffix: Vec<u16> = format!(" ({number})").encode_utf16().collect();
    // Shorten the stem when the name would become too long.
    let mut room = LONGEST.saturating_sub(suffix.len() + extension.len());
    if room < stem.len() && (0xD800..0xDC00).contains(&stem[room.saturating_sub(1)]) {
        // Not in the middle of a character.
        room -= 1;
    }
    let stem = &stem[..stem.len().min(room)];
    from_wide(&[stem, &suffix, extension].concat())
}

/// Splits ` (12)` off the end.
fn counted(stem: &[u16]) -> Option<(&[u16], u32)> {
    let open = stem.iter().rposition(|unit| *unit == u16::from(b'('))?;
    let digits = stem.get(open + 1..)?.strip_suffix(&[u16::from(b')')])?;
    let before = stem[..open].strip_suffix(&[u16::from(b' ')])?;
    let digits = String::from_utf16(digits).ok()?;
    // Longer numbers are years or article numbers rather than copies.
    if before.is_empty() || digits.starts_with('0') || digits.len() > 3 {
        return None;
    }
    Some((before, digits.parse().ok()?))
}

/// Name for an item that waits while others change their names. In contrast to all other
/// names with the prefix of an operation it stands for the only copy of the item, so it tells
/// the real name, as far as there is room for it.
pub fn waiting(prefix: &str, number: usize, name: &OsStr) -> OsString {
    let mut wide: Vec<u16> = format!("{prefix}{WAITS}{number}-").encode_utf16().collect();
    let name = self::wide(name);
    let cut = name.len().saturating_sub(LONGEST - wide.len());
    // The end is worth more, because it has the extension.
    let rest = &name[cut..];
    let half = rest.first().is_some_and(|u| (0xDC00..0xE000).contains(u));
    wide.extend(&rest[usize::from(cut > 0 && half)..]);
    from_wide(&wide)
}

/// The real name, for a name made by [`waiting`].
pub fn waited(prefix: &str, name: &OsStr) -> Option<OsString> {
    let start: Vec<u16> = format!("{prefix}{WAITS}").encode_utf16().collect();
    let wide = wide(name);
    let rest = wide.strip_prefix(start.as_slice())?;
    let dash = rest.iter().position(|unit| *unit == u16::from(b'-'))?;
    Some(from_wide(&rest[dash + 1..])).filter(|name| !name.is_empty())
}

const WAITS: &str = "waits";

/// The name in the units in which Windows stores it.
#[cfg(windows)]
pub fn wide(name: &OsStr) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(name).collect()
}

#[cfg(windows)]
pub fn from_wide(name: &[u16]) -> OsString {
    std::os::windows::ffi::OsStringExt::from_wide(name)
}

#[cfg(not(windows))]
pub fn wide(name: &OsStr) -> Vec<u16> {
    name.to_string_lossy().encode_utf16().collect()
}

#[cfg(not(windows))]
pub fn from_wide(name: &[u16]) -> OsString {
    String::from_utf16_lossy(name).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_windows_cannot_store_are_refused() {
        for name in [
            "",
            ".",
            "..",
            "a/b",
            r"a\b",
            "a:b",
            "a*",
            "a?",
            "\"a\"",
            "<a>",
            "a|b",
            "a\tb",
            "a.",
            "a ",
            "NUL",
            "nul.txt",
            "com1",
            "COM¹.log",
            "Lpt9.a.b",
            "CON .txt",
            "conin$",
        ] {
            assert_eq!(
                check(name).map_err(|e| e.code),
                Err(ErrorCode::InvalidName),
                "{name:?}"
            );
        }
        for name in [
            "报告.docx",
            " a",
            ".gitignore",
            "COM",
            "COM10",
            "COM0",
            "console",
            "nullable.rs",
            "a..b",
            "😀.png",
        ] {
            assert_eq!(check(name), Ok(()), "{name:?}");
        }
        assert_eq!(check(&"长".repeat(255)), Ok(()));
        let long = check(&"长".repeat(256)).unwrap_err();
        assert_eq!(long.code, ErrorCode::PathTooLong);
    }

    #[test]
    fn the_letter_case_does_not_make_a_name_different() {
        let same = |a: &str, b: &str| key(a.as_ref()) == key(b.as_ref());
        assert!(same("Straße Ä.TXT", "straße ä.txt"));
        assert!(!same("ß", "SS"));
        assert!(!same("a", "ａ"));
    }

    #[test]
    fn a_copy_gets_the_next_number() {
        let numbered = |name: &str, folder, number| {
            super::numbered(name.as_ref(), folder, number)
                .into_string()
                .unwrap()
        };
        assert_eq!(numbered("报告.docx", false, 2), "报告 (2).docx");
        assert_eq!(numbered("报告 (2).docx", false, 2), "报告 (3).docx");
        assert_eq!(numbered("相册 (2023).zip", false, 2), "相册 (2023) (2).zip");
        assert_eq!(numbered("版本 1.5", true, 3), "版本 1.5 (3)");
        assert_eq!(numbered(".gitignore", false, 2), ".gitignore (2)");
        assert_eq!(numbered("(2)", false, 2), "(2) (2)");
        let long = numbered(&format!("{}😀.txt", "a".repeat(246)), false, 2);
        assert_eq!(long, format!("{} (2).txt", "a".repeat(246)));
    }
}
